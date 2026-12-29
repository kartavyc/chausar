//! Writing to a person at an employer on a candidate's behalf. The outreach module owns sequences,
//! approvals, consent and the do-not-contact list. This file adds what only job search knows: the
//! candidate's current employer, one first email per person ever, and what a send or a reply means
//! for the role.

use crate::db::{all, opt, todo};
use crate::guard::{self, Block};
use crate::machines::*;
use crate::{
    access, approach_mailbox, flags, lint, messages, opportunities, out, service_email, stages, time,
};
use chausar_kernel::address::Address;
use chausar_kernel::rusqlite::{Connection, params};
use chausar_kernel::{
    Actor, Code, Ctx, DAY, Error, Event, Kernel, Ms, Op, Result, Setup, Subscriber, Tx, new_id,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use tokio::sync::Mutex as AsyncMutex;

/// Emails to one person about one role. A fourth is not possible.
pub(crate) const MAX_STEPS: usize = 3;
/// How long one candidate's approach keeps others away from the same person.
const CLAIM: Ms = 14 * DAY;

type ClaimLocks = Mutex<HashMap<(String, String), Arc<AsyncMutex<()>>>>;

/// Every reason this candidate may not write to this address.
fn blocks(
    c: &Connection,
    ws: &str,
    o: &opportunities::Opportunity,
    to: &Address,
    now: Ms,
) -> Result<Vec<Block>> {
    let mut out: Vec<Block> =
        guard::sending(c, &o.candidate_id, &to.text(), Some(&o.company))?.into_iter().collect();
    // Old drafts and imported sends may keep a different spelling. Compare the same
    // mailbox key Outreach uses for first contact, without rewriting the address sent.
    let key = to.key();
    let matches = |raw: &String| Address::parse(raw, Some("email")).is_ok_and(|a| a.key() == key);
    let previous = crate::db::strings(
        c,
        "SELECT recipient FROM careers_sends WHERE workspace_id=?1 AND candidate_id=?2",
        [ws, &o.candidate_id],
    )?;
    let claims = all(
        c,
        "SELECT sequence_id, recipient FROM careers_outreach WHERE workspace_id=? AND candidate_id=?",
        [ws, &o.candidate_id],
        |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
    )?;
    let mut contacted = previous.iter().any(matches);
    for (sequence, recipient) in claims {
        if matches(&recipient) && !discarded_without_attempt(c, ws, &sequence)? {
            contacted = true;
            break;
        }
    }
    if contacted {
        out.push(Block::new("already_contacted", "This candidate has already written to this person."));
    }
    let active = crate::db::strings(
        c,
        "SELECT DISTINCT recipient FROM careers_outreach WHERE workspace_id=? AND candidate_id!=? AND ended_at IS NULL AND created_at>?",
        params![ws, o.candidate_id, now - CLAIM],
    )?;
    if active.iter().any(matches) {
        out.push(Block::new("claimed", "Someone else we help is writing to this person now."));
    }
    Ok(out)
}

/// Leaving out every step finishes a sequence. A Careers stop request can precede cancellation.
/// Check Outreach's steps and durable evidence of attempts, including sends later settled as unsent.
fn discarded_without_attempt(c: &Connection, ws: &str, sequence: &str) -> Result<bool> {
    if opt(c, "SELECT 1 FROM sqlite_schema WHERE name='outreach_sequences' AND type='table'", [], |_| Ok(()))?
        .is_none()
    {
        return Ok(false);
    }
    Ok(c.query_row(
        "SELECT EXISTS(
           SELECT 1 FROM outreach_sequences q
           WHERE q.id=?2 AND q.workspace_id=?1
             AND ((q.state='stopped' AND q.ended_by IN ('by_hand','rule'))
               OR (q.state='finished' AND q.ended_by IS NULL))
             AND q.job_id IS NULL AND q.next_at IS NULL AND q.thread_id IS NULL
             AND EXISTS (SELECT 1 FROM outreach_steps s WHERE s.sequence_id=q.id)
             AND NOT EXISTS (SELECT 1 FROM outreach_firsts f WHERE f.workspace_id=?1 AND f.sequence_id=q.id)
             AND NOT EXISTS (
               SELECT 1 FROM outreach_steps s WHERE s.sequence_id=q.id AND (
                 s.workspace_id<>?1 OR s.state NOT IN ('cancelled','skipped')
                   OR (q.state='finished' AND s.state<>'skipped') OR s.attempt<>0
                   OR s.sending_at IS NOT NULL OR s.sent_at IS NOT NULL OR s.message_id IS NOT NULL
                   OR s.external_id IS NOT NULL OR s.rfc_message_id IS NOT NULL OR s.receipt_id IS NOT NULL
                   OR EXISTS (SELECT 1 FROM inbox_outbox m WHERE m.workspace_id=?1 AND m.key='outreach:'||s.id||':0')
                   OR EXISTS (SELECT 1 FROM transitions t WHERE t.workspace_id=?1 AND t.machine='outreach_step'
                     AND t.entity_id=s.id AND t.event='send')
               )
             )
         )",
        params![ws, sequence],
        |r| r.get(0),
    )?)
}

/// Working days between an email and the one after it, counted from the first.
pub fn gap(after: usize) -> u32 {
    if after <= 1 { 4 } else { 5 }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Mail {
    /// Working days after the one before. The first goes out once approved.
    pub working_days: Option<u32>,
    pub subject: Option<String>,
    pub text: String,
}
#[derive(Debug, Deserialize, JsonSchema)]
pub struct Start {
    pub opportunity_id: String,
    pub name: Option<String>,
    pub email: String,
    /// The candidate's own connected email account, from `connections.list`. Leave out for the one
    /// the owner marked as theirs (`connections.belongs`). Another account is never used instead.
    pub connection_id: Option<String>,
    /// Up to three. Later ones stop by themselves when the person replies.
    pub emails: Vec<Mail>,
    /// The way the first one opens, from `careers.openers`, when ways are being compared.
    pub style: Option<String>,
}
#[derive(Debug, Deserialize, JsonSchema)]
pub struct ApproveStep {
    pub sequence_id: String,
    pub step: Option<u32>,
    pub fingerprint: String,
    /// The exact question returned by careers.approach_question.
    pub question_id: Option<String>,
    pub statement_id: Option<String>,
    pub quote: Option<String>,
    /// The direct reply in the candidate's email thread. Required for inbox replies.
    pub heard: Option<crate::heard::Heard>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Intent {
    Interested,
    NotNow,
    No,
    WrongPerson,
}
#[derive(Debug, Deserialize, JsonSchema)]
pub struct ReplyRead {
    pub opportunity_id: String,
    pub intent: Intent,
}

pub(crate) const PURPOSE: &str = "job_application";
/// Tell outreach what this kind of message is, once: unasked, allowed by email without prior
/// agreement, and refused until we know whom the candidate wants left alone.
async fn purpose(c: &Ctx, candidate: &str) -> Result<()> {
    let rules = out::fixed(c, candidate, "outreach.rules", "Outreach", json!({})).await?;
    if rules["purposes"].as_array().is_some_and(|p| p.iter().any(|p| p["name"] == PURPOSE)) {
        return Ok(());
    }
    out::fixed(c, candidate, "outreach.purpose_save", "Outreach", json!({"name": PURPOSE, "title": "Writing to an employer for a candidate", "consent": "except_email", "unasked": true, "our_timing": true, "needs_exclusions": true})).await?;
    Ok(())
}
fn domains(e: &guard::Employers) -> Vec<String> {
    e.domains.iter().map(|d| d.domain.clone()).collect()
}
/// `about` is the candidate as the emails name them: their own record where there is one.
fn exclusions(about: &str, domains: &[String]) -> Value {
    json!({"about": {"type": "candidate", "id": about}, "domains": domains})
}

/// The emails as outreach holds them, waiting for the candidate and then the owner.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct Prepared {
    pub id: String,
    #[serde(flatten)]
    pub sequence: serde_json::Map<String, Value>,
}

async fn start(c: &Ctx, i: Start, claims: &ClaimLocks) -> Result<Prepared> {
    let ws = c.workspace()?.to_string();
    let address = Address::parse(&i.email, Some("email"))?;
    let to = address.text();
    if i.emails.is_empty() || i.emails.len() > MAX_STEPS {
        return Err(Error::invalid("Write one to three emails."));
    }
    // Hold the contact from the claim check through draft creation and the Careers write.
    // If interrupted, Outreach can still return the same candidate's unfinished draft on retry.
    let contact = {
        let mut claims = claims.lock().unwrap_or_else(|p| p.into_inner());
        claims.retain(|_, lock| Arc::strong_count(lock) > 1);
        claims.entry((ws.clone(), address.key())).or_default().clone()
    };
    let _claim = contact.lock().await;
    let now = c.k.now();
    let (o, who, stop) = c.read(|db| {
        crate::openers::allowed(db, &ws, i.style.as_deref())?;
        let o = opportunities::get_in(db, &ws, &i.opportunity_id)?;
        crate::conflicts::clear_of(db, &o.id)?;
        if let Some(id) = &o.role_id
            && crate::filter::Judge::load(db, &o.candidate_id)?
                .mismatch(&crate::roles::get(db, id)?)
                .is_some()
        {
            return Err(crate::applications::VacancyProblem::Preferences.error());
        }
        let w = crate::candidates::get(db, &o.candidate_id)?;
        let b = blocks(db, &ws, &o, &address, now)?;
        Ok((o, w, b))
    })?;
    if let Some(b) = stop.into_iter().next() {
        if b.code == "employer_unknown" {
            c.write(|tx| guard::ask_employer(tx, &ws, &o.candidate_id))?;
        }
        return Err(b.err());
    }
    if !matches!(o.state, OpportunityState::Accepted | OpportunityState::Working) {
        return Err(Error::conflict("The candidate has not chosen this role."));
    }
    let checked = c.read(|db| {
        i.emails
            .iter()
            .map(|m| {
                lint::review(
                    db,
                    &ws,
                    &o.candidate_id,
                    &format!("{}\n{}", m.subject.as_deref().unwrap_or(""), m.text),
                    lint::Audience::Employer,
                )
            })
            .collect::<Result<Vec<_>>>()
    })?;
    for (n, f) in checked.iter().enumerate() {
        if lint::blocked(f) {
            return Err(Error::invalid(format!("Email {} cannot be used. {}", n + 1, lint::say(f)))
                .data(json!({ "findings": f })));
        }
    }
    let sys = c.clone().with_actor(Actor::system("careers"));
    // The desk asks for approval by email and its enrollment consent covers that address.
    let (ok, why) = match c.read(|db| service_email::for_candidate(db, &ws, &who.id))? {
        Some(confirmed) => {
            if !confirmed.matches_email(who.email.as_deref()) {
                return Err(service_email::check_file());
            }
            messages::consented_at(&sys, &who, "service", Some(&confirmed.email), "email").await?
        }
        None => messages::consented(&sys, &who, "service").await?,
    };
    if !ok {
        return Err(Error::new(Code::NotAllowedNow, format!("The candidate has not agreed to this: {why}.")));
    }
    let about = crate::project::record(c, &who.id).await?.ok_or_else(approach_mailbox::required)?;
    let from = match &i.connection_id {
        Some(id) => {
            c.read(|db| approach_mailbox::require(db, &ws, &who.id, id))?;
            json!({ "connection_id": id })
        }
        None => json!({"whose": {"type": "candidate", "id": about}}),
    };
    let steps: Vec<Value> = i.emails.iter().enumerate().map(|(n, m)| json!({"working_days": if n == 0 { 0 } else { m.working_days.unwrap_or(gap(n)) }, "subject": m.subject, "text": m.text})).collect();
    purpose(c, &who.id).await?;
    // Kept by outreach too, so its own check at the moment of sending knows their employer.
    out::fixed(
        c,
        &who.id,
        "outreach.exclusions_save",
        "Outreach",
        exclusions(&about, &domains(&who.employers)),
    )
    .await?;
    let seq = out::call_as(
        c,
        &who.id,
        "outreach.start",
        "Outreach",
        json!({
            "recipient": {"name": i.name, "address": to, "channel": "email"}, "from": from,
            "about": {"type": "candidate", "id": about}, "purpose": PURPOSE, "steps": steps, "approval": who.approval_level
        }),
    )
    .await?;
    let sid = seq["id"].as_str().ok_or_else(|| Error::internal("outreach.start returned no id"))?.to_string();
    let from = seq["from"]["connection_id"].as_str().ok_or_else(approach_mailbox::required)?;
    if i.connection_id.as_deref().is_some_and(|requested| requested != from) {
        return Err(Error::conflict(
            "The open draft uses a different mailbox. Stop it before preparing a replacement.",
        ));
    }
    c.write(|tx| {
        approach_mailbox::require(tx, &ws, &who.id, from)?;
        tx.execute("INSERT INTO careers_outreach(sequence_id,workspace_id,candidate_id,opportunity_id,recipient,steps,style,created_at) VALUES(?,?,?,?,?,?,?,?) ON CONFLICT DO NOTHING", params![sid, ws, o.candidate_id, o.id, to, i.emails.len() as i64, i.style, tx.now])?;
        tx.execute("UPDATE careers_opportunities SET contact_name=?, contact_email=?, route='email' WHERE id=?", params![i.name, to, o.id])?;
        stages::fire(tx, &ws, &o.candidate_id, StageEvent::Ready, "an email is ready to approve")?;
        Ok(())
    })?;
    serde_json::from_value(seq).map_err(Error::internal)
}
fn check_review(c: &Ctx, sequence: &str, op: &str) -> Result<opportunities::Opportunity> {
    let ws = c.workspace()?;
    let (oid, to): (String, String) = c
        .read(|db| {
            opt(
                db,
                "SELECT opportunity_id, recipient FROM careers_outreach WHERE workspace_id=? AND sequence_id=? AND ended_at IS NULL",
                [ws, sequence],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
        })?
        .ok_or_else(|| Error::not_found("email sequence", sequence))?;
    let o = c.read(|db| opportunities::get_in(db, ws, &oid))?;
    access::check(c, &o.candidate_id, op)?;
    c.read(|db| crate::conflicts::clear_of(db, &o.id))?;
    if let Some(b) = c.read(|db| guard::sending(db, &o.candidate_id, &to, Some(&o.company)))? {
        if b.code == "current_employer" {
            c.write(|tx| stop_for(tx, ws, &o.id, &b.message))?;
        }
        return Err(b.err());
    }
    Ok(o)
}

async fn question(c: &Ctx, i: crate::approach_consent::Ask) -> Result<crate::approach_consent::Question> {
    if i.direct && !matches!(c.actor, Actor::Owner) {
        return Err(Error::new(
            Code::Denied,
            "Only the owner can record an employer approval from outside the inbox.",
        ));
    }
    let o = check_review(c, &i.sequence_id, "careers.approach_question")?;
    if !i.direct && c.k.ext::<chausar_connect::inbox::direct_email::SenderAuthentication>().is_none() {
        return Err(crate::approach_consent::unverified_inbox());
    }
    let value =
        out::call_as(c, &o.candidate_id, "outreach.get", "Outreach", json!({ "id": i.sequence_id })).await?;
    let review = crate::approach_consent::review(value, i.step, &i.fingerprint)?;
    c.write(|tx| crate::approach_consent::ask(tx, c.workspace()?, &o.candidate_id, &o.company, &i, &review))
}

async fn approve(c: &Ctx, i: ApproveStep) -> Result<Value> {
    let ws = c.workspace()?.to_string();
    let o = check_review(c, &i.sequence_id, "careers.approach_approve")?;
    let value =
        out::call_as(c, &o.candidate_id, "outreach.get", "Outreach", json!({ "id": i.sequence_id })).await?;
    let review = crate::approach_consent::review(value, i.step, &i.fingerprint)?;
    let authentication = c.k.ext::<chausar_connect::inbox::direct_email::SenderAuthentication>();
    c.write(|tx| {
        crate::approach_consent::bind(tx, &ws, &o.candidate_id, &i, &review, authentication.as_deref())
    })?;
    if !matches!(c.actor, Actor::Owner | Actor::Person { .. }) {
        // Outreach lets only a person release a message. The candidate's yes is kept and put in
        // front of the owner; it is not used to get around that.
        c.write(|tx| {
            todo(
                tx,
                &ws,
                Some(&o.candidate_id),
                "release_email",
                &format!("release:{}:{}", i.sequence_id, i.fingerprint),
                &format!(
                    "The candidate approved the email to {}. Open it in outreach and approve it to send.",
                    o.company
                ),
                json!({"sequence_id": i.sequence_id, "step": i.step, "fingerprint": i.fingerprint}),
            )
        })?;
        return Ok(json!({"approved": false, "waiting_for": "owner"}));
    }
    out::call_as(
        c,
        &o.candidate_id,
        "outreach.approve",
        "Outreach",
        json!({"id": i.sequence_id, "step": i.step.map(|s| s.to_string()), "fingerprint": i.fingerprint}),
    )
    .await
}

/// Stop anything still going out about this role.
pub fn stop_for(tx: &Tx, ws: &str, opportunity: &str, why: &str) -> Result<()> {
    for s in crate::db::strings(
        tx,
        "SELECT sequence_id FROM careers_outreach WHERE opportunity_id=? AND ended_at IS NULL",
        [opportunity],
    )? {
        stop(tx, ws, &s, why)?;
    }
    Ok(())
}
fn stop(tx: &Tx, ws: &str, sequence: &str, why: &str) -> Result<()> {
    tx.execute(
        "UPDATE careers_outreach SET ended_at=?, ended_why=? WHERE sequence_id=?",
        params![tx.now, why, sequence],
    )?;
    crate::db::after(tx, ws, "outreach.stop", json!({ "id": sequence }), sequence)
}
/// Their employer changed: anything on its way there stops, and outreach hears about it.
pub fn recheck_employer(tx: &Tx, ws: &str, candidate: &str) -> Result<()> {
    let domains = domains(&guard::employers(tx, candidate)?);
    let record: Option<String> =
        tx.query_row("SELECT record_id FROM careers_candidates WHERE id=?", [candidate], |r| r.get(0))?;
    for (s, to) in all(
        tx,
        "SELECT sequence_id, recipient FROM careers_outreach WHERE candidate_id=? AND ended_at IS NULL",
        [candidate],
        |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
    )? {
        if let Some(b) = guard::is_employer(tx, candidate, &to, None)? {
            stop(tx, ws, &s, &b.message)?;
        }
    }
    if opt(tx, "SELECT 1 FROM careers_outreach WHERE candidate_id=? LIMIT 1", [candidate], |_| Ok(()))?
        .is_some()
    {
        crate::db::after(
            tx,
            ws,
            "outreach.exclusions_save",
            exclusions(&record.unwrap_or_else(|| candidate.into()), &domains),
            &format!("{candidate}:{}", tx.now),
        )?;
    }
    Ok(())
}

/// Three emails and a working week without an answer: leave the person alone, look for someone else,
/// and let the role come back later.
pub fn rest_unanswered(tx: &Tx, ws: &str) -> Result<()> {
    let zone = flags::zone(tx, ws)?;
    let done = all(
        tx,
        "SELECT o.id, max(s.sent_at), o.candidate_id FROM careers_opportunities o JOIN careers_sends s ON s.opportunity_id=o.id WHERE o.workspace_id=? AND o.state='working' GROUP BY o.id HAVING max(s.step)>=coalesce((SELECT max(steps) FROM careers_outreach x WHERE x.opportunity_id=o.id),3)",
        [ws],
        |r| Ok((r.get::<_, String>(0)?, r.get::<_, Ms>(1)?, r.get::<_, String>(2)?)),
    )?;
    for (id, last, who) in done {
        if time::working_days(last, tx.now, &zone) >= 5 && out::shut(tx, ws, &who)?.is_none() {
            opportunities::rest(tx, ws, &id, 60, "no answer to three emails")?;
        }
    }
    Ok(())
}

/// Follows what outreach reports. Every branch is safe to run twice.
pub struct Follow;
/// One of our sequences, and what happened to it.
struct Heard<'a> {
    ws: &'a str,
    seq: &'a str,
    candidate: String,
    opportunity: String,
    to: String,
    /// Why it ended, in outreach's words: `reply`, `stop`, `complaint`, `bounce` and others.
    ended_by: String,
    e: &'a Event,
}
#[async_trait::async_trait]
impl Subscriber for Follow {
    async fn on_event(&self, k: &Kernel, e: &Event) -> Result<()> {
        let Some(ws) = e.workspace_id.clone() else { return Ok(()) };
        // The breaker stopped all sending: every candidate waits, so the owner is asked to look.
        if e.kind == "paused" && e.data["all"] == true {
            let why = e.data["reason"].as_str().unwrap_or_default().trim_end_matches('.').to_string();
            let words = format!(
                "Sending is off for everybody: {why}. Only a person can switch it back on, in Outreach."
            );
            return k.db().write_as("system:careers", |tx| {
                flags::raise(tx, &ws, None, "sending", &format!("breaker:{}", e.seq), &words)
            });
        }
        if e.kind == "unclear" {
            return k.db().write_as("system:careers", |tx| crate::whose::unclear(tx, &ws, e));
        }
        if e.kind == "heard"
            && let Some(reply) = e.data["message_id"].as_str()
        {
            k.db().write_as("system:careers", |tx| crate::whose::settled(tx, &ws, reply))?;
        }
        let seq = e.data["sequence_id"].as_str().unwrap_or(&e.entity_id).to_string();
        let ours = k.db().read(|c| {
            opt(
                c,
                "SELECT candidate_id, opportunity_id, recipient FROM careers_outreach WHERE sequence_id=?",
                [&seq],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
        })?;
        let Some((candidate, opportunity, to)) = ours else { return Ok(()) };
        // The event says that it ended. Only the sequence says whether they asked us to stop.
        let ended_by = match e.kind.as_str() {
            "replied" | "stopped" => {
                let v = k
                    .ctx(Actor::system("careers"), Some(&ws))
                    .call("outreach.get", json!({ "id": seq }))
                    .await?;
                v["ended_by"]
                    .as_str()
                    .unwrap_or(if e.kind == "replied" { "reply" } else { "by_hand" })
                    .to_string()
            }
            other => other.to_string(),
        };
        let h = Heard { ws: &ws, seq: &seq, candidate, opportunity, to, ended_by, e };
        k.db().write_as("system:careers", |tx| match e.kind.as_str() {
            "sent" => sent(tx, &h),
            "replied" | "stopped" | "bounced" => ended(tx, &h),
            _ => Ok(()),
        })
    }
}
fn sent(tx: &Tx, h: &Heard) -> Result<()> {
    let step = h.e.data["step"].as_i64().unwrap_or(1);
    if opt(
        tx,
        "SELECT 1 FROM careers_sends WHERE sequence_id=? AND step=?",
        params![h.seq, step],
        |_| Ok(()),
    )?
    .is_some()
    {
        return Ok(());
    }
    tx.execute(
        "INSERT INTO careers_sends(id,workspace_id,candidate_id,opportunity_id,recipient,kind,step,origin,sequence_id,provider_id,sent_at) VALUES(?,?,?,?,?,?,?,'chausar',?,?,?)",
        params![new_id("send"), h.ws, h.candidate, h.opportunity, h.to, if step <= 1 { "first" } else { "follow_up" }, step, h.seq, h.e.data["message_id"].as_str(), h.e.at],
    )?;
    if opportunities::get_in(tx, h.ws, &h.opportunity)?.state == OpportunityState::Accepted {
        opportunities::advance(
            tx,
            &h.opportunity,
            OpportunityEvent::Start,
            Some("the first email went out"),
        )?;
    }
    stages::fire(tx, h.ws, &h.candidate, StageEvent::Send, "an email went out")?;
    crate::db::changed(tx, h.ws, "careers_opportunities", &h.opportunity, "sent")
}
fn ended(tx: &Tx, h: &Heard) -> Result<()> {
    let why = h.e.data["reason"].as_str().unwrap_or(&h.ended_by);
    tx.execute("UPDATE careers_outreach SET ended_at=coalesce(ended_at,?), ended_why=coalesce(ended_why,?) WHERE sequence_id=?", params![h.e.at, why, h.seq])?;
    let kind = match h.ended_by.as_str() {
        k @ ("reply" | "stop" | "complaint") => k,
        "bounce" | "bounced" => {
            tx.execute(
                "UPDATE careers_opportunities SET contact_status='bounced' WHERE id=?",
                [&h.opportunity],
            )?;
            todo(
                tx,
                h.ws,
                Some(&h.candidate),
                "second_contact",
                &format!("bounced:{}", h.seq),
                "An email bounced. Look for another person to write to.",
                json!({ "opportunity_id": h.opportunity }),
            )?;
            return Ok(());
        }
        // We ended it ourselves.
        _ => return Ok(()),
    };
    let n = tx.execute(
        "INSERT INTO careers_replies(id,workspace_id,candidate_id,opportunity_id,origin,provider_id,sender,kind,received_at) VALUES(?,?,?,?,'chausar',?,?,?,?) ON CONFLICT DO NOTHING",
        params![new_id("rep"), h.ws, h.candidate, h.opportunity, format!("outreach:{}", h.seq), h.to, kind, h.e.at],
    )?;
    if n == 0 {
        return Ok(());
    }
    let o = opportunities::get_in(tx, h.ws, &h.opportunity)?;
    if kind != "reply" {
        if OpportunityMachine::could(o.state, OpportunityEvent::Close) {
            opportunities::close(tx, h.ws, &o.id, "they asked not to be contacted")?;
        }
        flags::raise(
            tx,
            h.ws,
            Some(&h.candidate),
            "complaint",
            h.seq,
            &format!(
                "Someone at {} asked not to be contacted. They are blocked and nothing more is sent.",
                o.company
            ),
        )?;
        return messages::tell(
            tx,
            h.ws,
            &h.candidate,
            "contact_declined",
            json!({ "company": o.company }),
            &format!("contact_declined:{}", o.id),
            &Actor::system("careers"),
        );
    }
    if OpportunityMachine::could(o.state, OpportunityEvent::Reply) {
        opportunities::advance(tx, &o.id, OpportunityEvent::Reply, None)?;
    }
    stages::fire(tx, h.ws, &h.candidate, StageEvent::Reply, "an employer replied")?;
    todo(
        tx,
        h.ws,
        Some(&h.candidate),
        "reply",
        &format!("reply:{}", h.seq),
        &format!("{} replied. Tell the candidate and agree the next step.", o.company),
        json!({ "opportunity_id": o.id }),
    )?;
    Ok(())
}
fn waits_for_others(c: &Connection, o: &opportunities::Opportunity) -> Result<bool> {
    let sql =
        "SELECT 1 FROM careers_opportunities WHERE candidate_id=? AND id!=? AND state='working' LIMIT 1";
    Ok(opt(c, sql, [&o.candidate_id, &o.id], |_| Ok(()))?.is_some()
        && opt(
            c,
            "SELECT 1 FROM careers_opportunities WHERE candidate_id=? AND id!=? AND state='replied' LIMIT 1",
            [&o.candidate_id, &o.id],
            |_| Ok(()),
        )?
        .is_none())
}
trait Could: chausar_kernel::Machine {
    fn could(s: Self::State, e: Self::Event) -> bool {
        Self::next(s, e).is_some()
    }
}
impl Could for OpportunityMachine {}

pub fn register(s: &mut Setup) {
    s.subscribe("careers.outreach", &["outreach"], Follow);
    s.subscribe("careers.held", &["outreach"], out::KeepHeld);
    s.subscribe("careers.old_mail", &["inbox"], crate::old_mail::Answers);
    let claims = Arc::new(ClaimLocks::default());
    s.ops.add(
        Op::write("careers.approach_start", "Prepare emails to someone at an employer")
            .describe("Up to three emails from the candidate to one person about a chosen role. Nothing goes out until the candidate approves. Refused for their current employer, for anyone already written to, and while we do not know where they work."),
        move |c: Ctx, i: Start| {
            let claims = claims.clone();
            async move {
                let o = c.read(|db| opportunities::get_in(db, c.workspace()?, &i.opportunity_id))?;
                access::check(&c, &o.candidate_id, "careers.approach_start")?;
                start(&c, i, &claims).await
            }
        },
    );
    s.ops.add(
        Op::write("careers.approach_question", "Prepare an employer email approval question")
            .describe("Send the returned subject and text to the candidate without changes. Record only a direct reply to that email. For an owner asking outside the inbox, use direct and ask for the code in their answer."),
        |c: Ctx, i: crate::approach_consent::Ask| async move { question(&c, i).await },
    );
    s.ops.add(
        Op::write("careers.approach_approve", "Record that a candidate approved an email")
            .describe("Requires the question ID and the candidate's whole direct reply. Checks their employer again first."),
        |c: Ctx, i: ApproveStep| async move { approve(&c, i).await },
    );
    s.ops.add(
        Op::write("careers.reply_read", "Record what an employer's reply means")
            .describe("Interested, not now, no, or wrong person. Use only after reading the reply."),
        |c: Ctx, i: ReplyRead| async move {
            let o = c.read(|db| opportunities::get_in(db, c.workspace()?, &i.opportunity_id))?;
            access::check(&c, &o.candidate_id, "careers.reply_read")?;
            let ws = c.workspace()?.to_string();
            c.write(|tx| {
                match i.intent {
                    Intent::Interested => {
                        stages::fire(
                            tx,
                            &ws,
                            &o.candidate_id,
                            StageEvent::Interview,
                            "an employer wants to talk",
                        )?;
                        flags::raise(
                            tx,
                            &ws,
                            Some(&o.candidate_id),
                            "interview",
                            &o.id,
                            &format!("{} wants to talk about {}.", o.company, o.title),
                        )?;
                    }
                    Intent::NotNow => opportunities::rest(tx, &ws, &o.id, 45, "they said not now")?,
                    Intent::No => opportunities::close(tx, &ws, &o.id, "they said no")?,
                    Intent::WrongPerson => {
                        opportunities::close(tx, &ws, &o.id, "wrong person")?;
                        todo(
                            tx,
                            &ws,
                            Some(&o.candidate_id),
                            "warm_intro",
                            &format!("warm_intro:{}", o.id),
                            &format!(
                                "The person at {} was the wrong one. Ask who the right person is.",
                                o.company
                            ),
                            json!({ "opportunity_id": o.id }),
                        )?;
                    }
                }
                // One no is not the end of it while others may still answer.
                if i.intent != Intent::Interested && waits_for_others(tx, &o)? {
                    let why = "that one came to nothing, others may still answer";
                    stages::fire(tx, &ws, &o.candidate_id, StageEvent::CarryOn, why)?;
                }
                opportunities::get_in(tx, &ws, &o.id)
            })
        },
    );
}
