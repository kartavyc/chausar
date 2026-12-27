//! Answers to emails the old service sent. Outreach knows only its own sequences, so once a person is
//! looked after from here their employers' answers would lie in the inbox with nobody told.

use crate::db::{all, opt, todo};
use crate::machines::*;
use crate::{flags, opportunities, out, stages, text};
use chausar_kernel::rusqlite::{Connection, params};
use chausar_kernel::{DAY, Event, Kernel, Machine, Ms, Result, Subscriber, Tx, new_id};
use serde_json::json;
use std::collections::BTreeSet;

/// Somebody at an employer who was written to, and for whom.
pub struct Written {
    pub candidate: String,
    pub opportunity: Option<String>,
}
const SENT: &str =
    "SELECT candidate_id, opportunity_id FROM careers_sends WHERE workspace_id=? AND origin='switchkar'";
/// Whom an answer is about: the email it names if it names one, or else whoever wrote to that address.
pub fn written_to(c: &Connection, ws: &str, names: &[String], from: &str) -> Result<Vec<Written>> {
    let row =
        |r: &chausar_kernel::rusqlite::Row| Ok(Written { candidate: r.get(0)?, opportunity: r.get(1)? });
    for n in names.iter().filter(|n| !n.is_empty()) {
        let sql = format!("{SENT} AND (message_id=? OR thread_id=?) ORDER BY sent_at DESC");
        let hit = all(c, &sql, [ws, n, n], row)?;
        if !hit.is_empty() {
            return Ok(hit);
        }
    }
    all(c, &format!("{SENT} AND recipient=? ORDER BY sent_at DESC"), [ws, from], row)
}

pub struct Answers;
#[async_trait::async_trait]
impl Subscriber for Answers {
    async fn on_event(&self, k: &Kernel, e: &Event) -> Result<()> {
        let Some(ws) = e.workspace_id.as_deref().filter(|_| e.kind == "received") else { return Ok(()) };
        let d = &e.data;
        let say = |f: &str| d[f].as_str().unwrap_or_default().to_string();
        // Machines answering. Whoever asks to be left alone is blocked by outreach, whomever we knew.
        let machine = d["delivery_failure"] == true
            || !matches!(say("auto_submitted").to_lowercase().as_str(), "" | "no")
            || d["x_autoreply"].is_string()
            || matches!(say("precedence").to_lowercase().as_str(), "auto_reply" | "bulk" | "junk");
        let Some(from) = text::email(&say("from")).filter(|_| !machine) else { return Ok(()) };
        let mut names = vec![say("in_reply_to")];
        names.extend(say("references").split_whitespace().rev().map(String::from));
        k.db().write_as("system:careers", |tx| {
            // One of our own emails since: outreach hears about the answer, and tells us.
            if opt(tx, "SELECT 1 FROM careers_outreach WHERE workspace_id=? AND recipient=?", [ws, &from], |_| Ok(()))?
                .is_some()
            {
                return Ok(());
            }
            let mut who = written_to(tx, ws, &names, &from)?;
            if who.is_empty() && names.iter().all(String::is_empty) {
                return crate::whose::colleague(tx, ws, &from, (&say("message_id"), &say("thread_id")), e.at);
            }
            let recent: BTreeSet<String> = crate::db::strings(
                tx,
                "SELECT DISTINCT candidate_id FROM careers_sends WHERE workspace_id=? AND sent_at>?",
                params![ws, e.at - 60 * DAY],
            )?
            .into_iter()
            .collect();
            who.retain(|w| recent.contains(&w.candidate));
            let people: BTreeSet<&str> = who.iter().map(|w| w.candidate.as_str()).collect();
            let Some(first) = who.first() else { return Ok(()) };
            if out::shut(tx, ws, &first.candidate)?.is_some() {
                return Ok(());
            }
            if people.len() > 1 {
                let line = format!("{} wrote back, and more than one person had written to them. Read it and tell the right one.", text::clip(&from, 80));
                return flags::raise(tx, ws, None, "whose_reply", &say("message_id"), &line);
            }
            let at: Ms = e.at;
            let found = Reply {
                candidate: &first.candidate,
                opportunity: first.opportunity.as_deref(),
                provider_id: d["external_id"].as_str().or(d["message_id"].as_str()).unwrap_or_default(),
                message_id: &say("message_id"),
                thread_id: &say("thread_id"),
                sender: &from,
                subject: d["subject"].as_str(),
                at,
                detail: "Somebody answered an email the old service sent. Read it, tell the candidate and agree the next step.",
            };
            record(tx, ws, &found)
        })
    }
}

/// A reply that outreach does not follow, and whose it is.
pub struct Reply<'a> {
    pub candidate: &'a str,
    pub opportunity: Option<&'a str>,
    pub provider_id: &'a str,
    pub message_id: &'a str,
    pub thread_id: &'a str,
    pub sender: &'a str,
    pub subject: Option<&'a str>,
    pub at: Ms,
    /// What there is to do about it.
    pub detail: &'a str,
}
/// Write it on the candidate's case, once, and give somebody the work of answering.
pub fn record(tx: &Tx, ws: &str, r: &Reply) -> Result<()> {
    let n = tx.execute(
        "INSERT INTO careers_replies(id,workspace_id,candidate_id,opportunity_id,origin,provider_id,thread_id,sender,subject,kind,received_at) VALUES(?,?,?,?,'chausar',?,?,?,?,'reply',?) ON CONFLICT DO NOTHING",
        params![new_id("rep"), ws, r.candidate, r.opportunity, r.provider_id, r.thread_id, r.sender, r.subject, r.at],
    )?;
    if n == 0 {
        return Ok(());
    }
    if let Some(o) = r.opportunity
        && OpportunityMachine::next(opportunities::get(tx, o)?.state, OpportunityEvent::Reply).is_some()
    {
        opportunities::advance(tx, o, OpportunityEvent::Reply, None)?;
    }
    stages::fire(tx, ws, r.candidate, StageEvent::Reply, "an employer replied")?;
    todo(
        tx,
        ws,
        Some(r.candidate),
        "reply",
        &format!("reply:{}", r.message_id),
        r.detail,
        json!({ "opportunity_id": r.opportunity, "thread_id": r.thread_id }),
    )?;
    Ok(())
}
