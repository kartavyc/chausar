//! Everything about one person: export it, or forget it. Issued invoices, credit notes, payments
//! and refunds are kept, as the law requires; the person's record behind them is reduced to the
//! name and tax registration those documents need. Everything else about them is deleted,
//! including its change history and search entries.

mod forget;
pub mod retention;
mod wipe;

pub use forget::{also_known, erase, forget, stays};
pub(crate) use forget::{copy_id, drafts};
pub use wipe::{Erase, Erased, erase_facts, erase_fields};

use crate::objects::{self, Object};
use chausar_kernel::forget::{Held, Item, Read, ReadOnly, Who, mentioned};
use chausar_kernel::{Error, Forget, Kept, Result};
use rusqlite::{Connection, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Subject {
    /// An email address, a phone number, or the id of their person, customer or lead record.
    pub subject: String,
}

/// The person's own records.
pub fn find(c: &Connection, ws: &str, subject: &str) -> Result<Vec<Object>> {
    let s = subject.trim();
    if s.is_empty() {
        return Err(Error::invalid("Say whose data: an email, a phone number or a record id."));
    }
    let email = s.to_lowercase();
    let phone = objects::normal_phone(s).unwrap_or_default();
    let mut q = c.prepare(&format!(
        "SELECT {} FROM objects o WHERE workspace_id=?1 AND type IN ('person','customer','lead')
         AND (id=?2 OR json_extract(fields,'$.email')=?3 OR (?4<>'' AND json_extract(fields,'$.phone')=?4))
         AND {}",
        objects::COLS,
        objects::visible_sql("o")
    ))?;
    let found: Vec<Object> =
        q.query_map(params![ws, s, email, phone], objects::row)?.collect::<rusqlite::Result<_>>()?;
    if found.is_empty() {
        return Err(Error::not_found("person", s));
    }
    Ok(found)
}

/// Records that point at any of `ids`, through a field or a link.
fn about(c: &impl Read, ws: &str, ids: &[String]) -> Result<Vec<Object>> {
    let list = serde_json::to_string(ids)?;
    let mut q = c.prepare_read(&format!(
        "SELECT {} FROM objects o WHERE workspace_id=?1 AND id NOT IN (SELECT value FROM json_each(?2)) AND (
           id IN (SELECT from_id FROM object_links WHERE to_id IN (SELECT value FROM json_each(?2)))
           OR id IN (SELECT to_id FROM object_links WHERE from_id IN (SELECT value FROM json_each(?2)) AND rel NOT IN ('organisation'))
         ) AND {}",
        objects::COLS,
        objects::visible_sql("o")
    ))?;
    Ok(q.query_map(params![ws, list], objects::row)?.collect::<rusqlite::Result<_>>()?)
}

/// A record's history, with the keys of its rows.
fn history(c: &impl Read, id: &str) -> Result<Vec<(String, Value)>> {
    let mut q = c.prepare_read(
        "SELECT version, kind, changes, source, actor, at, CAST(id AS TEXT) FROM object_changes WHERE object_id=? ORDER BY id",
    )?;
    let rows = q.query_map([id], |r| {
        Ok((r.get::<_, String>(6)?, json!({"version": r.get::<_, i64>(0)?, "kind": r.get::<_, String>(1)?, "changes": serde_json::from_str::<Value>(&r.get::<_, String>(2)?).unwrap_or(Value::Null),
            "source": r.get::<_, Option<String>>(3)?, "actor": r.get::<_, String>(4)?, "at": r.get::<_, i64>(5)?})))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// A record as it goes into the file: the record, and every change made to it.
fn record_item(c: &impl Read, o: &Object, kind: &str) -> Result<Item> {
    let h = history(c, &o.id)?;
    let mut covers: Vec<(String, String)> =
        h.iter().map(|(k, _)| ("object_changes".to_string(), k.clone())).collect();
    let links: Vec<String> = c
        .prepare_read("SELECT CAST(rowid AS TEXT) FROM object_links WHERE from_id=?1 OR to_id=?1")?
        .query_map([&o.id], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    covers.extend(links.into_iter().map(|k| ("object_links".to_string(), k)));
    Ok(Item {
        kind: kind.into(),
        id: o.id.clone(),
        at: Some(o.updated_at),
        content: json!({"record": o, "history": h.into_iter().map(|(_, v)| v).collect::<Vec<_>>()}),
        table: "objects".into(),
        covers,
    })
}

/// What the business module holds about the person `f`, found as `forget` finds it: their own
/// records and copies published about them, records linked to them, each with its history. Other
/// records that only mention them, and what the business's software noticed, are counted.
pub fn held(c: &ReadOnly<'_>, f: &Forget) -> Result<Held> {
    let ws = f.workspace_id.as_str();
    let ids: Vec<String> = f.ids().into_iter().map(str::to_string).collect();
    let mut own_ids = ids.clone();
    for copy in &f.copies {
        own_ids.extend(copy_id(c, ws, &copy.type_, &copy.key)?);
    }
    let own = c
        .prepare(&format!(
            "SELECT {} FROM objects o WHERE workspace_id=?1 AND id IN (SELECT value FROM json_each(?2)) AND {} ORDER BY created_at",
            objects::COLS,
            objects::visible_sql("o")
        ))?
        .query_map(params![ws, serde_json::to_string(&own_ids)?], objects::row)?
        .collect::<rusqlite::Result<Vec<Object>>>()?;
    // Their own records first, as recognised; then copies published about them.
    let mut own = own;
    own.sort_by_key(|o| own_ids.iter().position(|i| *i == o.id));
    let related = about(c, ws, &ids)?;
    let mut h = Held::default();
    for o in &own {
        h.items.push(record_item(c, o, "record")?);
    }
    for o in &related {
        h.items.push(record_item(c, o, "linked record")?);
    }
    // Words about them elsewhere, matched as forgetting matches them (without their record ids).
    let no_ids = Forget { record_id: String::new(), other_ids: vec![], copies: vec![], ..f.clone() };
    let who = Who::new(&no_ids)?;
    let w = Some(ws);
    let shown: std::collections::BTreeSet<String> =
        own.iter().chain(&related).map(|o| o.id.clone()).collect();
    let others: Vec<String> = mentioned(c, "objects", "id", &["title", "fields", "lineage"], w, &who)?
        .into_iter()
        .filter(|id| !shown.contains(id))
        .collect();
    h.leave_out("objects", "Other records of the business that mention you", "They are the business's other records. If you are forgotten, your name and addresses are taken out of them.", others);
    let shown_changes: std::collections::BTreeSet<String> =
        h.items.iter().flat_map(|i| i.covers.iter().map(|(_, k)| k.clone())).collect();
    let changes: Vec<String> = mentioned(c, "object_changes", "id", &["changes", "source"], w, &who)?
        .into_iter()
        .filter(|k| !shown_changes.contains(k))
        .collect();
    h.leave_out("object_changes", "Earlier versions of other records that mention you", "They are the business's other records. If you are forgotten, your name and addresses are taken out of them.", changes);

    let list = serde_json::to_string(&ids)?;
    let mut insights: Vec<String> = c
        .prepare(
            "SELECT id FROM insights WHERE workspace_id=?1 AND EXISTS (SELECT 1 FROM json_each(evidence) e WHERE e.value IN (SELECT value FROM json_each(?2)))",
        )?
        .query_map(params![ws, list], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    insights.extend(mentioned(
        c,
        "insights",
        "id",
        &["title", "body", "evidence", "suggestion", "reasoning", "result"],
        w,
        &who,
    )?);
    insights.sort();
    insights.dedup();
    h.leave_out("insights", "What the business's software noticed about you", "It is the business's own reading of its work. If you are forgotten, it is deleted or what it says about you is cleared.", insights);
    let mut threads: Vec<String> = c
        .prepare("SELECT thread_id FROM insight_threads WHERE workspace_id=? AND about IN (SELECT value FROM json_each(?))")?
        .query_map(params![ws, list], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    threads.extend(mentioned(c, "insight_threads", "thread_id", &["title"], w, &who)?);
    threads.sort();
    threads.dedup();
    h.leave_out("insight_threads", "The owner's conversations with the software about you", "It is the business's own reading of its work. If you are forgotten, it is deleted or what it says about you is cleared.", threads);
    let mut daily = mentioned(c, "briefing_notes", "rowid", &["summary"], w, &who)?;
    daily.extend(mentioned(c, "briefing_sends", "id", &["summary"], w, &who)?);
    h.leave_out("briefing_notes briefing_sends", "The owner's daily summaries that mention you", "It is the business's own reading of its work. If you are forgotten, it is deleted or what it says about you is cleared.", daily);
    h.leave_out(
        "watches",
        "Things the owner asked the software to keep an eye on that mention you",
        "It is the business's own reading of its work. If you are forgotten, it is deleted or what it says about you is cleared.",
        mentioned(c, "watches", "id", &["subject", "query", "last_text", "last_note"], w, &who)?,
    );
    h.leave_out(
        "bank_lines",
        "Lines of the business's bank statements that mention you",
        "They are the business's own accounts. If you are forgotten, your name and addresses are taken out of them.",
        mentioned(c, "bank_lines", "id", &["description", "reference"], w, &who)?,
    );
    Ok(h)
}

/// What can be about a customer in each part of Chausar, decided once. A part with a `held` hook
/// is looked at whatever this says; the rest are named in the file as not looked at yet, in the
/// customer's words, or hold nothing about customers and are not named.
pub enum Looked {
    /// Has a `held` hook (the kernel's own logs are "kernel").
    Hook,
    Nothing,
    NotYet(&'static str),
}
pub const PARTS: &[(&str, Looked)] = &[
    ("server", Looked::Nothing),
    (
        "providers",
        Looked::NotYet("Copies the AI services the business uses keep of its conversations about you"),
    ),
    ("agents", Looked::NotYet("What the business's AI assistants noted, did and planned about you")),
    ("business", Looked::Hook),
    ("billing", Looked::Hook),
    ("dashboards", Looked::NotYet("The business's dashboards and their comments that mention you")),
    ("connect", Looked::Hook),
    ("files", Looked::NotYet("The business's own documents that mention you")),
    ("browser", Looked::NotYet("Web pages and notes from the business's browsing that mention you")),
    ("computer", Looked::NotYet("Records of work done on the business's computer that mention you")),
    ("content", Looked::NotYet("Designs, videos and writing of the business that mention you")),
    ("voice", Looked::NotYet("Voice notes the business kept that mention you")),
    ("sites", Looked::NotYet("Enquiries you sent through the business's website")),
    (
        "outreach",
        Looked::NotYet(
            "Messages the business planned or sent to you in campaigns, and whether you agreed to them",
        ),
    ),
    ("social", Looked::NotYet("Your comments and messages on the business's social pages")),
    ("careers", Looked::NotYet("Job applications and what came of them")),
    ("workflows", Looked::NotYet("Automated work the business ran about you")),
    ("plans", Looked::Nothing),
    ("market", Looked::Nothing),
    ("restores", Looked::Nothing),
    ("kernel", Looked::Hook),
];

/// The file: everything every part holds about the person `f`, what is left out and why, and the
/// parts not looked at yet.
pub fn file(subject: &str, made_at: i64, held: Vec<(&'static str, Option<Held>)>) -> Value {
    let (mut records, mut related, mut items, mut left_out, mut not_looked_at) =
        (vec![], vec![], vec![], vec![], vec![]);
    for (part, h) in held {
        match h {
            Some(h) => {
                for i in h.items {
                    match (part, i.kind.as_str()) {
                        ("business", "record") => records.push(i.content),
                        ("business", "linked record") => related.push(i.content),
                        _ => items.push(json!({"kind": i.kind, "at": i.at, "content": i.content})),
                    }
                }
                left_out.extend(
                    h.left_out.into_iter().map(|l| json!({"what": l.what, "count": l.count, "why": l.why})),
                );
            }
            None => match PARTS.iter().find(|(p, _)| *p == part).map(|(_, l)| l) {
                Some(Looked::Nothing) => {}
                Some(Looked::Hook) | None => not_looked_at.push(json!({"part": part, "what": part})),
                Some(Looked::NotYet(what)) => not_looked_at.push(json!({"part": part, "what": what})),
            },
        }
    }
    json!({
        "subject": subject,
        "made_at": made_at,
        "records": records,
        "related": related,
        "items": items,
        "left_out": left_out,
        "not_looked_at": not_looked_at,
        "not_in_this_file": [
            "What the business keeps in its other workspaces.",
            "Backups made before today, until they are deleted.",
        ],
        "note": "Everything Chausar holds in this workspace about you: your records with every change made to them, records linked to you, messages with you, and what is left out on purpose and why.",
    })
}

/// Who to forget, as a starting point: their own records here, or just the address given.
/// `Kernel::recognise` then asks every module what else belongs to the same person.
pub fn who(c: &Connection, ws: &str, subject: &str) -> Result<Forget> {
    let own = match find(c, ws, subject) {
        Ok(o) => o,
        Err(e)
            if e.code == chausar_kernel::Code::NotFound && chausar_kernel::address::key(subject).is_ok() =>
        {
            vec![]
        }
        Err(e) => return Err(e),
    };
    let mut addresses = Vec::new();
    if chausar_kernel::address::key(subject).is_ok() {
        addresses.push(subject.trim().to_string());
    }
    Ok(Forget {
        workspace_id: ws.into(),
        record_id: own.first().map(|o| o.id.clone()).unwrap_or_default(),
        other_ids: own.iter().skip(1).map(|o| o.id.clone()).collect(),
        addresses,
        ..Default::default()
    })
}

/// An alias recognised by another module must not make an erased buyer visible again.
pub(crate) fn check_visible_subject(c: &Connection, f: &Forget) -> Result<()> {
    for id in f.ids() {
        objects::check_not_forgotten(c, &f.workspace_id, id)?;
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct PreviewRecord {
    pub id: String,
    /// Title and type when the record is one of the business records; other modules' ids as is.
    pub title: Option<String>,
    #[serde(rename = "type")]
    pub type_: Option<String>,
}
/// What forgetting would remove, for the owner to read before confirming.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ForgetPreview {
    pub records: Vec<PreviewRecord>,
    pub addresses: Vec<String>,
    pub copies: Vec<chausar_kernel::forget::Copy>,
    pub recognised: Forget,
    /// Generated draft files and their revision history that can be removed.
    pub draft_files: Vec<String>,
    /// What stays after forgetting, and why: kept on purpose, and backups until they are replaced.
    pub stays: Vec<Kept>,
}
pub fn preview(c: &Connection, f: Forget) -> Result<ForgetPreview> {
    check_visible_subject(c, &f)?;
    let ws = f.workspace_id.clone();
    let records = f
        .ids()
        .into_iter()
        .map(|id| {
            let o = objects::load_visible(c, &ws, id).ok();
            PreviewRecord {
                id: id.to_string(),
                title: o.as_ref().map(|o| o.title.clone()),
                type_: o.map(|o| o.type_),
            }
        })
        .collect();
    let mut addresses: Vec<String> = f.keys();
    addresses.sort();
    let drafts = drafts::plan(c, &f)?;
    let draft_files = drafts.files().map(|file| file.path.clone()).collect();
    let mut stays = stays(c, &f)?;
    stays.extend(drafts.stays);
    stays.push(Kept {
        what: "A one-way fingerprint of their addresses".into(),
        why: "So they are never contacted again. It cannot be turned back into the addresses.".into(),
    });
    stays.push(Kept {
        what: "Backups made before now".into(),
        why: "They still hold everything about them until newer backups replace them. If one of them is brought back, forget them again.".into(),
    });
    Ok(ForgetPreview { records, addresses, copies: f.copies.clone(), recognised: f, draft_files, stays })
}
