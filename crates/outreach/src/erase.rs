//! Taking everything outreach holds about a client's records out, when the client leaves
//! (`outreach.forget_about`). Unlike forgetting a person this puts nobody on a never-write list and
//! lifts nobody from one: the same person may owe another client too, and someone who asked us to stop
//! stays stopped for everyone.
//!
//! What goes: the recipient's name and address, subjects, texts, replies and what was read from them,
//! and what hangs on them (answered requests for approval, the readable parts of receipts, events,
//! the copies among the records). What stays, per sequence: purpose, dates, counts, how it ended, so
//! the figures that are worked out from them come out the same.

use crate::About;
use crate::sequence::store::{self, Seq};
use crate::sequence::{self, Ended, StepState, is_live};
use chausar_kernel::approval::{ApprovalEvent, ApprovalMachine};
use chausar_kernel::forget::GONE;
use chausar_kernel::rusqlite::{Connection, params};
use chausar_kernel::{Kept, Result, Tx};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeSet;

/// What stands in the place of a removed text, and of a removed address.
pub const REMOVED: &str = "[removed]";
/// A match key no address can have, so nothing is ever found by it again.
pub fn key_of(sequence: &str) -> String {
    format!("removed:{sequence}")
}
pub fn is_removed(s: &Seq) -> bool {
    s.match_key.starts_with("removed:")
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "OutreachForgetAbout")]
pub struct ForgetAbout {
    /// The records whose messages go: the client's customers and the like. Anything outreach wrote
    /// about or on the basis of one of them.
    pub about: Vec<About>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "OutreachRemovedCount")]
pub struct Count {
    /// What was taken out, such as `names` or `texts`.
    pub kind: String,
    pub count: u32,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "OutreachByAbout")]
pub struct ByAbout {
    /// The type of the record the sequences were about, such as `od_invoice`; empty when they
    /// were about none.
    #[serde(rename = "type")]
    pub kind: String,
    pub sequences: u32,
    pub messages: u32,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "OutreachNotTouched")]
pub struct NotTouched {
    pub sequence_id: String,
    /// The message number.
    pub step: u32,
    /// `uncertain` (we do not know whether it left) or `sending` (it is leaving now).
    pub why: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "OutreachErased")]
pub struct Erased {
    pub records: u32,
    /// Sequences found about these records, whether or not they were already cleared.
    pub sequences: u32,
    /// Messages in them.
    pub messages: u32,
    /// Sequences that were still open and were stopped first.
    pub stopped: u32,
    /// Sequences cleared by this call.
    pub cleared: u32,
    pub removed: Vec<Count>,
    pub kept: Vec<Kept>,
    /// Sequences with a message whose outcome is not known yet. They are named and left whole: say
    /// what happened to the message (`outreach.settle`), then run this again.
    pub not_touched: Vec<NotTouched>,
    /// The sequences found, by the type of the record each was about (not the one it rests on), so
    /// a letter can tell reminders to customers from letters to the client. Adds up to `sequences`
    /// and `messages`.
    pub by_about: Vec<ByAbout>,
    /// The conversations in the inbox that belonged to these sequences, by their ids in the inbox
    /// (not names or addresses). Those are the inbox's own to remove; a conversation another
    /// sequence is still in is left out. Said once: a second call does not have them.
    pub threads: Vec<String>,
}

/// Sequences about these records, by what they were about or rested on.
fn found(c: &Connection, ws: &str, about: &[About]) -> Result<Vec<Seq>> {
    let ids = serde_json::to_string(&about.iter().map(|a| a.id.as_str()).collect::<Vec<_>>())?;
    let mut q = c.prepare(
        "SELECT id FROM outreach_sequences WHERE workspace_id=?1 AND (about_id IN (SELECT value FROM json_each(?2))
           OR json_extract(basis,'$.id') IN (SELECT value FROM json_each(?2))) ORDER BY created_at, id",
    )?;
    let ids: Vec<String> =
        q.query_map(params![ws, ids], |r| r.get(0))?.collect::<chausar_kernel::rusqlite::Result<_>>()?;
    ids.iter().map(|id| store::get(c, id)).collect()
}

/// For the approval: the sequences and how many messages, as a hash that changes when either does.
pub fn preview(c: &Connection, ws: &str, about: &[About]) -> Result<(usize, usize, String)> {
    let seqs = found(c, ws, about)?;
    let mut messages = 0;
    let mut ids = vec![];
    for s in &seqs {
        messages += store::steps(c, &s.id)?.len();
        ids.push(format!("{}:{}", s.id, is_removed(s)));
    }
    let mut records: Vec<String> = about.iter().map(|a| format!("{}:{}", a.kind, a.id)).collect();
    records.sort();
    records.dedup();
    Ok((seqs.len(), messages, store::digest(&json!(["forget_about", records, ids]))))
}

/// What the question about forgetting shows, before anything goes: to how many people, how many
/// messages, from when to when, how many were really sent, and how many an agent wrote. Taken from
/// the same list `erase` works on.
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "OutreachForgetShown")]
pub struct Shown {
    pub sequences: u32,
    pub messages: u32,
    /// Different addresses the messages were for.
    pub recipients: u32,
    /// Messages that really left.
    pub sent: u32,
    /// Messages that never left: drafts, approved and waiting, skipped or cancelled.
    pub never_sent: u32,
    /// Sequences an agent or a workflow wrote, not a person; their messages, and how many of those left.
    pub by_software: u32,
    pub by_software_messages: u32,
    pub by_software_sent: u32,
    /// When the first of them was written and the last one was sent or written.
    pub from: Option<i64>,
    pub to: Option<i64>,
}

pub fn shown(c: &Connection, ws: &str, about: &[About]) -> Result<Shown> {
    let seqs = found(c, ws, about)?;
    let mut out = Shown { sequences: seqs.len() as u32, ..Default::default() };
    let mut keys = BTreeSet::new();
    for s in &seqs {
        keys.insert(s.match_key.clone());
        let software = !(s.created_by == "owner" || s.created_by.starts_with("person"));
        if software {
            out.by_software += 1;
        }
        out.from = Some(out.from.map_or(s.created_at, |f| f.min(s.created_at)));
        out.to = Some(out.to.map_or(s.created_at, |t| t.max(s.created_at)));
        for st in store::steps(c, &s.id)? {
            out.messages += 1;
            out.by_software_messages += software as u32;
            if st.sent_at.is_some()
                || matches!(st.state, StepState::Sent | StepState::Bounced | StepState::Uncertain)
            {
                out.sent += 1;
                out.by_software_sent += software as u32;
            } else {
                out.never_sent += 1;
            }
            if let Some(at) = st.sent_at {
                out.to = Some(out.to.map_or(at, |t| t.max(at)));
            }
        }
    }
    out.recipients = keys.len() as u32;
    Ok(out)
}

fn plural(n: u32, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}
fn day(ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ms).map(|d| d.format("%-d %b %Y").to_string()).unwrap_or_default()
}

/// The question the owner reads before saying yes: what an agent or a workflow wrote first and by
/// itself, then what people wrote, to how many addresses, and from when to when.
pub fn question(s: &Shown, records: usize) -> (String, Vec<chausar_kernel::shown::Shown>) {
    let mut lines = vec![];
    if s.by_software > 0 {
        lines.push(chausar_kernel::shown::Shown::new(
            "Written by an agent or a workflow",
            format!(
                "{}, {}, {} of them sent",
                plural(s.by_software, "sequence", "sequences"),
                plural(s.by_software_messages, "message", "messages"),
                s.by_software_sent
            ),
        ));
    }
    let people = s.sequences - s.by_software;
    if people > 0 {
        lines.push(chausar_kernel::shown::Shown::new(
            "Written by people",
            format!(
                "{}, {}, {} of them sent",
                plural(people, "sequence", "sequences"),
                plural(s.messages - s.by_software_messages, "message", "messages"),
                s.sent - s.by_software_sent
            ),
        ));
    }
    lines.push(chausar_kernel::shown::Shown::new("To", plural(s.recipients, "address", "addresses")));
    if let (Some(a), Some(b)) = (s.from, s.to) {
        lines.push(chausar_kernel::shown::Shown::new("When", format!("{} to {}", day(a), day(b))));
    }
    let summary = format!(
        "Remove the names, addresses, texts and replies of {} in {} about {} from outreach: {} sent, {} never sent",
        plural(s.messages, "message", "messages"),
        plural(s.sequences, "sequence", "sequences"),
        plural(records as u32, "record", "records"),
        s.sent,
        s.never_sent
    );
    (summary, lines)
}

/// For `Op::shows_in`: the lines of `question` for the records an input names.
pub async fn shows(c: chausar_kernel::Ctx, v: serde_json::Value) -> Vec<chausar_kernel::shown::Shown> {
    let about: Vec<About> = serde_json::from_value(v["about"].clone()).unwrap_or_default();
    let records = about.iter().map(|a| a.id.as_str()).collect::<BTreeSet<_>>().len();
    match c.workspace() {
        Ok(ws) => c.read(|db| shown(db, ws, &about)).map(|s| question(&s, records).1).unwrap_or_default(),
        Err(_) => vec![],
    }
}

fn count(out: &mut Vec<Count>, kind: &str, n: usize) {
    if n > 0 {
        out.push(Count { kind: kind.into(), count: n as u32 });
    }
}
fn list<T: Serialize>(v: &[T]) -> Result<String> {
    Ok(serde_json::to_string(v)?)
}

pub fn erase(tx: &Tx, ws: &str, i: &ForgetAbout) -> Result<Erased> {
    if i.about.is_empty() {
        return Err(chausar_kernel::Error::invalid("Name the records to remove.")
            .recovery("Pass about: a list of {type, id}."));
    }
    let all = found(tx, ws, &i.about)?;
    let mut out = Erased {
        records: i.about.iter().map(|a| a.id.as_str()).collect::<BTreeSet<_>>().len() as u32,
        sequences: all.len() as u32,
        messages: 0,
        stopped: 0,
        cleared: 0,
        removed: vec![],
        kept: vec![],
        not_touched: vec![],
        threads: vec![],
        by_about: vec![],
    };
    // A message whose outcome is not known is left alone, whole, and named.
    let mut mine: Vec<Seq> = vec![];
    let mut kinds: std::collections::BTreeMap<String, (u32, u32)> = Default::default();
    for s in all {
        let steps = store::steps(tx, &s.id)?;
        out.messages += steps.len() as u32;
        let e = kinds.entry(s.about.as_ref().map(|a| a.kind.clone()).unwrap_or_default()).or_default();
        e.0 += 1;
        e.1 += steps.len() as u32;
        let open: Vec<_> = steps
            .iter()
            .filter(|st| matches!(st.state, StepState::Uncertain | StepState::Sending))
            .map(|st| NotTouched {
                sequence_id: s.id.clone(),
                step: st.n,
                why: if st.state == StepState::Uncertain { "uncertain" } else { "sending" }.into(),
            })
            .collect();
        if open.is_empty() {
            mine.push(s);
        } else {
            out.not_touched.extend(open);
        }
    }
    out.by_about = kinds
        .into_iter()
        .map(|(kind, (sequences, messages))| ByAbout { kind, sequences, messages })
        .collect();
    // Anything still waiting to leave is stopped first.
    for s in mine.iter().filter(|s| is_live(s.state)) {
        sequence::end(tx, &s.id, Ended::ByHand, "The records it was about were removed.")?;
        out.stopped += 1;
    }
    let todo: Vec<Seq> =
        mine.iter().filter(|s| !is_removed(s)).map(|s| store::get(tx, &s.id)).collect::<Result<_>>()?;
    out.cleared = todo.len() as u32;
    if todo.is_empty() {
        return Ok(out);
    }
    tx.execute_batch("PRAGMA secure_delete = ON;")?;
    let ids: Vec<String> = todo.iter().map(|s| s.id.clone()).collect();
    let mut steps = vec![];
    for s in &todo {
        steps.extend(store::steps(tx, &s.id)?);
    }
    let step_ids: Vec<String> = steps.iter().map(|s| s.id.clone()).collect();
    let (seq_json, step_json) = (list(&ids)?, list(&step_ids)?);

    // Receipts of these messages keep their bones: that something was sent, when, by which run,
    // through which account and channel, and how it ended. What it said and to whom goes.
    // Through the inbox's own list of what it sends, when it is there: a message settled as never
    // sent no longer names its inbox message.
    let outbox: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='inbox_outbox')",
        [],
        |r| r.get(0),
    )?;
    let by_outbox = if outbox {
        "OR EXISTS (SELECT 1 FROM inbox_outbox o, json_each(?2) s WHERE o.workspace_id=?1 AND o.key LIKE 'outreach:'||s.value||':%'
              AND (receipts.key='inbox:'||o.id OR receipts.key LIKE 'inbox:%:'||o.id OR json_extract(receipts.request,'$.key') LIKE 'inbox:%:'||o.id))"
    } else {
        ""
    };
    let receipts = tx.execute(
        &format!("UPDATE receipts SET summary=?3, request=json_object('forgotten',json('true'),'channel',json_extract(request,'$.channel'),'from',json_extract(request,'$.from'),'connection_id',json_extract(request,'$.connection_id')), response=CASE WHEN response IS NULL THEN NULL ELSE '{{\"forgotten\":true}}' END,
           error=CASE WHEN error IS NULL THEN NULL ELSE ?3 END
         WHERE workspace_id=?1 AND (id IN (SELECT receipt_id FROM outreach_steps WHERE id IN (SELECT value FROM json_each(?2)) AND receipt_id IS NOT NULL)
           OR key IN (SELECT 'inbox:'||message_id FROM outreach_steps WHERE id IN (SELECT value FROM json_each(?2)) AND message_id IS NOT NULL)
           -- Every attempt at one of these messages, also one that was settled as never sent.
           OR EXISTS (SELECT 1 FROM json_each(?2) s WHERE json_extract(request,'$.key') LIKE 'outreach:'||s.value||':%' OR json_extract(request,'$.for') LIKE 'outreach:'||s.value||':%')
           {by_outbox})"),
        params![ws, step_json, GONE],
    )?;
    // Requests for approval of outreach about these records or these sequences: by id, never by
    // what they say. Who asked, who answered and for what kind of thing stays; the words go.
    let about_ids = list(&i.about.iter().map(|a| a.id.clone()).collect::<Vec<_>>())?;
    let ours = "workspace_id=?1 AND tool LIKE 'outreach.%' AND tool<>'outreach.forget_about' AND (json_extract(input,'$.about.id') IN (SELECT value FROM json_each(?2))
           OR json_extract(input,'$.basis.id') IN (SELECT value FROM json_each(?2))
           OR json_extract(input,'$.id') IN (SELECT value FROM json_each(?3))
           OR json_extract(input,'$.sequence_id') IN (SELECT value FROM json_each(?3)))";
    // One still waiting is withdrawn, so nothing is left asking about what is gone.
    let pending: Vec<String> = {
        // Any request still waiting about these records, whatever it asks to do: found by the
        // record it names, never by its words.
        let mut q = tx.prepare(&format!(
            "SELECT id FROM approvals WHERE state='pending' AND (({ours}) OR (workspace_id=?1 AND tool<>'outreach.forget_about' AND json_extract(input,'$.about.id') IN (SELECT value FROM json_each(?2))))"
        ))?;
        q.query_map(params![ws, about_ids, seq_json], |r| r.get(0))?
            .collect::<chausar_kernel::rusqlite::Result<_>>()?
    };
    for id in &pending {
        tx.advance::<ApprovalMachine>(
            id,
            ApprovalEvent::Withdraw,
            Some("The records it was about were removed."),
        )?;
        tx.execute(
            "UPDATE approvals SET title=?2, summary=?2, input='{\"forgotten\":true}', facts='{\"forgotten\":true}', because=?2 WHERE id=?1",
            params![id, GONE],
        )?;
    }
    let approvals = tx.execute(
        &format!("UPDATE approvals SET title=?4, summary=?4, input='{{\"forgotten\":true}}', facts='{{\"forgotten\":true}}', because=?4,
           answer_note=CASE WHEN answer_note IS NULL THEN NULL ELSE ?4 END, result=CASE WHEN result IS NULL THEN NULL ELSE '{{\"forgotten\":true}}' END
         WHERE {ours}"),
        params![ws, about_ids, seq_json, GONE],
    )?;
    let waiting = pending.len();

    // Replies to these, and what was read from them. The row stays as a shell, so the same message is
    // never handled twice.
    let reply_ids: Vec<String> = {
        let mut q = tx.prepare("SELECT id FROM outreach_replies WHERE workspace_id=?1 AND sequence_id IN (SELECT value FROM json_each(?2))")?;
        q.query_map(params![ws, seq_json], |r| r.get(0))?.collect::<chausar_kernel::rusqlite::Result<_>>()?
    };
    // The threads they were in: what the inbox announced about them goes too, unless another
    // sequence of ours is in the same thread.
    let threads: Vec<String> = {
        let mut q = tx.prepare(
            "SELECT DISTINCT t FROM (SELECT thread_id t FROM outreach_sequences WHERE workspace_id=?1 AND id IN (SELECT value FROM json_each(?2))
               UNION SELECT thread_id FROM outreach_replies WHERE workspace_id=?1 AND sequence_id IN (SELECT value FROM json_each(?2)))
             WHERE t IS NOT NULL AND t NOT IN (SELECT thread_id FROM outreach_sequences WHERE workspace_id=?1 AND thread_id IS NOT NULL AND id NOT IN (SELECT value FROM json_each(?2)))",
        )?;
        q.query_map(params![ws, seq_json], |r| r.get(0))?.collect::<chausar_kernel::rusqlite::Result<_>>()?
    };
    out.threads = threads.clone();
    let replies = tx.execute(
        "UPDATE outreach_replies SET address=?3, match_key=NULL, subject=NULL, data='{}', why=?3, reading=NULL, thread_id=NULL, candidates='[]'
         WHERE workspace_id=?1 AND sequence_id IN (SELECT value FROM json_each(?2))",
        params![ws, seq_json, REMOVED],
    )?;
    // One that fitted several and was waiting for an answer: these are no longer among its choices.
    let waiting_replies: Vec<(String, String, String)> = {
        let mut q = tx.prepare(
            "SELECT id, candidates, address FROM outreach_replies WHERE workspace_id=?1 AND state='unclear'",
        )?;
        q.query_map([ws], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<chausar_kernel::rusqlite::Result<_>>()?
    };
    let mut dropped = 0;
    for (id, raw, address) in waiting_replies {
        let before: Vec<String> = serde_json::from_str(&raw)?;
        let left: Vec<&String> = before.iter().filter(|s| !ids.contains(s)).collect();
        if left.len() == before.len() {
            continue;
        }
        let theirs = todo.iter().any(|s| s.match_key == address || s.address == address);
        if left.is_empty() && theirs {
            tx.execute("DELETE FROM outreach_replies WHERE id=?", [&id])?;
            dropped += 1;
        } else {
            tx.execute(
                "UPDATE outreach_replies SET candidates=? WHERE id=?",
                params![serde_json::to_string(&left)?, id],
            )?;
        }
    }

    // The limits go by how many were sent and when; who they were for goes.
    let sends = tx.execute(
        "UPDATE outreach_sends SET key='forgotten:'||id, match_key='removed:'||id, domain=NULL, step_id=NULL WHERE workspace_id=?1 AND step_id IN (SELECT value FROM json_each(?2))",
        params![ws, step_json],
    )?;
    tx.execute(
        "UPDATE outreach_firsts SET first_key='removed:'||sequence_id, match_key='removed:'||sequence_id WHERE workspace_id=?1 AND sequence_id IN (SELECT value FROM json_each(?2))",
        params![ws, seq_json],
    )?;

    // The messages and the sequences themselves, in place.
    let named = todo.iter().filter(|s| s.name.is_some()).count();
    let subjects = steps.iter().filter(|s| s.subject.is_some()).count();
    tx.execute(
        "UPDATE outreach_steps SET subject=NULL, text=?3, problem=NULL, message_id=NULL, external_id=NULL, rfc_message_id=NULL,
           approved_fingerprint=NULL WHERE workspace_id=?1 AND id IN (SELECT value FROM json_each(?2))",
        params![ws, step_json, REMOVED],
    )?;
    for s in &todo {
        tx.execute(
            "UPDATE outreach_sequences SET name=NULL, address=?2, match_key=?3, domain=NULL, first_key=?3, thread_id=NULL, reason=NULL, evidence='[]' WHERE id=?1",
            params![s.id, REMOVED, key_of(&s.id)],
        )?;
    }
    // What the rest of Chausar was told about them.
    let past = list(&ids.iter().chain(&step_ids).chain(&reply_ids).collect::<Vec<_>>())?;
    let events = tx.execute(
        "UPDATE events SET data='{\"forgotten\":true}' WHERE workspace_id=?1 AND entity_id IN (SELECT value FROM json_each(?2)) AND data<>'{\"forgotten\":true}'",
        params![ws, past],
    )? + tx.execute(
        "UPDATE events SET data='{\"forgotten\":true}' WHERE workspace_id=?1 AND topic='inbox' AND entity_id IN (SELECT value FROM json_each(?2)) AND data<>'{\"forgotten\":true}'",
        params![ws, list(&threads)?],
    )?;
    tx.execute("UPDATE transitions SET reason=NULL WHERE reason IS NOT NULL AND entity_id IN (SELECT value FROM json_each(?))", [&past])?;
    // Nothing is looked for by value: an agent could write anybody's words into a sequence of
    // its own and so reach rows that are not about these records (safety review, finding 43).
    // Only rows tied by id to these sequences, their messages and replies are changed above.
    let elsewhere = 0;
    // Their copies among the records are taken down by the job that keeps them.
    for id in &ids {
        sequence::touch(tx, &store::get(tx, id)?)?;
    }
    tx.execute_batch("PRAGMA secure_delete = OFF;")?;

    let addresses = todo.iter().map(|s| s.match_key.clone()).collect::<BTreeSet<_>>().len();
    count(&mut out.removed, "addresses", addresses);
    count(&mut out.removed, "names", named);
    count(&mut out.removed, "subjects", subjects);
    count(&mut out.removed, "texts", steps.len());
    count(&mut out.removed, "replies", replies + dropped);
    count(&mut out.removed, "approval_requests", approvals);
    count(&mut out.removed, "receipt_details", receipts);
    count(&mut out.removed, "events", events);
    count(&mut out.removed, "other_mentions", elsewhere);
    count(&mut out.removed, "copies_among_records", todo.len());
    if !out.threads.is_empty() {
        out.kept.push(Kept {
            what: "The conversations themselves, in the inbox".into(),
            why: "The inbox keeps its own copy of every message, to and from them; this call does not remove it. The ids in threads say which conversations it is. The mailbox is the client's and is not reached.".into(),
        });
    }
    out.kept.push(Kept {
        what: "For each sequence: its purpose, dates, how many messages, and how it ended".into(),
        why: "Your figures and your sending limits go by these. Nothing in them says who the messages were for.".into(),
    });
    if sends > 0 {
        out.kept.push(Kept {
            what: "How many messages were sent, and when".into(),
            why: "Counted for your limits and your reports.".into(),
        });
    }
    out.kept.push(Kept {
        what: "Do-not-contact entries, and what people agreed or refused".into(),
        why: "Somebody who asked to stop stays stopped for every client, and the same person may owe another client too. This puts nobody on that list and takes nobody off it.".into(),
    });
    if waiting > 0 {
        out.kept.push(Kept {
            what: format!("{waiting} request{} for approval that waited about these messages", if waiting == 1 { "" } else { "s" }),
            why: "They were withdrawn, so nothing about these messages is asked or sent any more. That they were asked, and by whom, stays.".into(),
        });
    }
    Ok(out)
}
