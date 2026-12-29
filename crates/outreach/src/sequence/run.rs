//! Sending one step. The order is what makes it safe:
//!
//! 1. Look at the conversation. Anything from them that has not been dealt with holds the message.
//! 2. In one transaction check everything again (state, approval, time, rules, the owner's
//!    permissions, limits) and record that the step is being sent.
//! 3. Hand it to `inbox.send`, as the person who approved it, under a key that names this one message.
//! 4. Record the answer. If there is no clear answer the step is `uncertain`, and nothing but
//!    evidence or a person moves it on.
//!
//! A crash after 2 leaves the step `sending`, which the next start turns into `uncertain`.

use super::store::{self, Seq, Step, fingerprint};
use super::{Ended, SequenceState, StepEvent, StepMachine, StepState, authority, edit, plan, release};
use crate::outside::{self, Account};
use crate::preflight::{Block, BlockKind};
use crate::{limits, settings};
use chausar_kernel::rusqlite::{OptionalExtension, params};
use chausar_kernel::{
    Actor, Code, Ctx, Error, Facts, JobCtx, JobHandler, Kernel, MINUTE, Ms, Outcome, Result, Tx,
};
use serde::Deserialize;
use serde_json::{Value, json};

/// Tries before a person is asked to look, when the service is merely unavailable.
const TRIES: u32 = 5;

#[derive(Debug, Deserialize)]
struct Payload {
    sequence_id: String,
    step_id: String,
    plan: i64,
}
pub struct Sender;

#[async_trait::async_trait]
impl JobHandler for Sender {
    async fn run(&self, job: JobCtx) -> Result<Outcome> {
        let p: Payload = job.payload()?;
        let Ok(s) = job.read(|c| store::get(c, &p.sequence_id)) else { return Outcome::done() };
        if s.plan != p.plan || s.state != SequenceState::Active {
            return Outcome::done();
        }
        let ctx = job.k.ctx(Actor::system("outreach"), Some(&s.workspace_id)).with_cancel(job.cancel.clone());
        let accounts = match outside::accounts(&ctx).await {
            Ok(a) => a,
            // Without knowing who it would go out as, nothing goes out.
            Err(e) => return later(&ctx, &p, "The connected accounts could not be read.", Some(&e)),
        };
        match outside::unseen_replies(&ctx, &s).await {
            Ok(false) => {}
            Ok(true) => return hold(&ctx, &p, ctx.k.now() + MINUTE),
            Err(e) => {
                return later(
                    &ctx,
                    &p,
                    "The conversation could not be read, so the message is waiting.",
                    Some(&e),
                );
            }
        }
        let Some(st) = job.read(|c| Ok(store::steps(c, &s.id)?.into_iter().find(|x| x.id == p.step_id)))?
        else {
            return Outcome::done();
        };
        // Sent as whoever approved it, if they still may.
        let by = match &st.approved_as {
            Some(a) => match authority::stands(&ctx, a).await {
                Ok(yes) => yes.then(|| a.clone()),
                Err(e) => {
                    return later(&ctx, &p, "Who approved this could not be checked.", Some(&e));
                }
            },
            None => None,
        };
        let m = authority::message(&s, &st);
        let facts = match authority::facts(&ctx, &m).await {
            Ok(f) => f,
            Err(e) => return later(&ctx, &p, "The inbox could not be asked about this message.", Some(&e)),
        };
        // The words of a template can change at WhatsApp between the yes and now: read them again.
        if let Some(t) = &st.template {
            let why = match crate::wording::filled(&ctx, &s.connection_id, t).await {
                Ok(now) if crate::wording::squash(&now) == crate::wording::squash(&st.text) => None,
                Ok(_) => Some("What the template says changed at WhatsApp since you said yes. Read it again, then approve it again.".to_string()),
                Err(e) if e.code.is_transient() => {
                    return later(&ctx, &p, "The words of the template could not be read, so the message is waiting.", Some(&e));
                }
                Err(e) => Some(format!("Chausar no longer knows what the template says. {}", e.message)),
            };
            if let Some(why) = why {
                ctx.write(|tx| match current(tx, &p)? {
                    Some((s, st)) => {
                        edit::void(tx, &s, Some(&st.id), &why)?;
                        trouble(tx, &s, &st, &why)
                    }
                    None => Ok(()),
                })?;
                return Outcome::done();
            }
        }
        // The files that go with it are looked at again, one by one: the yes was for those files.
        for f in &st.files {
            let why = match chausar_connect::attach::fresh(&ctx, &s.channel, std::slice::from_ref(f)).await {
                Ok(_) => None,
                Err(e) if e.code.is_transient() => {
                    return later(&ctx, &p, "A file could not be read, so the message is waiting.", Some(&e));
                }
                Err(e) if e.code == Code::Conflict => {
                    Some(format!("{} Read it again, then approve it again.", e.message))
                }
                Err(e) => Some(format!("The file {} cannot go: {}", f.name, e.message)),
            };
            if let Some(why) = why {
                ctx.write(|tx| match current(tx, &p)? {
                    Some((s, st)) => {
                        edit::void(tx, &s, Some(&st.id), &why)?;
                        trouble(tx, &s, &st, &why)
                    }
                    None => Ok(()),
                })?;
                return Outcome::done();
            }
            // Nothing is sent while a command an agent started is running beside the file: it could
            // change it between now and the send.
            match ctx.call("files.near", json!({ "id": f.id })).await {
                Ok(v) if v["running"].as_array().is_some_and(|r| !r.is_empty()) => {
                    return later(
                        &ctx,
                        &p,
                        "A command is running next to a file of this message, so it is waiting for it to end.",
                        None,
                    );
                }
                Ok(_) => {}
                Err(e) => {
                    return later(
                        &ctx,
                        &p,
                        "A file could not be looked at, so the message is waiting.",
                        Some(&e),
                    );
                }
            }
        }
        let ready = ctx.write(|tx| begin(&ctx.k, tx, &p, &accounts, by.is_some(), &m, &facts))?;
        let (true, Some(by)) = (ready, by) else { return Outcome::done() };
        let answer = ctx.clone().with_actor(by).call(authority::SEND, m).await;
        // Being shut down mid-send: say nothing now. The next start finds it `sending`.
        if answer.as_ref().is_err_and(|e| e.code == Code::Cancelled) && ctx.k.stopping().is_cancelled() {
            return Err(Error::new(Code::Cancelled, "Stopped while sending."));
        }
        let queued = matches!(&answer, Ok(v) if v["state"] == "queued");
        // The inbox would send it by itself later, after our checks. Take it back and do it again then.
        let discarded = if queued {
            let id = answer
                .as_ref()
                .ok()
                .and_then(|v| v["message"]["id"].as_str())
                .unwrap_or_default()
                .to_string();
            ctx.call("inbox.discard", json!({ "id": id })).await.is_ok()
        } else {
            false
        };
        ctx.write(|tx| finish(tx, &p, &answer, discarded))?;
        Outcome::done()
    }

    async fn gave_up(&self, k: &Kernel, job: &chausar_kernel::job::Job, error: &Error) {
        let Ok(p) = serde_json::from_value::<Payload>(job.payload.clone()) else { return };
        let done = k.db().write(|tx| {
            let Some((s, st)) = found(tx, &p)? else { return Ok(()) };
            if st.state == StepState::Sending {
                lose(tx, &s, &st, &error.message)
            } else if s.plan == p.plan {
                trouble(tx, &s, &st, &error.message)
            } else {
                Ok(())
            }
        });
        if let Err(e) = done {
            tracing::error!(error = ?e, sequence = %p.sequence_id, "could not record a failed send");
        }
    }
}

fn step(tx: &Tx, p: &Payload) -> Result<Step> {
    store::steps(tx, &p.sequence_id)?
        .into_iter()
        .find(|s| s.id == p.step_id)
        .ok_or_else(|| Error::not_found("message", &p.step_id))
}
/// Nothing when the person was forgotten in the meantime.
fn found(tx: &Tx, p: &Payload) -> Result<Option<(Seq, Step)>> {
    let Some(s) = store::find(tx, &p.sequence_id)? else { return Ok(None) };
    Ok(Some((s, step(tx, p)?)))
}
/// The plan this job was made for is still the plan.
fn current(tx: &Tx, p: &Payload) -> Result<Option<(Seq, Step)>> {
    Ok(found(tx, p)?.filter(|(s, _)| s.plan == p.plan && s.state == SequenceState::Active))
}
fn hold(ctx: &Ctx, p: &Payload, until: Ms) -> Result<Outcome> {
    ctx.write(|tx| {
        if let Some((s, _)) = current(tx, p)? { super::refresh(tx, &s.id, Some(until)) } else { Ok(()) }
    })?;
    Outcome::done()
}
/// Something we depend on did not answer. Try again a few times, then ask.
fn later(ctx: &Ctx, p: &Payload, why: &str, e: Option<&Error>) -> Result<Outcome> {
    tracing::warn!(error = ?e, sequence = %p.sequence_id, why);
    ctx.write(|tx| if let Some((s, st)) = current(tx, p)? { again(tx, &s, &st, why, None) } else { Ok(()) })?;
    Outcome::done()
}
fn again(tx: &Tx, s: &Seq, st: &Step, why: &str, at: Option<Ms>) -> Result<()> {
    let tries = st.tries + 1;
    tx.execute("UPDATE outreach_steps SET tries=? WHERE id=?", params![tries, st.id])?;
    if tries >= TRIES {
        return trouble(tx, s, st, why);
    }
    super::refresh(tx, &s.id, Some(at.unwrap_or(tx.now + (5 * MINUTE) * (1 << tries.min(6)))))
}
/// Park it for a person, with the reason.
fn trouble(tx: &Tx, s: &Seq, st: &Step, why: &str) -> Result<()> {
    tx.execute("UPDATE outreach_steps SET problem=? WHERE id=?", params![why, st.id])?;
    super::refresh(tx, &s.id, None)
}

/// Every check, at the last moment, in one transaction. `true`: `message` goes now.
fn begin(
    k: &Kernel,
    tx: &Tx,
    p: &Payload,
    accounts: &[Account],
    approver: bool,
    message: &Value,
    facts: &Facts,
) -> Result<bool> {
    let Some((s, st)) = current(tx, p)? else { return Ok(false) };
    let steps = store::steps(tx, &s.id)?;
    if st.state != StepState::Approved || store::next(&steps).is_none_or(|n| n.id != st.id) {
        super::refresh(tx, &s.id, None)?;
        return Ok(false);
    }
    // A reply that has arrived but not been read yet, in any conversation with them.
    if unread(tx, &s)? {
        super::refresh(tx, &s.id, Some(tx.now + MINUTE))?;
        return Ok(false);
    }
    let Some(from) = accounts.iter().find(|a| a.id == s.connection_id && a.usable) else {
        trouble(
            tx,
            &s,
            &st,
            "The account this goes out from is not connected. Connect it again, then resume.",
        )?;
        return Ok(false);
    };
    let fits = st.approved_fingerprint.as_deref() == Some(fingerprint(&s, &st, Some(&from.label)).as_str());
    let expired = st.approved_until.is_none_or(|t| tx.now > t);
    if !fits || expired || !approver {
        let why = if !fits {
            "The sending account changed since you approved this."
        } else if expired {
            "The approval ran out before the message could go."
        } else {
            "Whoever approved this may no longer approve messages. Approve it again."
        };
        edit::void(tx, &s, if fits { Some(&st.id) } else { None }, why)?;
        super::refresh(tx, &s.id, None)?;
        tx.execute("UPDATE outreach_sequences SET reason=? WHERE id=?", params![why, s.id])?;
        return Ok(false);
    }
    // Somebody else's yes can be taken back after the owner gave theirs.
    if let Some(why) = release::withheld(k, tx, &s, &st, Some(&from.label))? {
        edit::void(tx, &s, Some(&st.id), why.why())?;
        super::refresh(tx, &s.id, None)?;
        tx.execute("UPDATE outreach_sequences SET reason=? WHERE id=?", params![why.why(), s.id])?;
        return Ok(false);
    }
    // What it was written on has to still be so, looked at again now, in this same transaction.
    if let Some(why) = crate::condition::broken(tx, &s.workspace_id, &st.only_while)? {
        plan::skip_timed(tx, &s, &st, &why)?;
        super::refresh(tx, &s.id, None)?;
        return Ok(false);
    }
    let undo = i64::from(settings::load(tx, &s.workspace_id)?.undo_minutes) * MINUTE;
    let ready = st.approved_at.unwrap_or(tx.now) + undo;
    if tx.now < ready {
        super::refresh(tx, &s.id, Some(ready))?;
        return Ok(false);
    }
    // A message for a set time is never sent late: its time went, or came to quiet hours, so it is left out.
    if st.at.is_some() || st.after_hours.is_some() {
        let from = steps
            .iter()
            .take_while(|x| x.id != st.id)
            .filter_map(|x| x.sent_at.or(x.sending_at))
            .last()
            .unwrap_or(s.created_at);
        let set = settings::load(tx, &s.workspace_id)?;
        let tz = crate::calendar::zone(tx, &s.workspace_id, s.timezone.as_deref())?;
        let last: Option<Ms> = tx.query_row(
            "SELECT max(coalesce(x.sent_at, x.sending_at)) FROM outreach_steps x JOIN outreach_sequences q ON q.id=x.sequence_id WHERE q.workspace_id=?1 AND q.match_key=?2 AND x.state IN ('sent','sending','uncertain')",
            params![s.workspace_id, s.match_key],
            |r| r.get(0),
        )?;
        if let Some(Err(why)) = crate::calendar::timed(&st, from, tx.now, s.created_at, last, tz, &set) {
            plan::skip_timed(tx, &s, &st, &why)?;
            super::refresh(tx, &s.id, None)?;
            return Ok(false);
        }
    }
    let verdict = edit::judge(tx, &s, &st, accounts, tx.now, true)?;
    if !verdict.ok
        && (st.at.is_some() || st.after_hours.is_some())
        && verdict.blocks.iter().all(|b| b.code == "quiet_hours")
    {
        plan::skip_timed(
            tx,
            &s,
            &st,
            "Its time fell in quiet hours and there was no earlier moment to send it.",
        )?;
        super::refresh(tx, &s.id, None)?;
        return Ok(false);
    }
    if !verdict.ok {
        blocked(tx, &s, &st, &verdict.blocks)?;
        return Ok(false);
    }
    // The rules were asked about this message as it was a moment ago.
    if authority::message(&s, &st) != *message {
        super::refresh(tx, &s.id, Some(tx.now + MINUTE))?;
        return Ok(false);
    }
    if let Some(why) = authority::forbidden(tx, &s, facts)? {
        trouble(tx, &s, &st, &format!("{why} Change that permission and resume, or stop this sequence."))?;
        return Ok(false);
    }
    if s.unasked
        && let Some(other) = super::claim_first(tx, &s)?
    {
        tracing::info!(sequence = %s.id, %other, "a first message about this already went to them");
        super::end(tx, &s.id, Ended::Duplicate, "They already got a first message about this.")?;
        return Ok(false);
    }
    let who = crate::address::Address::parse(&s.address, Some(&s.channel))?;
    limits::reserve(tx, &s.workspace_id, &who, &s.channel, &st.text, Some((&st.send_key(), &st.id)))?;
    tx.advance::<StepMachine>(&st.id, StepEvent::Send, None)?;
    tx.execute("UPDATE outreach_steps SET sending_at=?, problem=NULL WHERE id=?", params![tx.now, st.id])?;
    super::touch(tx, &s)?;
    Ok(true)
}
fn unread(tx: &Tx, s: &Seq) -> Result<bool> {
    let waiting: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM outreach_replies WHERE workspace_id=?1 AND state IN ('new','unclear') AND (match_key=?2 OR thread_id=?3))",
        params![s.workspace_id, s.match_key, s.thread_id],
        |r| r.get(0),
    )?;
    if waiting {
        return Ok(true);
    }
    // Arrived in the inbox a moment ago and not passed on to us yet.
    let cursor: Option<i64> = tx
        .query_row("SELECT seq FROM event_cursors WHERE name=?", [crate::reply::CURSOR], |r| r.get(0))
        .optional()?;
    let Some(cursor) = cursor else { return Ok(false) };
    Ok(tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM events WHERE seq>? AND topic='inbox' AND kind='received' AND workspace_id=?)",
        params![cursor, s.workspace_id],
        |r| r.get(0),
    )?)
}

/// What each kind of refusal means for the rest of the sequence.
fn blocked(tx: &Tx, s: &Seq, st: &Step, blocks: &[Block]) -> Result<()> {
    let words = blocks.iter().map(|b| b.message.as_str()).collect::<Vec<_>>().join(" ");
    let has = |k: BlockKind| blocks.iter().any(|b| b.kind == k);
    let code = |c: &str| blocks.iter().any(|b| b.code == c);
    // What it was written on changed while it was being sent: it did not go, and now it never will.
    if code("condition_changed") {
        plan::skip_timed(tx, s, st, &words)?;
        return super::refresh(tx, &s.id, None);
    }
    if code("recipient_changed") || code("sender_changed") || has(BlockKind::Text) {
        edit::void(tx, s, Some(&st.id), &words)?;
        trouble(tx, s, st, &words)
    } else if has(BlockKind::Person) {
        super::end(
            tx,
            &s.id,
            if code("suppressed") {
                Ended::Listed
            } else if code("no_consent") {
                Ended::Stop
            } else {
                Ended::Rule
            },
            &words,
        )
    } else if code("suppression_unreadable") {
        again(tx, s, st, &words, Some(tx.now + 15 * MINUTE))
    } else if code("breaker_open") {
        // Switching sending back on sets the timer again.
        plan::unplan(tx, s)?;
        tx.execute("UPDATE outreach_sequences SET reason=? WHERE id=?", params![words, s.id])?;
        super::touch(tx, s)
    } else if has(BlockKind::Setup) {
        trouble(tx, s, st, &words)
    } else {
        let until = blocks.iter().filter_map(|b| b.until).max().unwrap_or(tx.now + 15 * MINUTE);
        super::refresh(tx, &s.id, Some(until))?;
        tx.execute("UPDATE outreach_sequences SET reason=? WHERE id=?", params![words, s.id])?;
        Ok(())
    }
}

/// We no longer know whether it left.
fn lose(tx: &Tx, s: &Seq, st: &Step, why: &str) -> Result<()> {
    tx.advance::<StepMachine>(&st.id, StepEvent::LoseTrack, Some(why))?;
    super::reconcile::link(tx, s, st)?;
    super::refresh(tx, &s.id, None)
}
/// It certainly did not leave.
fn returned(tx: &Tx, s: &Seq, st: &Step, fresh_key: bool) -> Result<()> {
    tx.advance::<StepMachine>(&st.id, StepEvent::NotSent, None)?;
    super::uncount(tx, s, st)?;
    tx.execute(
        "UPDATE outreach_steps SET sending_at=NULL, attempt=attempt+? WHERE id=?",
        params![i64::from(fresh_key), st.id],
    )?;
    Ok(())
}

fn finish(tx: &Tx, p: &Payload, answer: &Result<Value>, discarded: bool) -> Result<()> {
    let Some((s, st)) = found(tx, p)? else { return Ok(()) };
    if st.state != StepState::Sending {
        return Ok(());
    }
    let note = |v: &Value| -> Result<()> {
        let m = &v["message"];
        tx.execute(
            "UPDATE outreach_steps SET message_id=coalesce(?,message_id), external_id=?, rfc_message_id=?, receipt_id=coalesce(?,receipt_id) WHERE id=?",
            params![m["id"].as_str(), m["external_id"].as_str(), m["meta"]["message_id"].as_str().map(crate::reply::matching::bare_id), m["receipt_id"].as_str(), st.id],
        )?;
        tx.execute(
            "UPDATE outreach_sequences SET thread_id=coalesce(thread_id,?) WHERE id=?",
            params![m["thread_id"].as_str(), s.id],
        )?;
        Ok(())
    };
    match answer {
        Ok(v) => match v["state"].as_str().unwrap_or_default() {
            "sent" | "delivered" | "read" => {
                note(v)?;
                tx.advance::<StepMachine>(&st.id, StepEvent::Accept, None)?;
                tx.execute(
                    "UPDATE outreach_steps SET sent_at=?, tries=0 WHERE id=?",
                    params![tx.now, st.id],
                )?;
                super::announce(tx, &s, "sent", Some(&step(tx, p)?), None)?;
                super::refresh(tx, &s.id, None)
            }
            "queued" if discarded => {
                returned(tx, &s, &st, true)?;
                let at = v["scheduled_for"].as_i64().unwrap_or(tx.now + 15 * MINUTE);
                super::refresh(tx, &s.id, Some(at))
            }
            // Only written down, or thrown away in the inbox: it did not go and will not go by itself.
            "draft" | "failed" | "discarded" => {
                returned(tx, &s, &st, true)?;
                trouble(tx, &s, &st, "The message was not sent. Check it in the inbox, then resume.")
            }
            _ => {
                note(v)?;
                lose(tx, &s, &st, "The inbox could not say whether it was sent.")
            }
        },
        Err(e) => {
            let data = e.data.clone().unwrap_or(Value::Null);
            tx.execute(
                "UPDATE outreach_steps SET message_id=coalesce(?,message_id), receipt_id=coalesce(?,receipt_id) WHERE id=?",
                params![data["message_id"].as_str(), data["receipt_id"].as_str(), st.id],
            )?;
            match e.code {
                // These are the answers the inbox gives before anything leaves.
                Code::Denied => {
                    returned(tx, &s, &st, false)?;
                    let blocks: Vec<Block> =
                        serde_json::from_value(data["blocks"].clone()).unwrap_or_default();
                    if blocks.is_empty() {
                        trouble(tx, &s, &st, &e.message)
                    } else {
                        blocked(tx, &s, &step(tx, p)?, &blocks)
                    }
                }
                c if c.is_transient() && c != Code::Timeout => {
                    returned(tx, &s, &st, false)?;
                    again(tx, &s, &st, &e.message, None)
                }
                Code::InvalidInput
                | Code::NotFound
                | Code::NotAllowedNow
                | Code::AuthRequired
                | Code::Missing
                | Code::ApprovalRequired
                | Code::BudgetExceeded
                | Code::Conflict => {
                    returned(tx, &s, &st, false)?;
                    let why = [Some(e.message.as_str()), e.recovery.as_deref()]
                        .into_iter()
                        .flatten()
                        .collect::<Vec<_>>()
                        .join(" ");
                    trouble(tx, &s, &st, &why)
                }
                // Uncertain, timed out, cancelled or broken: it may have left.
                _ => lose(tx, &s, &st, &e.message),
            }
        }
    }
}

/// At start: whatever was on its way when we stopped may or may not have left.
pub fn recover(tx: &Tx) -> Result<u32> {
    let mut q = tx.prepare("SELECT sequence_id, id FROM outreach_steps WHERE state='sending'")?;
    let found: Vec<(String, String)> =
        q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<chausar_kernel::rusqlite::Result<_>>()?;
    for (seq, id) in &found {
        let s = store::get(tx, seq)?;
        let st = store::steps(tx, seq)?
            .into_iter()
            .find(|x| &x.id == id)
            .ok_or_else(|| Error::not_found("message", id))?;
        lose(tx, &s, &st, "Chausar stopped while this was being sent.")?;
    }
    // Repair lost links from earlier releases without polling on every start.
    let mut q = tx.prepare("SELECT DISTINCT x.sequence_id FROM outreach_steps x JOIN outreach_sequences s ON s.id=x.sequence_id WHERE x.state='uncertain' AND x.message_id IS NULL AND s.purpose='job_application'")?;
    let ids =
        q.query_map([], |r| r.get::<_, String>(0))?.collect::<chausar_kernel::rusqlite::Result<Vec<_>>>()?;
    for id in ids {
        let s = store::get(tx, &id)?;
        for st in store::steps(tx, &id)? {
            if st.state == StepState::Uncertain && st.message_id.is_none() {
                super::reconcile::link(tx, &s, &st)?;
            }
        }
    }
    plan::replan_all(tx, None)?;
    Ok(found.len() as u32)
}
