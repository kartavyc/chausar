//! What connect holds about a person, for the file they may ask for. It finds them exactly as
//! `forget` does (`forget::find`), and reads only. The words left out are written for the person
//! who reads the file: the customer.

use crate::forget::{Them, find, list};
use chausar_kernel::forget::{Held, Item, ReadOnly, Who, mentioned};
use chausar_kernel::{Forget, Result};
use serde_json::{Value, json};
use std::collections::BTreeSet;

/// Messages the business sent and the service took: these reached them.
const SENT: &[&str] = &["sent", "delivered", "read", "uncertain"];

pub fn held(c: &ReadOnly<'_>, f: &Forget) -> Result<Held> {
    let ws = f.workspace_id.as_str();
    let t: Them = find(c, f)?;
    let who = Who::new(f)?;
    let mut h = Held::default();

    // Who they are to the inbox.
    let mut notes = vec![];
    for p in &t.people {
        let (name, opted_out, note, lift): (String, Option<i64>, Option<String>, Option<String>) = c
            .query_row(
                "SELECT name, opted_out_at, opt_out_note, lift_reason FROM inbox_people WHERE id=?",
                [p],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )?;
        let addresses: Vec<Value> = t
            .identities
            .iter()
            .filter(|i| &i.person_id == p)
            .map(|i| json!({"channel": i.channel, "address": i.address, "name": i.name}))
            .collect();
        h.items.push(Item {
            kind: "contact".into(),
            id: p.clone(),
            at: None,
            content: json!({"name": name, "addresses": addresses, "stopped_messages_at": opted_out}),
            table: "inbox_people".into(),
            covers: vec![],
        });
        for i in t.identities.iter().filter(|i| &i.person_id == p) {
            h.items.push(Item {
                kind: "address".into(),
                id: i.id.clone(),
                at: None,
                content: json!({"channel": i.channel, "address": i.address}),
                table: "inbox_identities".into(),
                covers: vec![],
            });
        }
        if note.is_some() || lift.is_some() {
            notes.push(p.clone());
        }
    }
    h.leave_out(
        "inbox_people",
        "Notes the business wrote for itself about why messages to you stopped or started again",
        "They are the business's own notes. What they changed is in the file: when messages to you stopped.",
        notes,
    );

    // Conversations with them alone.
    for th in &t.threads {
        let (channel, subject, started): (String, Option<String>, i64) =
            c.query_row("SELECT channel, subject, created_at FROM inbox_threads WHERE id=?", [th], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })?;
        h.items.push(Item {
            kind: "conversation".into(),
            id: th.clone(),
            at: Some(started),
            content: json!({"channel": channel, "subject": subject}),
            table: "inbox_threads".into(),
            covers: vec![],
        });
    }

    // Messages: theirs and those sent to them go in; others' words and unsent drafts do not.
    let mine: BTreeSet<&str> = t.identities.iter().map(|i| i.id.as_str()).collect();
    let threads: BTreeSet<&str> = t.threads.iter().map(String::as_str).collect();
    let mut q = c.prepare(
        "SELECT m.id, m.thread_id, m.direction, m.identity_id, m.text, m.subject, m.attachments, m.sent_at,
                th.channel, th.subject, o.state
         FROM inbox_messages m JOIN inbox_threads th ON th.id = m.thread_id
         LEFT JOIN inbox_outbox o ON o.id = m.id
         WHERE m.workspace_id = ?1 AND m.id IN (SELECT value FROM json_each(?2)) ORDER BY m.sent_at",
    )?;
    let rows = q.query_map([ws, &list(&t.messages)?], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, Option<String>>(3)?,
            r.get::<_, String>(4)?,
            r.get::<_, Option<String>>(5)?,
            r.get::<_, String>(6)?,
            r.get::<_, i64>(7)?,
            r.get::<_, String>(8)?,
            r.get::<_, Option<String>>(9)?,
            r.get::<_, Option<String>>(10)?,
        ))
    })?;
    let (mut others, mut drafts) = (vec![], vec![]);
    for row in rows {
        let (id, thread, direction, identity, text, subject, files, at, channel, topic, state) = row?;
        let in_theirs = threads.contains(thread.as_str());
        let from_them = identity.as_deref().is_some_and(|i| mine.contains(i))
            || (direction == "in" && identity.is_none() && in_theirs);
        let to_them = direction == "out" && in_theirs && state.as_deref().is_none_or(|s| SENT.contains(&s));
        if from_them || to_them {
            let files: Value = serde_json::from_str(&files).unwrap_or(Value::Null);
            let files: Vec<Value> = files
                .as_array()
                .into_iter()
                .flatten()
                .map(|a| json!({"name": a["name"], "type": a["mime"], "size": a["size"]}))
                .collect();
            h.items.push(Item {
                kind: "message".into(),
                id: id.clone(),
                at: Some(at),
                content: json!({
                    "from": if from_them { "you" } else { "the business" },
                    "channel": channel,
                    "conversation": topic,
                    "subject": subject,
                    "text": text,
                    "files": files,
                }),
                table: "inbox_messages".into(),
                covers: vec![("inbox_outbox".into(), id)],
            });
        } else if direction == "out" && in_theirs {
            drafts.push(id);
        } else {
            others.push(id);
        }
    }
    h.leave_out(
        "inbox_messages",
        "Messages other people wrote in the same conversations",
        "They are those people's words. Ask them, or ask the business to show you what concerns you.",
        others,
    );
    h.leave_out(
        "inbox_messages",
        "Messages the business wrote to you but never sent",
        "They never reached you, and are the business's own drafts.",
        drafts,
    );
    h.leave_out(
        "inbox_followups",
        "Reminders the business set itself to write to you again",
        "They are the business's own plans. Anything it did send is under messages.",
        t.followups.clone(),
    );

    let watched = list(&t.threads)?;
    let ids = |sql: &str| -> Result<Vec<String>> {
        Ok(c.prepare(sql)?
            .query_map([ws, &watched], |r| r.get(0))?
            .collect::<chausar_kernel::rusqlite::Result<_>>()?)
    };
    h.leave_out(
        "inbox_reply_watches jobs",
        "Private reminders to check for your reply",
        "These are the business’s own plans. The messages themselves are in the file.",
        ids("SELECT id FROM inbox_reply_watches WHERE workspace_id=?1 AND thread_id IN (SELECT value FROM json_each(?2))
             UNION ALL SELECT id FROM jobs WHERE workspace_id=?1 AND kind='inbox.reply_deadline'
             AND json_extract(payload,'$.thread_id') IN (SELECT value FROM json_each(?2))")?,
    );

    // Calendar entries they are on: when and what, not the business's own description.
    let mut described = vec![];
    for e in &t.entries {
        let (title, start, end, location, description): (String, i64, i64, Option<String>, Option<String>) =
            c.query_row(
                "SELECT title, start_at, end_at, location, description FROM cal_events WHERE id=?",
                [&e.id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )?;
        h.items.push(Item {
            kind: "calendar entry".into(),
            id: e.id.clone(),
            at: Some(start),
            content: json!({"title": title, "starts": start, "ends": end, "place": location, "only_you": e.alone}),
            table: "cal_events".into(),
            covers: vec![],
        });
        if description.is_some_and(|d| !d.trim().is_empty()) {
            described.push(e.id.clone());
        }
    }
    h.leave_out(
        "cal_events",
        "What the business wrote in the description of calendar entries you are on",
        "They are the business's own notes. When and where is in the file.",
        described,
    );

    // Bookkeeping: what arrived, so it is not filed twice, and timers for what was planned.
    let messages = list(&t.messages)?;
    let mut seen: Vec<String> = {
        let mut q = c.prepare(
            "SELECT CAST(rowid AS TEXT), source, external_id, message_id IN (SELECT value FROM json_each(?2))
             FROM inbox_seen WHERE workspace_id = ?1",
        )?;
        q.query_map([ws, &messages], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, Option<bool>>(3)?,
            ))
        })?
        .collect::<chausar_kernel::rusqlite::Result<Vec<_>>>()?
        .into_iter()
        .filter(|(_, source, external, linked)| {
            linked.unwrap_or(false) || who.is_in(source) || who.is_in(external)
        })
        .map(|(row, ..)| row)
        .collect()
    };
    seen.sort();
    h.leave_out(
        "inbox_seen",
        "Records that a message arrived, kept so it is not filed twice",
        "They hold only the service's number for the message. The messages themselves are in the file.",
        seen,
    );
    let timers: Vec<String> = c
        .prepare(
            "SELECT id FROM jobs WHERE workspace_id=?1 AND state IN ('queued','waiting') AND (
               (kind='inbox.follow_up' AND json_extract(payload,'$.id') IN (SELECT value FROM json_each(?2)))
            OR (kind='inbox.dispatch' AND json_extract(payload,'$.message_id') IN (SELECT value FROM json_each(?3)))
            OR (kind='inbox.resolve' AND json_extract(payload,'$.person_id') IN (SELECT value FROM json_each(?4))))",
        )?
        .query_map([ws, &list(&t.followups)?, &messages, &list(&t.people)?], |r| r.get(0))?
        .collect::<chausar_kernel::rusqlite::Result<_>>()?;
    h.leave_out(
        "jobs",
        "Timers to send messages to you later",
        "They only say when; what they would send is in the file, or among the reminders above.",
        timers,
    );

    // Other people's messages and entries that mention them: forgetting clears the mention only.
    let theirs: BTreeSet<&str> = t
        .messages
        .iter()
        .chain(&t.threads)
        .chain(&t.followups)
        .chain(&t.people)
        .map(String::as_str)
        .chain(t.entries.iter().map(|e| e.id.as_str()))
        .chain(t.identities.iter().map(|i| i.id.as_str()))
        .collect();
    let w = Some(ws);
    let m = |table: &str, cols: &[&str]| -> Result<Vec<String>> {
        Ok(mentioned(c, table, "id", cols, w, &who)?
            .into_iter()
            .filter(|id| !theirs.contains(id.as_str()))
            .collect())
    };
    let mut msgs = m("inbox_messages", &["text", "subject", "attachments", "meta", "author"])?;
    msgs.extend(m("inbox_outbox", &["error"])?);
    h.leave_out(
        "inbox_messages inbox_outbox",
        "Messages between the business and other people that mention you",
        "They belong to other people. If you are forgotten, your name and addresses are taken out of them.",
        msgs,
    );
    h.leave_out(
        "inbox_threads",
        "Other conversations whose subject mentions you",
        "They belong to other people. If you are forgotten, your name and addresses are taken out of them.",
        m("inbox_threads", &["subject"])?,
    );
    h.leave_out(
        "inbox_followups",
        "Reminders about other people that mention you",
        "They are the business's own plans. If you are forgotten, your name and addresses are taken out of them.",
        m("inbox_followups", &["text", "note"])?,
    );
    h.leave_out(
        "inbox_business_notes",
        "Business notes and suggestions that mention you",
        "These are internal business notes. If you are forgotten, matching notes are deleted.",
        m("inbox_business_notes", &["text"])?,
    );
    h.leave_out(
        "inbox_reply_facts",
        "Business facts for replies that mention you",
        "These are business notes. If you are forgotten, your name and addresses are taken out of them.",
        m("inbox_reply_facts", &["facts"])?,
    );
    h.leave_out(
        "inbox_reply_library",
        "Saved replies or business signatures that mention you",
        "These are shared business messages. If you are forgotten, your name and addresses are taken out of them.",
        m("inbox_reply_library", &["replies", "signature"])?,
    );
    let mut people = m("inbox_people", &["name", "opt_out_note", "lift_reason"])?;
    people.extend(m("inbox_identities", &["name"])?);
    h.leave_out(
        "inbox_people inbox_identities",
        "Other contacts whose name or notes mention you",
        "They are other people. If you are forgotten, your name and addresses are taken out of them.",
        people,
    );
    let mut cal = m("cal_events", &["title", "description", "location", "attendees"])?;
    cal.extend(m("cal_calendars", &["name"])?);
    h.leave_out(
        "cal_events cal_calendars",
        "Calendar entries without you that mention you",
        "They belong to the business and other people. If you are forgotten, your name and addresses are taken out of them.",
        cal,
    );
    Ok(h)
}
