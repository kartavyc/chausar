//! Taking one person out of connect: their conversations (messages, drafts, attachments on disk,
//! follow-ups and the timers behind them), who they are in the inbox, their place on calendar
//! entries, and the web addresses Chausar remembered because they wrote them. Words about them
//! in other people's messages and events are cleared with the kernel's matcher, never our own.
//!
//! A message waiting to go to someone else that spoke of them changes with that, so what was
//! agreed no longer matches (`inbox::outgoing`) and it does not go until it is agreed again.

use crate::inbox::outgoing::safe_name;
use chausar_kernel::forget::{Known, Read, Who, scrub_table_with};
use chausar_kernel::rusqlite::{Connection, params};
use chausar_kernel::{Forget, Kept, NewEvent, Result, Tx, address};
use serde_json::Value;
use std::collections::BTreeSet;
use std::path::Path;

/// A person, as the inbox knows them.
pub(crate) struct Ident {
    pub(crate) id: String,
    pub(crate) person_id: String,
    pub(crate) channel: String,
    pub(crate) address: String,
    pub(crate) name: Option<String>,
}

/// A calendar entry that names them: gone if it is theirs alone, otherwise only they leave it.
pub(crate) struct Entry {
    pub(crate) id: String,
    guests: Vec<String>,
    pub(crate) alone: bool,
    external: bool,
}

/// Everything connect knows as this person: what `forget` removes and `held` shows.
#[derive(Default)]
pub(crate) struct Them {
    pub(crate) people: Vec<String>,
    names: Vec<String>,
    /// Business records the inbox linked them to.
    objects: Vec<String>,
    pub(crate) identities: Vec<Ident>,
    pub(crate) threads: Vec<String>,
    /// Everything of theirs and everything said to them, by id.
    pub(crate) messages: Vec<String>,
    pub(crate) followups: Vec<String>,
    pub(crate) entries: Vec<Entry>,
}

pub(crate) fn list<T: AsRef<str>>(v: &[T]) -> Result<String> {
    Ok(serde_json::to_string(&v.iter().map(AsRef::as_ref).collect::<Vec<_>>())?)
}

/// How an address is written in an identity: a chat account is `channel:id`.
fn chat_form(channel: &str, address: &str) -> String {
    format!("{channel}:{}", address.trim())
}

pub(crate) fn find(c: &impl Read, f: &Forget) -> Result<Them> {
    let ws = f.workspace_id.as_str();
    let ids: BTreeSet<&str> = f.ids().into_iter().collect();
    let keys: BTreeSet<String> = f.keys().into_iter().collect();
    let raw: BTreeSet<String> = f.addresses.iter().map(|a| a.trim().to_lowercase()).collect();
    let theirs = |a: &str| {
        raw.contains(&a.trim().to_lowercase()) || address::key_in(a, None).is_ok_and(|k| keys.contains(&k))
    };
    let mut t = Them::default();
    let all: Vec<Ident> = {
        let mut q = c.prepare_read(
            "SELECT id, person_id, channel, address, name FROM inbox_identities WHERE workspace_id=?",
        )?;
        q.query_map([ws], |r| {
            Ok(Ident {
                id: r.get(0)?,
                person_id: r.get(1)?,
                channel: r.get(2)?,
                address: r.get(3)?,
                name: r.get(4)?,
            })
        })?
        .collect::<std::result::Result<_, _>>()?
    };
    let mut people: BTreeSet<String> = all
        .iter()
        .filter(|i| theirs(&i.address) || theirs(&chat_form(&i.channel, &i.address)))
        .map(|i| i.person_id.clone())
        .collect();
    let mut q = c.prepare_read("SELECT id, name, object_id FROM inbox_people WHERE workspace_id=?")?;
    let known = q.query_map([ws], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, Option<String>>(2)?))
    })?;
    let mut names = std::collections::BTreeMap::new();
    for p in known {
        let (id, name, object) = p?;
        if ids.contains(id.as_str()) || object.as_deref().is_some_and(|o| ids.contains(o)) {
            people.insert(id.clone());
        }
        names.insert(id, (name, object));
    }
    for p in &people {
        if let Some((name, object)) = names.get(p) {
            t.names.push(name.clone());
            t.objects.extend(object.clone());
        }
    }
    t.identities = all.into_iter().filter(|i| people.contains(&i.person_id)).collect();
    t.people = people.into_iter().collect();

    let mut q = c.prepare_read("SELECT id, person_id, group_chat FROM inbox_threads WHERE workspace_id=?")?;
    let rows = q.query_map([ws], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?, r.get::<_, i64>(2)? != 0))
    })?;
    for r in rows {
        let (id, person, group) = r?;
        if ids.contains(id.as_str()) || (!group && person.is_some_and(|p| t.people.contains(&p))) {
            t.threads.push(id);
        }
    }
    let identity_ids: Vec<&str> = t.identities.iter().map(|i| i.id.as_str()).collect();
    let mut q = c.prepare_read(
        "SELECT id FROM inbox_messages WHERE workspace_id=?1 AND (thread_id IN (SELECT value FROM json_each(?2))
           OR identity_id IN (SELECT value FROM json_each(?3)) OR id IN (SELECT value FROM json_each(?4)))",
    )?;
    t.messages = q
        .query_map(
            params![ws, list(&t.threads)?, list(&identity_ids)?, list(&ids.iter().collect::<Vec<_>>())?],
            |r| r.get(0),
        )?
        .collect::<std::result::Result<_, _>>()?;
    // A team answer in a group is about one customer. Follow its original
    // incoming message even if the draft itself contains no identifying words.
    // Corrections append /<revision> to the original team-help key.
    let mut drafts = c.prepare_read(
        "SELECT id FROM inbox_outbox WHERE workspace_id=?1 AND id GLOB 'msg_team_*'
         AND substr(key, 1, instr(key || '/', '/') - 1) IN (SELECT 'team-help:' || value FROM json_each(?2))",
    )?;
    let linked = drafts.query_map(params![ws, list(&t.messages)?], |r| r.get::<_, String>(0))?;
    t.messages.extend(linked.collect::<std::result::Result<Vec<_>, _>>()?);
    t.messages.sort_unstable();
    t.messages.dedup();
    let mut q =
        c.prepare_read("SELECT id FROM inbox_followups WHERE workspace_id=?1 AND thread_id IN (SELECT value FROM json_each(?2))")?;
    t.followups =
        q.query_map(params![ws, list(&t.threads)?], |r| r.get(0))?.collect::<std::result::Result<_, _>>()?;

    let mut q = c.prepare_read(
        "SELECT e.id, e.attendees, e.object_id, e.external_id IS NOT NULL FROM cal_events e WHERE e.workspace_id=?",
    )?;
    let rows = q.query_map([ws], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, Option<String>>(2)?,
            r.get::<_, bool>(3)?,
        ))
    })?;
    for r in rows {
        let (id, guests, object, external) = r?;
        let guests: Vec<String> = serde_json::from_str(&guests).unwrap_or_default();
        let them = guests.iter().filter(|g| theirs(g)).count();
        let own = object.as_deref().is_some_and(|o| ids.contains(o));
        if own || them > 0 {
            let alone = own || them == guests.len();
            let rest = guests.into_iter().filter(|g| !theirs(g)).collect();
            t.entries.push(Entry { id, guests: rest, alone, external });
        }
    }
    Ok(t)
}

pub fn also_known(c: &Connection, f: &Forget) -> Result<Known> {
    let t = find(c, f)?;
    let mut k = Known::default();
    k.record_ids.extend(
        t.people.iter().chain(&t.objects).chain(&t.threads).chain(&t.messages).chain(&t.followups).cloned(),
    );
    k.record_ids.extend(t.entries.iter().map(|e| e.id.clone()));
    for i in &t.identities {
        k.addresses.push(i.address.clone());
        if matches!(i.channel.as_str(), "telegram" | "whatsapp" | "slack" | "discord") {
            k.addresses.push(chat_form(&i.channel, &i.address));
        }
        k.names.extend(i.name.clone());
    }
    // A name that is only their address says nothing more.
    k.names.extend(t.names.iter().filter(|n| !n.contains('@')).cloned());
    Ok(k)
}

pub fn forget(tx: &Tx, f: &Forget, home: Option<&Path>) -> Result<Vec<Kept>> {
    let ws = f.workspace_id.as_str();
    let t = find(&**tx, f)?;
    let who = Who::new(f)?;
    crate::adapters::mail::filing::forget(tx, ws, &who)?;
    crate::inbox::business_notes::forget(tx, ws, &who)?;
    let mut kept = vec![];
    let messages = list(&t.messages)?;

    // The web addresses they wrote stop counting as seen.
    {
        let mut q = tx.prepare(
            "SELECT text, coalesce(subject,'') FROM inbox_messages WHERE id IN (SELECT value FROM json_each(?))",
        )?;
        let texts: Vec<(String, String)> = q
            .query_map([&messages], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<std::result::Result<_, _>>()?;
        for (text, subject) in texts {
            chausar_net::seen::forget_text(tx, ws, &text)?;
            chausar_net::seen::forget_text(tx, ws, &subject)?;
        }
    }
    // Entries: their guests' address leaves, entries that were theirs alone go.
    for e in &t.entries {
        let (d, l): (Option<String>, Option<String>) =
            tx.query_row("SELECT description, location FROM cal_events WHERE id=?", [&e.id], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })?;
        for text in [d, l].into_iter().flatten() {
            chausar_net::seen::forget_text(tx, ws, &text)?;
        }
        if e.alone {
            tx.execute("DELETE FROM cal_events WHERE id=?", [&e.id])?;
        } else {
            tx.execute(
                "UPDATE cal_events SET attendees=? WHERE id=?",
                params![serde_json::to_string(&e.guests)?, e.id],
            )?;
        }
    }
    if t.entries.iter().any(|e| e.external) {
        kept.push(Kept {
            what: "Their entries in your online calendar".into(),
            why: "Chausar can only forget its own copy. Delete them in the calendar service too, or they come back the next time it is read.".into(),
        });
    }

    // Attachments on disk: of their messages, and any in another draft that carries their name.
    if let Some(root) = home {
        let mut q = tx.prepare(
            "SELECT id, meta FROM inbox_messages WHERE workspace_id=? AND direction='out' AND meta LIKE '%\"attachments\":[{%'",
        )?;
        let drafts: Vec<(String, String)> =
            q.query_map([ws], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<std::result::Result<_, _>>()?;
        for (id, meta) in drafts.into_iter().filter(|(id, _)| !t.messages.contains(id)) {
            let meta: Value = serde_json::from_str(&meta).unwrap_or_default();
            for a in meta["attachments"].as_array().into_iter().flatten() {
                let name = a["name"].as_str().unwrap_or_default();
                if who.is_in(name) {
                    let _ = std::fs::remove_file(root.join(format!("inbox/{id}/{}", safe_name(name))));
                }
            }
        }
        for id in &t.messages {
            let _ = std::fs::remove_dir_all(root.join(format!("inbox/{id}")));
        }
        // Someone else's voice note that speaks of them: the words are cleared below, and the
        // recording cannot be, so it goes.
        let mut q = tx.prepare(
            "SELECT id, text FROM inbox_messages WHERE workspace_id=? AND direction='in' AND json_type(meta,'$.voice_note.sha256') IS NOT NULL",
        )?;
        let spoken: Vec<(String, String)> =
            q.query_map([ws], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<std::result::Result<_, _>>()?;
        for (id, _) in spoken.into_iter().filter(|(_, words)| who.is_in(words)) {
            let _ = std::fs::remove_dir_all(root.join(format!("inbox/{id}")));
        }
    }

    // Timers first: what was waiting to go to them must not wake up to a conversation that is gone.
    tx.execute(
        "DELETE FROM jobs WHERE workspace_id=?1 AND state IN ('queued','waiting') AND (
           (kind='inbox.follow_up' AND json_extract(payload,'$.id') IN (SELECT value FROM json_each(?2)))
        OR (kind='inbox.dispatch' AND json_extract(payload,'$.message_id') IN (SELECT value FROM json_each(?3)))
        OR (kind='inbox.voice_note' AND json_extract(payload,'$.message_id') IN (SELECT value FROM json_each(?3)))
        OR (kind='inbox.resolve' AND json_extract(payload,'$.person_id') IN (SELECT value FROM json_each(?4)))
        OR (kind='inbox.reply_deadline' AND json_extract(payload,'$.thread_id') IN (SELECT value FROM json_each(?5))))",
        params![ws, list(&t.followups)?, messages, list(&t.people)?, list(&t.threads)?],
    )?;
    let sent: i64 = tx.query_row(
        "SELECT count(*) FROM inbox_messages WHERE direction='out' AND id IN (SELECT value FROM json_each(?))",
        [&messages],
        |r| r.get(0),
    )?;
    tx.execute("DELETE FROM inbox_outbox WHERE id IN (SELECT value FROM json_each(?))", [&messages])?;
    // A delivery that arrives again must not bring the message back by its own id, so the replay
    // memory stays; only what names them in it, and the link to the message, goes.
    tx.execute(
        "UPDATE inbox_seen SET message_id=NULL WHERE workspace_id=? AND message_id IN (SELECT value FROM json_each(?))",
        params![ws, messages],
    )?;
    let mut q = tx.prepare("SELECT source, external_id FROM inbox_seen WHERE workspace_id=?")?;
    let seen: Vec<(String, String)> =
        q.query_map([ws], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<std::result::Result<_, _>>()?;
    for (source, external) in seen.into_iter().filter(|(s, e)| who.is_in(s) || who.is_in(e)) {
        tx.execute(
            "DELETE FROM inbox_seen WHERE workspace_id=? AND source=? AND external_id=?",
            params![ws, source, external],
        )?;
    }
    tx.execute("DELETE FROM inbox_messages WHERE id IN (SELECT value FROM json_each(?))", [&messages])?;
    tx.execute(
        "DELETE FROM inbox_followups WHERE id IN (SELECT value FROM json_each(?))",
        [list(&t.followups)?],
    )?;
    tx.execute(
        "DELETE FROM inbox_threads WHERE id IN (SELECT value FROM json_each(?))",
        [list(&t.threads)?],
    )?;
    // A group chat they spoke in stays, without them in it.
    tx.execute(
        "UPDATE inbox_threads SET person_id=NULL WHERE person_id IN (SELECT value FROM json_each(?))",
        [list(&t.people)?],
    )?;
    tx.execute(
        "DELETE FROM inbox_identities WHERE person_id IN (SELECT value FROM json_each(?))",
        [list(&t.people)?],
    )?;
    tx.execute("DELETE FROM inbox_people WHERE id IN (SELECT value FROM json_each(?))", [list(&t.people)?])?;
    if sent > 0 {
        kept.push(Kept {
            what: "Copies of what you sent them, in your mail account or chat service".into(),
            why: "Chausar cannot reach into another service. Delete them there if they matter.".into(),
        });
    }

    // What others' messages, events and records say about them.
    let w = Some(ws);
    scrub_table_with(
        tx,
        "inbox_messages",
        "id",
        &["text", "subject", "attachments", "meta", "author"],
        w,
        &who,
    )?;
    scrub_table_with(tx, "inbox_reply_facts", "id", &["facts"], w, &who)?;
    scrub_table_with(tx, "inbox_reply_library", "id", &["replies", "signature"], w, &who)?;
    scrub_table_with(tx, "inbox_threads", "id", &["subject"], w, &who)?;
    scrub_table_with(tx, "inbox_followups", "id", &["text", "note"], w, &who)?;
    scrub_table_with(tx, "inbox_outbox", "id", &["error"], w, &who)?;
    scrub_table_with(tx, "inbox_people", "id", &["name", "opt_out_note", "lift_reason"], w, &who)?;
    scrub_table_with(tx, "inbox_identities", "id", &["name"], w, &who)?;
    scrub_table_with(tx, "cal_events", "id", &["title", "description", "location", "attendees"], w, &who)?;
    scrub_table_with(tx, "cal_calendars", "id", &["name"], w, &who)?;
    scrub_table_with(tx, "cal_reminders", "id", &["title"], w, &who)?;
    // An account that was theirs sends nothing until a person says whose it is.
    crate::belongs::orphan(tx, ws, &f.ids())?;
    tx.emit(NewEvent::new(ws, "inbox", "cleared", ws, serde_json::json!({})))?;
    Ok(kept)
}
