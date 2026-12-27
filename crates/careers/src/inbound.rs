//! What code does when a candidate, or somebody unknown, writes to us. It notes that they wrote,
//! sends what was kept for them, honours a stop, and puts the subjects a person has to see in front
//! of the owner. Reading and answering is for whoever runs the service.

use crate::db::{after, need, opt};
use crate::machines::*;
use crate::topics::{self, Topic};
use crate::{flags, messages, notices, stages, strangers, text};
use chausar_kernel::rusqlite::{Connection, params};
use chausar_kernel::{Actor, DAY, Event, Kernel, Result, Setup, Subscriber, Tx};
use serde_json::{Value, json};

enum Who {
    Candidate {
        id: String,
        name: String,
        agreed: bool,
        stage: Stage,
    },
    /// Signed up and not taken on yet.
    Lead {
        id: String,
        name: String,
    },
    Nobody,
}
fn who(c: &Connection, ws: &str, from: &str) -> Result<Who> {
    let (phone, email) = (text::phone(from), text::email(from));
    let found = opt(
        c,
        "SELECT id, name, consent_at IS NOT NULL, state FROM careers_candidates WHERE workspace_id=?1 AND (phone=?2 OR lower(email)=lower(?3))",
        params![ws, phone, email],
        |r| {
            Ok(Who::Candidate {
                id: r.get(0)?,
                name: r.get(1)?,
                agreed: r.get(2)?,
                stage: chausar_kernel::enum_col(r, "state")?,
            })
        },
    )?;
    if let Some(w) = found {
        return Ok(w);
    }
    let lead = opt(
        c,
        "SELECT id, name FROM careers_leads WHERE workspace_id=?1 AND (phone=?2 OR json_extract(data,'$.email')=lower(?3))",
        params![ws, phone, email],
        |r| Ok(Who::Lead { id: r.get(0)?, name: r.get(1)? }),
    )?;
    Ok(lead.unwrap_or(Who::Nobody))
}
/// Whether this workspace runs the service at all: it has people, or the owner set something up.
/// Everybody else's inbox is left alone.
fn runs(c: &Connection, ws: &str) -> Result<bool> {
    let sql = "SELECT 1 FROM careers_candidates WHERE workspace_id=?1 UNION ALL SELECT 1 FROM careers_leads WHERE workspace_id=?1 UNION ALL SELECT 1 FROM careers_settings WHERE workspace_id=?1 LIMIT 1";
    Ok(opt(c, sql, [ws], |_| Ok(()))?.is_some())
}

pub struct Inbound;
#[async_trait::async_trait]
impl Subscriber for Inbound {
    async fn on_event(&self, k: &Kernel, e: &Event) -> Result<()> {
        let (Some(ws), "received") = (e.workspace_id.as_deref(), e.kind.as_str()) else { return Ok(()) };
        let said = |key: &str| e.data[key].as_str().unwrap_or_default();
        // A machine answered, or it was said in a group: neither is them writing to us.
        if e.data["group"] == true
            || e.data["auto_submitted"].is_string()
            || e.data["delivery_failure"] == true
        {
            return Ok(());
        }
        if !k.db().read(|c| runs(c, ws))? {
            return Ok(());
        }
        let who = k.db().read(|c| who(c, ws, said("from")))?;
        let (thread, message) = (said("thread_id"), said("message_id"));
        if matches!(who, Who::Nobody) && said("channel") != "whatsapp" {
            return Ok(());
        }
        // All of it: the event carries only the beginning.
        let c = k.ctx(Actor::system("careers"), Some(ws));
        let whole = need(&c, "inbox.thread", "Reading messages", json!({ "id": thread })).await?;
        let text = whole["messages"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|m| m["id"] == message)
            .and_then(|m| m["text"].as_str())
            .unwrap_or_else(|| said("preview"))
            .to_string();
        let stop = e.data["opted_out"] == true || is_stop(&text);
        let topics = topics::of(&text);
        k.db().write_as("system:careers", |tx| match &who {
            Who::Candidate { id, name, agreed, stage } => {
                tx.execute(
                    "UPDATE careers_candidates SET last_wrote_at=max(coalesce(last_wrote_at,0),?1), last_activity_at=max(last_activity_at,?1) WHERE id=?2",
                    params![e.at, id],
                )?;
                if stop {
                    return if *agreed { stages::opt_out(tx, ws, id, &text::clip(&text, 200)) } else { not_them(tx, ws, id, name, *stage, said("from")) };
                }
                raise(tx, ws, Some(id), name, thread, &topics)?;
                if *stage != Stage::Closed {
                    hold(tx, ws, id, message, &topics)?;
                    notices::plan(tx, ws, id)?;
                }
                Ok(())
            }
            Who::Lead { id, name } => {
                if stop {
                    block(tx, ws, said("from"), "They asked us to stop")?;
                    return decline(tx, id);
                }
                raise(tx, ws, None, name, thread, &topics)
            }
            Who::Nobody => {
                let label = strangers::wrote(tx, ws, thread, said("channel"), &topics, stop)?;
                if stop { block(tx, ws, said("from"), "They asked us to stop") } else { raise(tx, ws, None, &label, thread, &topics) }
            }
        })
    }
}
/// The whole message is a stop. The inbox knows many more ways to say it and says so in its event.
fn is_stop(t: &str) -> bool {
    matches!(
        t.trim().trim_end_matches(['.', '!']).to_lowercase().as_str(),
        "stop" | "unsubscribe" | "stop messaging me" | "band karo"
    )
}
fn block(tx: &Tx, ws: &str, address: &str, why: &str) -> Result<()> {
    let address = text::phone(address).unwrap_or_else(|| address.to_string());
    after(tx, ws, "suppression.add", json!({"value": address, "reason": why, "source": "careers"}), &address)
}
fn decline(tx: &Tx, lead: &str) -> Result<()> {
    let open = opt(
        tx,
        "SELECT 1 FROM careers_leads WHERE id=? AND state IN ('new','scored','flagged')",
        [lead],
        |_| Ok(()),
    )?;
    if open.is_some() {
        tx.advance::<LeadMachine>(lead, LeadEvent::Decline, Some("they asked us to stop"))?;
    }
    Ok(())
}
/// Somebody who never agreed to anything says stop to an invitation. It may be the person, or a
/// stranger at a number that was typed wrong, and the two cannot be told apart from here. The number
/// is left alone for good either way; whether the case is over is for the owner to say.
fn not_them(tx: &Tx, ws: &str, id: &str, name: &str, stage: Stage, address: &str) -> Result<()> {
    block(tx, ws, address, "They asked us to stop")?;
    notices::drop_all(tx, id, "somebody at this number asked us to stop")?;
    if stage == Stage::Closed {
        return Ok(());
    }
    tx.execute("UPDATE careers_candidates SET deadline_at=NULL, waiting_on='us' WHERE id=?", [id])?;
    flags::raise(
        tx,
        ws,
        Some(id),
        "number",
        "stopped",
        &format!(
            "Somebody at the number we have for {name} asked us to stop, and {name} never agreed to anything. The number is blocked. If it was {name}, close the case. If the number is wrong, wait for {name} to write from theirs."
        ),
    )
}
/// One flag per person and subject while it is open, however often they write.
fn raise(
    tx: &Tx,
    ws: &str,
    candidate: Option<&str>,
    name: &str,
    thread: &str,
    topics: &[Topic],
) -> Result<()> {
    let key = candidate.map_or_else(|| format!("said:{thread}"), |_| "said".into());
    for t in topics {
        flags::raise(tx, ws, candidate, t.flag(), &key, &t.says(name))?;
    }
    Ok(())
}
/// They hear that a person will look at it, at most once a day. The wording is the owner's.
fn hold(tx: &Tx, ws: &str, id: &str, message: &str, topics: &[Topic]) -> Result<()> {
    if !topics.iter().any(|t| t.holds()) {
        return Ok(());
    }
    let sql = "SELECT 1 FROM careers_notices WHERE candidate_id=?1 AND kind=?2 AND created_at>?3 UNION ALL SELECT 1 FROM careers_todos WHERE candidate_id=?1 AND kind=?2 AND state='open' LIMIT 1";
    if opt(tx, sql, params![id, topics::HOLDING, tx.now - DAY], |_| Ok(()))?.is_some() {
        return Ok(());
    }
    messages::tell(
        tx,
        ws,
        id,
        topics::HOLDING,
        json!({}),
        &format!("holding:{message}"),
        &Actor::system("careers"),
    )
}
pub fn register(s: &mut Setup) {
    s.subscribe("careers.inbound", &["inbox"], Inbound);
}
/// What somebody said last in a conversation, newest first, with long numbers hidden.
pub fn lately(thread: &Value, n: usize) -> Vec<String> {
    let mut m: Vec<&Value> =
        thread["messages"].as_array().into_iter().flatten().filter(|m| m["direction"] == "in").collect();
    m.reverse();
    m.into_iter()
        .take(n)
        .map(|m| text::hide_numbers(&text::clip(m["text"].as_str().unwrap_or_default(), 300)))
        .collect()
}
