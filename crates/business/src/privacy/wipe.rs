//! Emptying chosen fields on chosen records, for good: the values leave the record, its change
//! history, search, and the copies other parts of Chausar keep of it. That something changed,
//! when and by whom stays. Nobody is forgotten: no address is marked, and other records, even of
//! the same person, are left as they are.

use crate::objects::{self, Managed};
use crate::types::{self, FieldKind, TypeDef};
use chausar_kernel::forget::{GONE, Who};
use chausar_kernel::{Ctx, Error, Facts, Kept, NewEvent, Result, Tx};
use rusqlite::{Connection, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

/// What stands in change history where a value was.
const ERASED: &str = "[erased]";
const MOST_RECORDS: usize = 200;
const MOST_FIELDS: usize = 30;
/// Where a value shorter than this is only cleared by the field it sat in, never by its letters.
const SHORTEST: usize = 3;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Erase {
    /// The records, all in this workspace.
    pub ids: Vec<String>,
    /// The fields to empty on each of them, by key (`email`, `phone`).
    pub fields: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ErasedField {
    pub field: String,
    pub title: String,
    /// Whether the record held a value in this field when you asked.
    pub had_value: bool,
    /// How many entries of its change history held a value of this field.
    pub history_entries: u32,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ErasedRecord {
    pub id: String,
    pub name: String,
    #[serde(rename = "type")]
    pub type_: String,
    pub fields: Vec<ErasedField>,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct Cleared {
    /// Records emptied.
    pub records: u32,
    /// Change history entries whose values were replaced.
    pub history_entries: u32,
    /// Search entries made again from what is left.
    pub search_entries: u32,
    /// Receipts, approvals, events and other logs that quoted them, cleared where they did.
    pub logs: u32,
    /// Suggestions and cached dashboards or shared pages that showed them.
    pub copies: u32,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Erased {
    pub erased: Vec<ErasedRecord>,
    pub cleared: Cleared,
    /// What stays, and why.
    pub kept: Vec<Kept>,
    /// What this does not reach.
    pub not_reached: Vec<Kept>,
    /// Backups made earlier still hold the old values until they are replaced.
    pub backups: String,
}

struct Target {
    id: String,
    version: u32,
    title: String,
    t: TypeDef,
    merged: Vec<String>,
}

fn asked(i: &Erase) -> Result<(Vec<String>, Vec<String>)> {
    let list = |v: &[String]| -> Vec<String> {
        let mut seen = BTreeSet::new();
        v.iter().map(|s| s.trim().to_string()).filter(|s| !s.is_empty() && seen.insert(s.clone())).collect()
    };
    let (ids, fields) = (list(&i.ids), list(&i.fields));
    if ids.is_empty() || fields.is_empty() {
        return Err(Error::invalid("Name the records and the fields to empty."));
    }
    if ids.len() > MOST_RECORDS {
        return Err(Error::invalid(format!("Choose up to {MOST_RECORDS} records at a time.")));
    }
    if fields.len() > MOST_FIELDS {
        return Err(Error::invalid(format!("Choose up to {MOST_FIELDS} fields at a time.")));
    }
    Ok((ids, fields))
}

/// Check everything before anything changes: the records are here, may be changed by hand, and
/// every field is one the type has, keeps a value, and does not have to have one.
fn targets(c: &Connection, ws: &str, ids: &[String], fields: &[String]) -> Result<Vec<Target>> {
    let mut out = Vec::new();
    for id in ids {
        let o = objects::load_visible(c, ws, id)?;
        let t = types::get(c, ws, &o.type_)?;
        objects::refuse_managed(&t, Managed::No)?;
        for k in fields {
            let f = t.field(k).ok_or_else(|| objects::unknown_field(&t, k))?;
            let why = if f.required {
                Some("is needed on every one, so it cannot be emptied.")
            } else if f.kind == FieldKind::Computed {
                Some("is worked out from other fields, so nothing is kept in it.")
            } else {
                None
            };
            if let Some(why) = why {
                return Err(Error::invalid(format!("{} ({k}) {why}", f.title)).data(json!({"field": k})));
            }
        }
        let mut q = c.prepare("SELECT id FROM objects WHERE workspace_id=?1 AND merged_into=?2")?;
        let merged = q.query_map(params![ws, id], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        out.push(Target { id: id.clone(), version: o.version, title: o.title, t, merged });
    }
    Ok(out)
}

fn names(list: &[String]) -> String {
    match list {
        [] => String::new(),
        [a] => a.clone(),
        [a, b] => format!("{a} and {b}"),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// What the owner sees before agreeing: how many records and which, and which fields. A change
/// of either, or of a record since, is a new request.
pub async fn erase_facts(c: Ctx, v: Value) -> Facts {
    let strings = |k: &str| -> Vec<String> {
        v.get(k)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect()
    };
    let nothing = || Facts { summary: Some("Erase fields from records".into()), ..Default::default() };
    let Ok(ws) = c.workspace().map(str::to_string) else { return nothing() };
    let Ok((ids, fields)) = asked(&Erase { ids: strings("ids"), fields: strings("fields") }) else {
        return nothing();
    };
    let Ok(ts) = c.read(|db| targets(db, &ws, &ids, &fields)) else { return nothing() };
    let titles: Vec<String> = fields
        .iter()
        .map(|k| ts.first().and_then(|t| t.t.field(k)).map_or(k.clone(), |f| f.title.to_lowercase()))
        .collect();
    let shown: Vec<String> = ts.iter().take(8).map(|t| t.title.clone()).collect();
    let more = ts.len().saturating_sub(shown.len());
    let who = match more {
        0 => names(&shown),
        n => format!("{} and {n} more", shown.join(", ")),
    };
    let count = match ts.len() {
        1 => "1 record".to_string(),
        n => format!("{n} records"),
    };
    let summary = format!("Erase {} for good from {count}: {who}", names(&titles));
    let mut sorted: Vec<(&str, &str, u32)> =
        ts.iter().map(|t| (t.id.as_str(), t.title.as_str(), t.version)).collect();
    sorted.sort();
    let mut keys = fields.clone();
    keys.sort();
    let seen = hex::encode(Sha256::digest(json!({"records": sorted, "fields": keys}).to_string()));
    Facts {
        object_id: (ts.len() == 1).then(|| ts[0].id.clone()),
        content: Some(seen),
        summary: Some(summary),
        ..Default::default()
    }
}

/// Text under an erased key goes, whatever its shape (numbers, yes or no, money, lists).
/// Blank the named fields where a record's fields are written (`"fields": {..}`), and nowhere
/// else: a key called `to` or `text` in a message is not the record's field (safety review five,
/// finding 43).
fn under_keys(v: &mut Value, keys: &[String]) -> bool {
    match v {
        Value::Object(o) => {
            let mut hit = false;
            for (k, x) in o.iter_mut() {
                if k == "fields"
                    && let Some(f) = x.as_object_mut()
                {
                    for (fk, fx) in f.iter_mut() {
                        if keys.contains(fk) && !fx.is_null() && *fx != GONE {
                            *fx = json!(GONE);
                            hit = true;
                        }
                    }
                } else {
                    hit |= under_keys(x, keys);
                }
            }
            hit
        }
        Value::Array(a) => a.iter_mut().fold(false, |hit, x| under_keys(x, keys) | hit),
        _ => false,
    }
}

/// The strings a stored value is made of, when it is text or a list of text.
fn texts(v: &Value, out: &mut BTreeSet<String>) {
    match v {
        Value::String(s) if s.trim().chars().count() >= SHORTEST && s != ERASED => {
            out.insert(s.trim().to_string());
        }
        Value::Array(a) => a.iter().for_each(|x| texts(x, out)),
        _ => {}
    }
}

/// Rows of `table` that name one of the records, with their values cleared.
struct Logs<'a> {
    tx: &'a Tx<'a>,
    ids: String,
    keys: Vec<String>,
    who: Option<Who>,
}
impl Logs<'_> {
    fn clear(&self, t: &str) -> Option<String> {
        if let Ok(mut v) = serde_json::from_str::<Value>(t)
            && (v.is_object() || v.is_array())
        {
            let a = under_keys(&mut v, &self.keys);
            let b = self.who.as_ref().is_some_and(|w| w.data(&mut v));
            return (a || b).then(|| v.to_string());
        }
        self.who.as_ref().and_then(|w| w.text(t))
    }
    /// `names` is an SQL condition on the row that holds when a column of it quotes the records.
    fn rows(&self, table: &str, key: &str, cols: &[&str], scope: &str, names: &str) -> Result<u32> {
        let sql = format!("SELECT {key}, {} FROM {table} WHERE {scope} AND ({names})", cols.join(", "));
        let mut found: Vec<(rusqlite::types::Value, Vec<Option<String>>)> = Vec::new();
        {
            let mut q = self.tx.prepare(&sql)?;
            let mut rows = q.query([])?;
            while let Some(r) = rows.next()? {
                let new: Vec<Option<String>> = (1..=cols.len())
                    .map(|i| Ok(r.get::<_, Option<String>>(i)?.and_then(|t| self.clear(&t))))
                    .collect::<rusqlite::Result<_>>()?;
                if new.iter().any(Option::is_some) {
                    found.push((r.get(0)?, new));
                }
            }
        }
        let mut n = 0;
        for (k, new) in found {
            for (c, v) in cols.iter().zip(&new) {
                if let Some(v) = v {
                    self.tx.execute(&format!("UPDATE {table} SET {c}=?1 WHERE {key}=?2"), params![v, k])?;
                }
            }
            n += 1;
        }
        Ok(n)
    }
    /// A row names the records when one of `cols` holds one of their ids.
    fn naming(&self, cols: &[&str]) -> String {
        let any = cols
            .iter()
            .map(|c| format!("instr(coalesce({c},''), j.value) > 0"))
            .collect::<Vec<_>>()
            .join(" OR ");
        format!("EXISTS (SELECT 1 FROM json_each('{}') j WHERE {any})", self.ids)
    }
}

fn has_table(c: &Connection, name: &str) -> bool {
    c.query_row("SELECT 1 FROM sqlite_master WHERE type='table' AND name=?", [name], |_| Ok(())).is_ok()
}

/// Empty the fields on the records, in one go.
pub fn erase_fields(tx: &Tx, ws: &str, i: &Erase) -> Result<Erased> {
    let (ids, fields) = asked(i)?;
    let ts = targets(tx, ws, &ids, &fields)?;
    tx.execute_batch("PRAGMA secure_delete = ON;")?;
    let mut seen_values: BTreeSet<String> = BTreeSet::new();
    let (mut records, mut cleared) = (Vec::new(), Cleared::default());
    for t in &ts {
        let o = objects::load(tx, ws, &t.id)?;
        let mut had: BTreeMap<&str, bool> = BTreeMap::new();
        let mut stored = o.fields.clone();
        let mut lineage: Map<String, Value> =
            serde_json::from_str(
                &tx.query_row("SELECT lineage FROM objects WHERE id=?", [&t.id], |r| r.get::<_, String>(0))?,
            )
            .unwrap_or_default();
        for k in &fields {
            if let Some(v) = stored.remove(k).filter(|v| !v.is_null()) {
                texts(&v, &mut seen_values);
                had.insert(k, true);
            }
            lineage.remove(k);
        }
        // The change history, entry by entry: the fact that it changed stays, the values go.
        let mut in_history: BTreeMap<&str, u32> = BTreeMap::new();
        let rows: Vec<(i64, String, String)> = {
            let mut q = tx.prepare(
                "SELECT id, kind, changes FROM object_changes WHERE object_id=?1 AND workspace_id=?2",
            )?;
            q.query_map(params![t.id, ws], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
                .collect::<rusqlite::Result<_>>()?
        };
        for (row, kind, raw) in rows {
            let Ok(mut ch) = serde_json::from_str::<Value>(&raw) else { continue };
            let mut touched: Vec<&str> = Vec::new();
            let blank = |x: &mut Value, seen: &mut BTreeSet<String>| {
                if x.is_null() || *x == ERASED {
                    return false;
                }
                texts(x, seen);
                *x = json!(ERASED);
                true
            };
            match (kind.as_str(), ch.as_object_mut()) {
                ("created", Some(m)) => {
                    for k in &fields {
                        if m.get_mut(k).is_some_and(|x| blank(x, &mut seen_values)) {
                            touched.push(k);
                        }
                    }
                }
                ("updated", Some(m)) => {
                    for k in &fields {
                        let Some(d) = m.get_mut(k).and_then(Value::as_object_mut) else { continue };
                        let a = d.get_mut("from").is_some_and(|x| blank(x, &mut seen_values));
                        let b = d.get_mut("to").is_some_and(|x| blank(x, &mut seen_values));
                        if a || b {
                            touched.push(k);
                        }
                    }
                }
                ("linked" | "unlinked", Some(m)) => {
                    let rel = m.get("rel").and_then(Value::as_str).unwrap_or_default().to_string();
                    if let Some(k) = fields.iter().find(|k| **k == rel)
                        && m.get_mut("to").is_some_and(|x| blank(x, &mut seen_values))
                    {
                        touched.push(k);
                    }
                }
                _ => {}
            }
            if !touched.is_empty() {
                tx.execute("UPDATE object_changes SET changes=?1 WHERE id=?2", params![ch.to_string(), row])?;
                cleared.history_entries += 1;
                for k in touched {
                    *in_history.entry(k).or_default() += 1;
                }
            }
        }
        if !had.is_empty() {
            let next = o.version + 1;
            let title = {
                let f = &t.t;
                match stored.get(&f.title_field) {
                    Some(Value::String(s)) if !s.is_empty() => s.clone(),
                    _ => format!("Untitled {}", f.title.to_lowercase()),
                }
            };
            tx.execute(
                "UPDATE objects SET fields=?1, title=?2, version=?3, lineage=?4, updated_at=?5 WHERE id=?6",
                params![
                    Value::Object(stored.clone()).to_string(),
                    title,
                    next,
                    Value::Object(lineage).to_string(),
                    tx.now,
                    t.id
                ],
            )?;
            // A relation field also lives in the links table.
            for k in fields.iter().filter(|k| t.t.field(k).is_some_and(|f| f.kind == FieldKind::Relation)) {
                tx.execute("DELETE FROM object_links WHERE from_id=?1 AND rel=?2", params![t.id, k])?;
            }
            let src = Some("objects.erase_fields");
            let gone: Vec<&&str> = had.keys().collect();
            tx.execute(
                "INSERT INTO object_changes(object_id,workspace_id,version,kind,changes,source,actor,at) VALUES(?,?,?,?,?,?,?,?)",
                params![t.id, ws, next, "erased", json!({"fields": gone}).to_string(), src, tx.actor(), tx.now],
            )?;
            tx.emit(NewEvent::new(
                ws,
                "objects",
                "erased",
                &t.id,
                json!({"type": t.t.name, "fields": gone, "source": src}),
            ))?;
            cleared.records += 1;
        }
        objects::reindex(tx, ws, &t.id)?;
        cleared.search_entries += 1;
        let now = objects::load(tx, ws, &t.id)?;
        records.push(ErasedRecord {
            id: t.id.clone(),
            name: now.title,
            type_: t.t.name.clone(),
            fields: fields
                .iter()
                .map(|k| ErasedField {
                    field: k.clone(),
                    title: t.t.field(k).map(|f| f.title.clone()).unwrap_or_default(),
                    had_value: had.contains_key(k.as_str()),
                    history_entries: in_history.get(k.as_str()).copied().unwrap_or(0),
                })
                .collect(),
        });
    }

    // What other parts of Chausar copied of these records while they held the values.
    let who = if seen_values.is_empty() {
        None
    } else {
        Some(Who::of(&seen_values.into_iter().collect::<Vec<_>>())?)
    };
    let ids_json = serde_json::to_string(&ids)?.replace('\'', "''");
    let logs = Logs { tx, ids: ids_json, keys: fields.clone(), who };
    // A request still waiting to change these records would bring the values back or act on what
    // is gone: it is withdrawn, and says why. Requests of other kinds that only name the record
    // (a message about it, say) are not the record's and are left whole.
    let waiting: Vec<String> = {
        let mut q = tx.prepare(&format!(
            "SELECT id FROM approvals WHERE workspace_id=?1 AND state='pending' AND tool LIKE 'objects.%' AND {}",
            logs.naming(&["input"])
        ))?;
        q.query_map([ws], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?
    };
    for id in &waiting {
        tx.advance::<chausar_kernel::approval::ApprovalMachine>(
            id,
            chausar_kernel::approval::ApprovalEvent::Withdraw,
            Some("Fields of the record it would change were erased."),
        )?;
        // What it asked to write would have been those fields: it goes. Who asked, for what kind
        // of change, and that it was withdrawn stay.
        tx.execute(
            "UPDATE approvals SET input='{\"forgotten\":true}', facts='{\"forgotten\":true}' WHERE id=?",
            [id],
        )?;
    }
    let w = format!("(workspace_id = '{}' OR workspace_id IS NULL)", ws.replace('\'', "''"));
    let own = format!("workspace_id = '{}'", ws.replace('\'', "''"));
    // Only what the records' own operations wrote: a receipt of a message or a request to send one
    // that names the record is not the record's, and keeps every word (safety review five, 43).
    let records_own = [
        ("events", "seq", &["data"][..], "topic='objects'"),
        ("transitions", "id", &["reason"][..], "entity_id IN (SELECT value FROM json_each(?ids))"),
        ("jobs", "id", &["payload", "result", "error"][..], "kind LIKE 'objects.%'"),
        (
            "approvals",
            "id",
            &["title", "summary", "input", "facts", "because", "answer_note", "result"][..],
            "tool LIKE 'objects.%'",
        ),
    ];
    for (table, key, cols, whose) in records_own {
        let mut named = cols.to_vec();
        if table == "events" || table == "transitions" {
            named.push("entity_id");
        }
        let whose = whose.replace("?ids", &format!("'{}'", logs.ids));
        cleared.logs += logs.rows(table, key, cols, &format!("{w} AND {whose}"), &logs.naming(&named))?;
    }
    cleared.logs += logs.rows(
        "job_steps",
        "rowid",
        &["output"],
        "job_id IN (SELECT id FROM jobs WHERE kind LIKE 'objects.%')",
        &format!(
            "{} OR job_id IN (SELECT id FROM jobs WHERE {})",
            logs.naming(&["output"]),
            logs.naming(&["payload"])
        ),
    )?;
    let insight = ["title", "body", "evidence", "suggestion", "reasoning", "result"];
    cleared.copies += logs.rows("insights", "id", &insight, &own, &logs.naming(&["evidence"]))?;
    cleared.copies += logs.rows(
        "insight_threads",
        "thread_id",
        &["title"],
        &own,
        &format!("about IN (SELECT value FROM json_each('{}'))", logs.ids),
    )?;
    // Written summaries are only a cache, made again when the facts change.
    cleared.copies += tx.execute("DELETE FROM briefing_notes WHERE workspace_id=?", [ws])? as u32;
    // Pages other modules drew from them: dashboard snapshots and shared pages.
    for (table, key, col) in
        [("dashboard_snapshots", "id", "data"), ("dashboard_shares", "token_hash", "html")]
    {
        if has_table(tx, table) {
            cleared.copies += logs.rows(table, key, &[col], &own, "1")?;
        }
    }
    // Deleted words must not linger in the search index's own pages.
    tx.execute("INSERT INTO objects_fts(objects_fts) VALUES('optimize')", [])?;
    tx.execute_batch("PRAGMA secure_delete = OFF;")?;

    let each = |what: &str, why: &str| Kept { what: what.into(), why: why.into() };
    let mut kept = vec![
        each(
            "That each record changed, when, and who changed it",
            "The history shows that something was emptied and by whom, never what it held.",
        ),
        each(
            "The records themselves, and every other field on them",
            "Only the fields you named were emptied.",
        ),
    ];
    let merged: Vec<&str> = ts.iter().flat_map(|t| t.merged.iter().map(String::as_str)).collect();
    if !merged.is_empty() {
        kept.push(each(
            &format!(
                "{} duplicate{} that were merged into these records",
                merged.len(),
                if merged.len() == 1 { "" } else { "s" }
            ),
            "They are records of their own and keep their values. Name them to empty them too.",
        ));
    }
    kept.push(each(
        "Other records of the same person",
        "The same person may belong to another client. No address is marked as forgotten; use privacy.forget for that.",
    ));
    let not_reached = vec![
        each("Messages", "Emails and chats that quote these values are not changed."),
        each("Files", "Documents, attachments and pictures are not opened or changed."),
        each(
            "What other tools keep",
            "Notes and memory kept by agents, and records of other modules, are separate; so are issued invoices.",
        ),
    ];
    Ok(Erased {
        erased: records,
        cleared,
        kept,
        not_reached,
        backups: "Backups made before now still hold the old values until they are replaced. Daily backups are kept for seven days; backups you made yourself stay until you delete them.".into(),
    })
}
