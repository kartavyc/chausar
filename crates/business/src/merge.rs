//! Merging duplicates, and undoing a merge.
//!
//! A merge moves every record that pointed at a duplicate over to the kept one. That can move a
//! client's matters to another client, so an agent or a workflow may only prepare it: the owner says
//! yes once (`objects.merge` is `owners_yes`), reading both names and how many records move. Each
//! moved record's history says what moved from where, and the engine's memory of whose it is
//! (`whose`) follows the merge. The duplicate keeps a journal of everything the merge did, so that
//! `objects.unmerge` gives it all back: the duplicate, its links, the records that pointed at it and
//! the gaps it filled, each only where nobody changed it since (and those are named).

use crate::objects::{self, Fields, Managed, Object, Source};
use crate::types::{self, FieldKind};
use crate::whose::{self, How};
use chausar_kernel::rusqlite::{self, params};
use chausar_kernel::{Code, Error, NewEvent, Result, Tx};
use schemars::JsonSchema;
use serde::Serialize;
use serde_json::{Map, Value, json};

fn holds(v: &Value, id: &str) -> bool {
    match v {
        Value::String(s) => s == id,
        Value::Array(a) => a.iter().any(|x| x.as_str() == Some(id)),
        _ => false,
    }
}

fn swap(v: &Value, from: &str, to: &str) -> Value {
    match v {
        Value::String(s) if s == from => Value::String(to.into()),
        Value::Array(a) => {
            let mut out: Vec<Value> = Vec::new();
            for x in a {
                let x = if x.as_str() == Some(from) { Value::String(to.into()) } else { x.clone() };
                if !out.contains(&x) {
                    out.push(x);
                }
            }
            Value::Array(out)
        }
        other => other.clone(),
    }
}

/// A record that points at another: id, title, fields, and the keys that hold it.
pub type Pointing = (String, String, Fields, Vec<String>);

/// Records elsewhere whose fields point at `id`, with the fields that do.
pub fn pointing(c: &rusqlite::Connection, ws: &str, id: &str) -> Result<Vec<Pointing>> {
    objects::check_not_forgotten(c, ws, id)?;
    let mut q = c.prepare(
        "SELECT DISTINCT o.id, o.title, o.fields FROM objects o, json_each(o.fields) j WHERE o.workspace_id=?1 AND o.id<>?2 AND o.merged_into IS NULL
         AND (j.value=?2 OR (j.type='array' AND EXISTS (SELECT 1 FROM json_each(j.value) x WHERE x.value=?2)))",
    )?;
    let rows: Vec<(String, String, String)> = q
        .query_map(params![ws, id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    rows.into_iter()
        .map(|(pid, title, raw)| {
            objects::check_not_forgotten(c, ws, &pid)?;
            let fields: Fields = serde_json::from_str(&raw).unwrap_or_default();
            let keys = fields.iter().filter(|(_, v)| holds(v, id)).map(|(k, _)| k.clone()).collect();
            Ok((pid, title, fields, keys))
        })
        .collect()
}

pub(crate) fn check_links(
    c: &rusqlite::Connection,
    ws: &str,
    id: &str,
) -> Result<Vec<(String, String, String)>> {
    let mut q = c.prepare("SELECT from_id, rel, to_id FROM object_links WHERE workspace_id=?1 AND (from_id=?2 OR to_id=?2) ORDER BY from_id, rel, to_id")?;
    let links: Vec<(String, String, String)> = q
        .query_map(params![ws, id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (from, _, to) in &links {
        objects::check_not_forgotten(c, ws, if from == id { to } else { from })?;
    }
    Ok(links)
}

fn link_exists(c: &rusqlite::Connection, l: &(String, String, String)) -> Result<bool> {
    Ok(c.query_row(
        "SELECT count(*) FROM object_links WHERE from_id=? AND rel=? AND to_id=?",
        params![l.0, l.1, l.2],
        |r| r.get::<_, i64>(0),
    )? > 0)
}

/// Merge duplicates into one: the kept record's values win, gaps are filled from the others, links
/// and records that pointed at a duplicate move over, and the duplicates are archived pointing at
/// the kept one, each with a journal for `unmerge`.
pub fn merge(tx: &Tx, ws: &str, into: &str, from: &[String]) -> Result<Object> {
    let keep = objects::load_visible(tx, ws, into)?;
    if keep.merged_into.is_some() {
        return Err(Error::new(Code::NotAllowedNow, "One of those records was already merged."));
    }
    let t = types::get(tx, ws, &keep.type_)?;
    objects::refuse_managed(&t, Managed::No)?;
    let mut fill = Fields::new();
    let mut moved_records: Vec<String> = Vec::new();
    for id in from {
        if id == into {
            continue;
        }
        let o = objects::load_visible(tx, ws, id)?;
        if o.type_ != keep.type_ {
            return Err(Error::invalid("Only records of the same type can be merged."));
        }
        if o.merged_into.is_some() {
            return Err(Error::new(Code::NotAllowedNow, "One of those records was already merged."));
        }
        check_relation_targets(tx, ws, &t, &o.fields)?;
        let mut filled = Map::new();
        for (k, v) in &o.fields {
            if t.field(k).is_some_and(|f| f.kind != FieldKind::Computed && !f.unique)
                && keep.fields.get(k).is_none_or(Value::is_null)
                && !fill.contains_key(k)
            {
                fill.insert(k.clone(), v.clone());
                filled.insert(k.clone(), v.clone());
            }
        }
        // Links: what there was, and which of the kept record's own were there already.
        let links = check_links(tx, ws, id)?;
        let mut already = Vec::new();
        for (f, rel, to) in &links {
            let moved = (
                if f == id { into.to_string() } else { f.clone() },
                rel.clone(),
                if to == id { into.to_string() } else { to.clone() },
            );
            if link_exists(tx, &moved)? {
                already.push(json!([moved.0, moved.1, moved.2]));
            }
        }
        tx.execute(
            "UPDATE OR IGNORE object_links SET from_id=? WHERE workspace_id=? AND from_id=?",
            params![into, ws, id],
        )?;
        tx.execute(
            "UPDATE OR IGNORE object_links SET to_id=? WHERE workspace_id=? AND to_id=?",
            params![into, ws, id],
        )?;
        tx.execute(
            "DELETE FROM object_links WHERE workspace_id=? AND (from_id=? OR to_id=?)",
            params![ws, id, id],
        )?;
        // Records elsewhere that pointed at the duplicate now point at the kept one, with history.
        let mut moved = Vec::new();
        for (pid, _, fields, keys) in pointing(tx, ws, id)? {
            let p = objects::load_visible(tx, ws, &pid)?;
            let pt = types::get(tx, ws, &p.type_)?;
            let mut next = fields.clone();
            let mut diff = Map::new();
            let mut before = Map::new();
            for k in &keys {
                let b = fields.get(k).cloned().unwrap_or(Value::Null);
                let a = swap(&b, id, into);
                diff.insert(k.clone(), json!({"from": b, "to": a}));
                before.insert(k.clone(), json!({"from": b, "to": a}));
                next.insert(k.clone(), a);
            }
            check_relation_targets(tx, ws, &pt, &next)?;
            tx.execute(
                "UPDATE objects SET fields=?, version=?, updated_at=? WHERE id=?",
                params![Value::Object(next.clone()).to_string(), p.version + 1, tx.now, pid],
            )?;
            objects::resync(tx, ws, &pt, &pid, &next, &p.title)?;
            let src = Source { source: Some(format!("merge:{id}:{into}")) };
            objects::record(tx, ws, &pid, p.version + 1, "updated", Value::Object(diff), &src)?;
            whose::swap(tx, &pid, id, into, How::Merged)?;
            tx.emit(NewEvent::new(
                ws,
                "objects",
                "updated",
                &pid,
                json!({"type": pt.name, "changed": keys, "source": src.source}),
            ))?;
            moved.push(json!({"record": pid, "title": p.title, "fields": before}));
            moved_records.push(pid);
        }
        tx.execute(
            "UPDATE objects SET merged_into=?, archived_at=?, version=version+1, updated_at=? WHERE id=?",
            params![into, tx.now, tx.now, id],
        )?;
        // Records that hang on the duplicate only through others remember the kept one now too.
        let through = whose::swap_all(tx, ws, id, into)?;
        objects::unindex(tx, id)?;
        let journal = json!({
            "into": into,
            "links": links.iter().map(|(a, b, c)| json!([a, b, c])).collect::<Vec<_>>(),
            "already": already,
            "moved": moved,
            "filled": filled,
            "whose": through,
        });
        objects::record(tx, ws, id, o.version + 1, "merged", journal, &Source::default())?;
        tx.emit(NewEvent::new(ws, "objects", "merged", id, json!({"type": o.type_, "into": into})))?;
    }
    let src = Source { source: Some(format!("merge:{}", from.join(","))) };
    let out =
        if fill.is_empty() { keep } else { objects::patch(tx, ws, into, fill, None, &src, Managed::No)? };
    objects::record(
        tx,
        ws,
        into,
        out.version,
        "merged",
        json!({"from": from, "moved": moved_records.len()}),
        &src,
    )?;
    Ok(out)
}

/// What undoing a merge gave back, and what it left because it changed since.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Unmerged {
    pub record: Object,
    /// Records that point at it again.
    pub back: Vec<String>,
    /// Records left as they are because somebody changed that field after the merge, by title.
    pub left: Vec<String>,
}

/// The journal of the merge that folded `id` away, if it was merged.
pub fn journal(c: &rusqlite::Connection, ws: &str, id: &str) -> Result<Option<Value>> {
    let o = objects::load_visible(c, ws, id)?;
    let Some(into) = o.merged_into else { return Ok(None) };
    objects::load_visible(c, ws, &into)?;
    let raw: Option<String> = c
        .query_row(
            "SELECT changes FROM object_changes WHERE object_id=? AND kind='merged' ORDER BY id DESC LIMIT 1",
            [id],
            |r| r.get(0),
        )
        .ok();
    let mut j: Value = raw.and_then(|r| serde_json::from_str(&r).ok()).unwrap_or(Value::Null);
    if j["into"].as_str() != Some(into.as_str()) {
        return Ok(Some(json!({"into": into, "old": true})));
    }
    // A record may have been erased after the merge. Its journal entry is no longer actionable
    // and its saved title must not appear in a later approval.
    if let Some(moved) = j["moved"].as_array_mut() {
        for m in moved.iter_mut() {
            let pid = m["record"].as_str().unwrap_or_default();
            match objects::load_visible(c, ws, pid) {
                Ok(p) => m["title"] = json!(p.title),
                Err(e) if e.code == Code::NotFound => *m = Value::Null,
                Err(e) => return Err(e),
            }
        }
        moved.retain(|m| !m.is_null());
    }
    Ok(Some(j))
}

/// Give back what a merge took: the record itself, its links, the records that pointed at it (each
/// field only if it still holds what the merge put there) and the gaps it filled in the kept record.
pub fn unmerge(tx: &Tx, ws: &str, id: &str) -> Result<Unmerged> {
    let j = journal(tx, ws, id)?.ok_or_else(|| {
        Error::new(Code::NotAllowedNow, "This record was not merged, so there is nothing to undo.")
    })?;
    if j["old"] == true {
        return Err(Error::new(
            Code::NotAllowedNow,
            "This merge was made before Chausar kept what a merge moved, so it cannot be undone.",
        )
        .recovery("Change the records that should point at it again by hand."));
    }
    let into = j["into"].as_str().unwrap_or_default().to_string();
    let o = objects::load_visible(tx, ws, id)?;
    let t = types::get(tx, ws, &o.type_)?;
    tx.execute(
        "UPDATE objects SET merged_into=NULL, archived_at=NULL, version=version+1, updated_at=? WHERE id=?",
        params![tx.now, id],
    )?;
    // Links: the duplicate's own come back; the moved copies go unless they were there before.
    let already: Vec<Value> = j["already"].as_array().cloned().unwrap_or_default();
    for l in j["links"].as_array().into_iter().flatten() {
        let (f, rel, to) = (
            l[0].as_str().unwrap_or_default(),
            l[1].as_str().unwrap_or_default(),
            l[2].as_str().unwrap_or_default(),
        );
        if !present(tx, ws, f)? || !present(tx, ws, to)? {
            continue;
        }
        let mf = if f == id { into.as_str() } else { f };
        let mt = if to == id { into.as_str() } else { to };
        if !already.contains(&json!([mf, rel, mt])) {
            tx.execute(
                "DELETE FROM object_links WHERE from_id=? AND rel=? AND to_id=?",
                params![mf, rel, mt],
            )?;
        }
        tx.execute(
            "INSERT OR IGNORE INTO object_links(workspace_id,from_id,rel,to_id,created_at) VALUES(?,?,?,?,?)",
            params![ws, f, rel, to, tx.now],
        )?;
    }
    check_relation_targets(tx, ws, &t, &o.fields)?;
    objects::resync(tx, ws, &t, id, &o.fields, &o.title)?;
    let src = Source { source: Some(format!("unmerge:{id}:{into}")) };
    let (mut back, mut left) = (Vec::new(), Vec::new());
    for m in j["moved"].as_array().into_iter().flatten() {
        let pid = m["record"].as_str().unwrap_or_default();
        let p = objects::load_visible(tx, ws, pid)?;
        let pt = types::get(tx, ws, &p.type_)?;
        let mut next = p.fields.clone();
        let mut diff = Map::new();
        let mut kept = false;
        for (k, ch) in m["fields"].as_object().into_iter().flatten() {
            let now = p.fields.get(k).cloned().unwrap_or(Value::Null);
            if now == ch["to"] && p.merged_into.is_none() {
                next.insert(k.clone(), ch["from"].clone());
                diff.insert(k.clone(), json!({"from": now, "to": ch["from"]}));
            } else {
                kept = true;
            }
        }
        if kept {
            left.push(m["title"].as_str().unwrap_or(pid).to_string());
        }
        if diff.is_empty() {
            continue;
        }
        check_relation_targets(tx, ws, &pt, &next)?;
        tx.execute(
            "UPDATE objects SET fields=?, version=?, updated_at=? WHERE id=?",
            params![Value::Object(next.clone()).to_string(), p.version + 1, tx.now, pid],
        )?;
        objects::resync(tx, ws, &pt, pid, &next, &p.title)?;
        objects::record(tx, ws, pid, p.version + 1, "updated", Value::Object(diff), &src)?;
        whose::swap(tx, pid, &into, id, How::Unmerged)?;
        tx.emit(NewEvent::new(
            ws,
            "objects",
            "updated",
            pid,
            json!({"type": pt.name, "source": src.source}),
        ))?;
        back.push(pid.to_string());
    }
    for r in j["whose"].as_array().into_iter().flatten().filter_map(Value::as_str) {
        if present(tx, ws, r)? {
            whose::swap(tx, r, &into, id, How::Unmerged)?;
        }
    }
    // Gaps it filled in the kept record, where they still hold what it brought.
    let keep = objects::load_visible(tx, ws, &into)?;
    let mut clear = Fields::new();
    for (k, v) in j["filled"].as_object().into_iter().flatten() {
        if keep.fields.get(k) == Some(v) && t.field(k).is_some_and(|f| !f.required) {
            clear.insert(k.clone(), Value::Null);
        }
    }
    if !clear.is_empty() {
        objects::patch(tx, ws, &into, clear, None, &src, Managed::No)?;
    }
    let v: u32 = tx.query_row("SELECT version FROM objects WHERE id=?", [id], |r| r.get(0))?;
    objects::record(tx, ws, id, v, "unmerged", json!({"from": into, "back": back, "left": left}), &src)?;
    whose::note(tx, ws, id, How::First)?;
    tx.emit(NewEvent::new(ws, "objects", "restored", id, json!({"type": o.type_, "unmerged_from": into})))?;
    Ok(Unmerged { record: objects::load(tx, ws, id)?, back, left })
}

fn present(c: &rusqlite::Connection, ws: &str, id: &str) -> Result<bool> {
    match objects::load_visible(c, ws, id) {
        Ok(_) => Ok(true),
        Err(e) if e.code == Code::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

fn check_relation_targets(
    c: &rusqlite::Connection,
    ws: &str,
    t: &types::TypeDef,
    fields: &Fields,
) -> Result<()> {
    for f in t.live_fields().filter(|f| f.kind == FieldKind::Relation) {
        let Some(value) = fields.get(&f.key) else { continue };
        for id in
            value.as_str().into_iter().chain(value.as_array().into_iter().flatten().filter_map(Value::as_str))
        {
            objects::check_not_forgotten(c, ws, id)?;
        }
    }
    Ok(())
}
