//! Looking at many messages at once: what went out about a record, and the day's messages waiting
//! for approval. Approving several is approving each, against its own text and recipient.

use super::store::{self, ApprovalMode, Recipient};
use super::{Ended, SequenceState, StepState, edit, is_live, plan};
use crate::outside::Account;
use crate::preflight::Verdict;
use crate::{About, From, calendar, settings};
use chausar_kernel::rusqlite::{Connection, params};
use chausar_kernel::{Code, Ctx, Error, Ms, Result};
use chrono::NaiveDate;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct AboutQuery {
    #[serde(rename = "type")]
    pub kind: String,
    pub id: String,
    /// Only sequences for this purpose.
    #[serde(default)]
    pub purpose: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct AboutSequence {
    pub id: String,
    pub state: SequenceState,
    pub purpose: String,
    pub ended_by: Option<Ended>,
    pub sent: u32,
    pub last_sent_at: Option<Ms>,
    pub next_at: Option<Ms>,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct AboutRecord {
    /// Messages that went out in sequences, including any we cannot confirm.
    pub sent: u32,
    /// The day of the last one, in the workspace's timezone.
    pub last_sent_on: Option<String>,
    /// Messages written but not gone, in sequences still open.
    pub waiting: u32,
    /// Sequences they answered.
    pub replied: u32,
    /// Sequences that ended without an answer: stopped, or the address did not work.
    pub stopped: u32,
    pub sequences: Vec<AboutSequence>,
}

/// Counted from the messages and their receipts each time. A receipt that says it did not happen
/// wins over our own note that it did.
pub fn about(c: &Connection, ws: &str, i: &AboutQuery) -> Result<AboutRecord> {
    let tz = calendar::zone(c, ws, None)?;
    let mut q = c.prepare_cached("SELECT id FROM outreach_sequences WHERE workspace_id=?1 AND about_type=?2 AND about_id=?3 AND (?4 IS NULL OR purpose=?4) ORDER BY created_at DESC, id DESC")?;
    let ids: Vec<String> = q
        .query_map(params![ws, i.kind, i.id, i.purpose], |r| r.get(0))?
        .collect::<chausar_kernel::rusqlite::Result<_>>()?;
    let mut gone = c.prepare_cached(
        "SELECT coalesce(s.sent_at, s.sending_at) FROM outreach_steps s LEFT JOIN receipts r ON r.id=s.receipt_id
         WHERE s.sequence_id=? AND s.state IN ('sending','sent','uncertain','bounced') AND (r.state IS NULL OR r.state NOT IN ('failed','not_done'))",
    )?;
    let mut out = AboutRecord::default();
    let mut last: Option<Ms> = None;
    for id in ids {
        let s = store::get(c, &id)?;
        let times: Vec<Option<Ms>> =
            gone.query_map([&id], |r| r.get(0))?.collect::<chausar_kernel::rusqlite::Result<_>>()?;
        let last_here = times.iter().flatten().max().copied();
        last = last.max(last_here);
        out.sent += times.len() as u32;
        if is_live(s.state) {
            out.waiting += store::steps(c, &id)?
                .iter()
                .filter(|st| matches!(st.state, StepState::Draft | StepState::Approved))
                .count() as u32;
        }
        out.replied += u32::from(s.state == SequenceState::Replied);
        out.stopped += u32::from(matches!(s.state, SequenceState::Stopped | SequenceState::Bounced));
        out.sequences.push(AboutSequence {
            id,
            state: s.state,
            purpose: s.purpose,
            ended_by: s.ended_by,
            sent: times.len() as u32,
            last_sent_at: last_here,
            next_at: s.next_at,
        });
    }
    out.last_sent_on = last.map(|t| calendar::local(t, tz).format("%Y-%m-%d").to_string());
    Ok(out)
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct PreparedQuery {
    /// Up to the end of this day, such as `2026-03-02`. Today, if left out.
    pub day: Option<String>,
    pub limit: Option<u32>,
}
/// One message as the person approving it reads it.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Prepared {
    /// Sequence.
    pub id: String,
    pub step: String,
    pub n: u32,
    /// How many messages the sequence has.
    pub of: u32,
    pub recipient: Recipient,
    pub from: From,
    pub sender: Option<String>,
    pub about: Option<About>,
    pub purpose: String,
    pub approval: ApprovalMode,
    pub subject: Option<String>,
    pub text: String,
    pub due_at: Option<Ms>,
    /// Approves exactly this text, to this person, from this account.
    pub fingerprint: String,
    pub checks: Verdict,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct PreparedPage {
    pub messages: Vec<Prepared>,
    /// How many there are in all, when more than the limit.
    pub total: u32,
}

pub fn prepared(
    c: &Connection,
    ws: &str,
    i: &PreparedQuery,
    accounts: &[Account],
    now: Ms,
) -> Result<PreparedPage> {
    let tz = calendar::zone(c, ws, None)?;
    let end = match &i.day {
        Some(d) => {
            let day: NaiveDate = d
                .trim()
                .parse()
                .map_err(|_| Error::invalid("Write the day as a date, such as 2026-03-02."))?;
            calendar::next_midnight(calendar::instant(day.and_time(chrono::NaiveTime::MIN), tz), tz)
        }
        None => calendar::next_midnight(now, tz),
    };
    let mut q = c.prepare_cached("SELECT id FROM outreach_sequences WHERE workspace_id=? AND state='needs_approval' ORDER BY created_at, id")?;
    let ids: Vec<String> =
        q.query_map([ws], |r| r.get(0))?.collect::<chausar_kernel::rusqlite::Result<_>>()?;
    let mut out = vec![];
    for id in ids {
        let s = store::get(c, &id)?;
        let steps = store::steps(c, &id)?;
        let due = plan::projected(c, &s, &steps, now)?;
        // Only the next one: whether a later one is wanted depends on what they answer.
        let Some((st, due)) = steps.iter().zip(due).find(|(st, _)| st.state == StepState::Draft) else {
            continue;
        };
        // Measured without the undo time, so something to approve late today still shows today.
        let undo = i64::from(settings::load(c, ws)?.undo_minutes) * chausar_kernel::MINUTE;
        if due.is_some_and(|d| d - undo >= end) {
            continue;
        }
        let sender = accounts.iter().find(|a| a.id == s.connection_id).map(|a| a.label.clone());
        out.push(Prepared {
            step: st.id.clone(),
            n: st.n,
            of: steps.len() as u32,
            fingerprint: store::fingerprint(&s, st, sender.as_deref()),
            checks: edit::judge(c, &s, st, accounts, now, true)?,
            subject: st.subject.clone(),
            text: st.text.clone(),
            due_at: due,
            sender,
            id: s.id,
            recipient: Recipient { name: s.name, address: s.address, channel: s.channel },
            from: From { connection_id: s.connection_id },
            about: s.about,
            purpose: s.purpose,
            approval: s.approval,
        });
    }
    out.sort_by_key(|p| p.due_at);
    let total = out.len() as u32;
    out.truncate(i.limit.unwrap_or(200).min(500) as usize);
    Ok(PreparedPage { messages: out, total })
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ApproveOne {
    /// Sequence.
    pub id: String,
    /// The message, by id or number.
    pub step: String,
    pub fingerprint: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ApproveMany {
    /// Only messages the person has opened and read.
    pub messages: Vec<ApproveOne>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ApprovedOne {
    pub id: String,
    pub step: String,
    pub approved: bool,
    /// Why not.
    pub problem: Option<Error>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ApprovedMany {
    pub approved: u32,
    pub results: Vec<ApprovedOne>,
}

/// Each in its own transaction: one that changed or is not allowed does not hold back the others.
pub async fn approve_many(c: &Ctx, ws: &str, i: ApproveMany, accounts: &[Account]) -> Result<ApprovedMany> {
    if i.messages.is_empty() || i.messages.len() > 200 {
        return Err(Error::invalid("Approve between 1 and 200 messages at a time."));
    }
    let mut results = vec![];
    for m in i.messages {
        let one = edit::OutreachApprove {
            id: m.id.clone(),
            step: Some(m.step.clone()),
            fingerprint: m.fingerprint,
        };
        let done = match edit::facts(c, ws, &one).await {
            Ok(f) => c.write(|tx| edit::approve(&c.k, tx, ws, &one, accounts, &c.actor, &f)),
            Err(e) => Err(e),
        };
        let problem = match done {
            Ok(()) => None,
            Err(e) if e.code == Code::Internal => return Err(e),
            Err(e) => Some(e),
        };
        results.push(ApprovedOne { id: m.id, step: m.step, approved: problem.is_none(), problem });
    }
    Ok(ApprovedMany { approved: results.iter().filter(|r| r.approved).count() as u32, results })
}
