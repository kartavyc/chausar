//! Objects: validated fields, optimistic versions, links, full history, lineage and search.
//!
//! Every write goes through `create` or `patch` so validation, the search index, history, lineage
//! and events can never drift apart. Money documents pass `Managed::Yes`; `objects.*` never does.

use crate::types::{self, Cardinality, Expr, FieldDef, FieldKind, TypeDef};
use crate::util;
use chausar_kernel::{Code, Error, Money, Ms, NewEvent, Result, Tx, new_id};
use chrono::NaiveDate;
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

pub type Fields = Map<String, Value>;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Object {
    pub id: String,
    pub workspace_id: String,
    #[serde(rename = "type")]
    pub type_: String,
    pub title: String,
    pub fields: Fields,
    pub state: Option<String>,
    pub version: u32,
    pub created_at: Ms,
    pub updated_at: Ms,
    pub archived: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
    /// Set when this object was merged into another.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub merged_into: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub links: Option<Vec<Link>>,
    /// Which source or run last set each field.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lineage: Option<Map<String, Value>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "RecordLink")]
pub struct Link {
    pub rel: String,
    /// `out` when this object points at the other, `in` when the other points here.
    pub direction: String,
    pub id: String,
    #[serde(rename = "type")]
    pub type_: String,
    pub title: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Managed {
    Yes,
    No,
}

/// Who and what is writing, for history and lineage.
#[derive(Debug, Clone, Default)]
pub struct Source {
    /// `import:csv:{digest}`, `connector:gmail`, `playbook:{id}`, or `None` for a person typing.
    pub source: Option<String>,
}

/// The file a record came in with, when it came in with many: a client's file read in and
/// accepted (`import:imp_…`). Its events carry it as `batch`, so a workflow starts once for the
/// file (`objects imported`) and not once for each of its records.
pub fn batch_of(src: &Source) -> Option<&str> {
    let s = src.source.as_deref()?.strip_prefix("import:")?;
    s.starts_with("imp_").then(|| s.split(':').next().unwrap_or(s))
}
fn with_batch(mut data: Value, src: &Source) -> Value {
    if let (Some(b), Some(m)) = (batch_of(src), data.as_object_mut()) {
        m.insert("batch".into(), json!(b));
    }
    data
}

pub(crate) const COLS: &str = "id, workspace_id, type, title, fields, state, version, origin, lineage, archived_at, merged_into, created_at, updated_at";

pub fn row(r: &rusqlite::Row) -> rusqlite::Result<Object> {
    let fields: Value = chausar_kernel::json_col(r, "fields")?;
    Ok(Object {
        id: r.get("id")?,
        workspace_id: r.get("workspace_id")?,
        type_: r.get("type")?,
        title: r.get("title")?,
        fields: match fields {
            Value::Object(m) => m,
            _ => Map::new(),
        },
        state: r.get("state")?,
        version: r.get("version")?,
        origin: r.get("origin")?,
        lineage: None,
        archived: r.get::<_, Option<i64>>("archived_at")?.is_some(),
        merged_into: r.get("merged_into")?,
        created_at: r.get("created_at")?,
        updated_at: r.get("updated_at")?,
        links: None,
    })
}

/// Load stored data for internal callers, including issued money and erasure.
pub fn load(c: &Connection, ws: &str, id: &str) -> Result<Object> {
    c.query_row(&format!("SELECT {COLS} FROM objects WHERE id=? AND workspace_id=?"), params![id, ws], row)
        .optional()?
        .ok_or_else(|| Error::not_found("record", id))
}

/// The erasure marker also covers legacy Desk stubs and survives an archive or version change.
pub(crate) fn visible_sql(alias: &str) -> String {
    format!(
        "NOT EXISTS (SELECT 1 FROM object_changes h
                      WHERE h.object_id={alias}.id AND h.workspace_id={alias}.workspace_id AND h.kind='forgotten')"
    )
}

pub(crate) fn forgotten(c: &Connection, ws: &str, id: &str) -> Result<bool> {
    Ok(c.prepare_cached(
        "SELECT 1 FROM object_changes WHERE workspace_id=? AND object_id=? AND kind='forgotten' LIMIT 1",
    )?
    .exists(params![ws, id])?)
}

pub(crate) fn check_not_forgotten(c: &Connection, ws: &str, id: &str) -> Result<()> {
    if forgotten(c, ws, id)? {
        return Err(Error::not_found("record", id));
    }
    Ok(())
}

/// Generic record access. Issued documents and erasure use the raw loader for retained data.
pub(crate) fn load_visible(c: &Connection, ws: &str, id: &str) -> Result<Object> {
    c.prepare_cached(&format!(
        "SELECT {COLS} FROM objects o WHERE id=? AND workspace_id=? AND {}",
        visible_sql("o")
    ))?
    .query_row(params![id, ws], row)
    .optional()?
    .ok_or_else(|| Error::not_found("record", id))
}

/// Merged records are kept for recovery and history, outside the live record surface.
pub(crate) fn live_sql(alias: &str) -> String {
    format!("{alias}.merged_into IS NULL AND {}", visible_sql(alias))
}

pub(crate) fn load_live(c: &Connection, ws: &str, id: &str) -> Result<Object> {
    c.prepare_cached(&format!(
        "SELECT {COLS} FROM objects o WHERE id=? AND workspace_id=? AND {}",
        live_sql("o")
    ))?
    .query_row(params![id, ws], row)
    .optional()?
    .ok_or_else(|| Error::not_found("record", id))
}

/// Check the record and its dependent reads in one snapshot. Owner recovery can read merge history.
pub(crate) fn read_record<T>(
    c: &Connection,
    ws: &str,
    id: &str,
    live_only: bool,
    read: impl FnOnce(&Connection) -> Result<T>,
) -> Result<T> {
    if !live_only {
        return read(c);
    }
    let snapshot = c.unchecked_transaction()?;
    load_live(&snapshot, ws, id)?;
    read(&snapshot)
}

fn lineage_of(c: &Connection, id: &str) -> Result<Map<String, Value>> {
    let raw: String = c.query_row("SELECT lineage FROM objects WHERE id=?", [id], |r| r.get(0))?;
    Ok(serde_json::from_str(&raw).unwrap_or_default())
}

/// Fill in computed fields and drop hidden ones for display.
pub fn present(o: &mut Object, t: &TypeDef, today: NaiveDate) {
    for f in &t.fields {
        if f.removed {
            o.fields.remove(&f.key);
        }
    }
    for f in t.live_fields().filter(|f| f.kind == FieldKind::Computed) {
        if let Some(e) = &f.formula {
            let v = eval(e, &o.fields, today).into_json();
            o.fields.insert(f.key.clone(), v);
        }
    }
}

pub fn get(c: &Connection, ws: &str, id: &str, links: bool, lineage: bool, now: Ms) -> Result<Object> {
    let mut o = load_visible(c, ws, id)?;
    let t = types::get(c, ws, &o.type_)?;
    let place = util::place(c, ws)?;
    present(&mut o, &t, place.day(now));
    if links {
        o.links = Some(related(c, ws, id, None)?);
    }
    if lineage {
        o.lineage = Some(lineage_of(c, id)?);
    }
    Ok(o)
}

pub fn related(c: &Connection, ws: &str, id: &str, rel: Option<&str>) -> Result<Vec<Link>> {
    load_visible(c, ws, id)?;
    let visible = live_sql("o");
    let mut q = c.prepare_cached(&format!(
        "SELECT l.rel, 'out' AS dir, o.id, o.type, o.title FROM object_links l JOIN objects o ON o.id=l.to_id
           WHERE l.from_id=?1 AND l.workspace_id=?2 AND o.workspace_id=?2 AND (?3 IS NULL OR l.rel=?3) AND {visible}
         UNION ALL
         SELECT l.rel, 'in', o.id, o.type, o.title FROM object_links l JOIN objects o ON o.id=l.from_id
           WHERE l.to_id=?1 AND l.workspace_id=?2 AND o.workspace_id=?2 AND (?3 IS NULL OR l.rel=?3) AND {visible}
         ORDER BY 1, 5",
    ))?;
    let rows = q.query_map(params![id, ws, rel], |r| {
        Ok(Link { rel: r.get(0)?, direction: r.get(1)?, id: r.get(2)?, type_: r.get(3)?, title: r.get(4)? })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn bad(f: &FieldDef, why: &str) -> Error {
    Error::invalid(format!("\"{}\" {why}", f.title)).data(json!({"field": f.key}))
}

fn not_an_amount(f: &FieldDef, cell: &str, cur: &str) -> Error {
    let title = &f.title;
    Error::invalid(format!("\"{title}\": \"{cell}\" should be an amount, such as 1,250.50 in {cur}."))
        .data(json!({"field": f.key}))
}

/// Check and normalise one value. `Null` means clear the field.
pub fn validate(c: &Connection, ws: &str, f: &FieldDef, v: Value) -> Result<Value> {
    validate_value(c, ws, f, v, Managed::No)
}

fn validate_value(c: &Connection, ws: &str, f: &FieldDef, v: Value, managed: Managed) -> Result<Value> {
    use FieldKind::*;
    if v.is_null() {
        return Ok(Value::Null);
    }
    let text = |v: &Value| v.as_str().map(str::trim).map(str::to_string);
    Ok(match f.kind {
        Text | LongText => {
            let s = text(&v).ok_or_else(|| bad(f, "should be text."))?;
            let max = f.max_length.unwrap_or(if f.kind == Text { 1000 } else { 200_000 }) as usize;
            if s.chars().count() > max {
                return Err(bad(f, &format!("is longer than {max} characters.")));
            }
            if s.is_empty() { Value::Null } else { Value::String(s) }
        }
        Number => {
            let n = v.as_f64().filter(|n| n.is_finite()).ok_or_else(|| bad(f, "should be a number."))?;
            if f.min.is_some_and(|m| n < m as f64) || f.max.is_some_and(|m| n > m as f64) {
                return Err(bad(f, "is out of range."));
            }
            v
        }
        Integer => {
            let n = v.as_i64().ok_or_else(|| bad(f, "should be a whole number."))?;
            if f.min.is_some_and(|m| n < m) || f.max.is_some_and(|m| n > m) {
                return Err(bad(
                    f,
                    &format!(
                        "should be between {} and {}.",
                        f.min.unwrap_or(i64::MIN),
                        f.max.unwrap_or(i64::MAX)
                    ),
                ));
            }
            json!(n)
        }
        Money => {
            // A person's cell is read as an amount in the workspace's currency; the engine's own
            // `{minor, currency}` form is taken as it is. What is neither is refused in plain words
            // that keep what was written.
            let cur = util::place(c, ws)?.currency;
            let m: chausar_kernel::Money = match &v {
                Value::String(cell) => {
                    chausar_kernel::Money::parse(cell, &cur).map_err(|_| not_an_amount(f, cell, &cur))?
                }
                Value::Number(n) => chausar_kernel::Money::parse(&n.to_string(), &cur)
                    .map_err(|_| not_an_amount(f, &n.to_string(), &cur))?,
                _ => serde_json::from_value(v.clone()).map_err(|_| not_an_amount(f, &v.to_string(), &cur))?,
            };
            let m = chausar_kernel::Money::new(m.minor, &m.currency)?;
            if f.min.is_some_and(|x| m.minor < x) || f.max.is_some_and(|x| m.minor > x) {
                return Err(bad(f, "is out of range."));
            }
            serde_json::to_value(m)?
        }
        Boolean => Value::Bool(v.as_bool().ok_or_else(|| bad(f, "should be yes or no."))?),
        Date => Value::String(util::fmt_date(util::parse_date(
            &text(&v).ok_or_else(|| bad(f, "should be a date."))?,
        )?)),
        Datetime => match &v {
            Value::String(s) => json!(util::place(c, ws)?.moment(s, false).map_err(|e| Error {
                message: format!("\"{}\": {}", f.title, e.message),
                data: Some(json!({"field": f.key})),
                ..e
            })?),
            _ => json!(
                v.as_i64().ok_or_else(|| bad(f, "should be a date and time, such as 2026-12-17 10:30."))?
            ),
        },
        Select => {
            let s = text(&v).ok_or_else(|| bad(f, "should be one of the choices."))?;
            if (!f.options.is_empty() && !f.options.contains(&s)) || s.len() > 100 {
                return Err(bad(f, &format!("should be one of: {}.", f.options.join(", "))));
            }
            if s.is_empty() { Value::Null } else { Value::String(s) }
        }
        MultiSelect => {
            let items = v.as_array().ok_or_else(|| bad(f, "should be a list."))?;
            let mut out: Vec<String> = Vec::new();
            for i in items {
                let s = text(i).ok_or_else(|| bad(f, "should be a list of labels."))?;
                if (!f.options.is_empty() && !f.options.contains(&s)) || s.len() > 100 {
                    return Err(bad(f, &format!("can only hold: {}.", f.options.join(", "))));
                }
                if !s.is_empty() && !out.contains(&s) {
                    out.push(s);
                }
            }
            json!(out)
        }
        Email => {
            let s = text(&v).ok_or_else(|| bad(f, "should be an email address."))?.to_lowercase();
            let ok = s.split_once('@').is_some_and(|(a, d)| {
                !a.is_empty()
                    && d.contains('.')
                    && !d.starts_with('.')
                    && !d.ends_with('.')
                    && !d.contains('@')
            }) && !s.contains(char::is_whitespace)
                && s.len() <= 254;
            if !ok {
                return Err(bad(f, "is not an email address."));
            }
            Value::String(s)
        }
        Phone => Value::String(
            normal_phone(&text(&v).unwrap_or_default()).ok_or_else(|| bad(f, "is not a phone number."))?,
        ),
        Url => {
            let s = text(&v).ok_or_else(|| bad(f, "should be a link."))?;
            if !(s.starts_with("https://") || s.starts_with("http://"))
                || s.contains(char::is_whitespace)
                || s.len() > 2000
            {
                return Err(bad(f, "should be a link starting with https://."));
            }
            Value::String(s)
        }
        File => {
            Value::String(text(&v).filter(|s| !s.is_empty()).ok_or_else(|| bad(f, "should be a file id."))?)
        }
        Json => v,
        Relation => {
            let ids: Vec<String> = match (&v, f.cardinality) {
                (Value::String(s), _) => vec![s.clone()],
                (Value::Array(a), Cardinality::Many) => {
                    a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()
                }
                _ => return Err(bad(f, "should point at a record by its id.")),
            };
            // Money operations handle admission separately. Corrections and settlement of an
            // already issued document may still need its retained billing record.
            let visible = if managed == Managed::No { visible_sql("o") } else { "1".into() };
            let mut target = c.prepare_cached(&format!(
                "SELECT type FROM objects o WHERE id=? AND workspace_id=? AND merged_into IS NULL AND {visible}"
            ))?;
            for id in &ids {
                let t: Option<String> = target.query_row(params![id, ws], |r| r.get(0)).optional()?;
                match t {
                    None => return Err(bad(f, "points at a record that does not exist.")),
                    Some(t) if !f.to.is_empty() && !f.to.contains(&t) => {
                        return Err(bad(f, &format!("can only point at: {}.", f.to.join(", "))));
                    }
                    _ => {}
                }
            }
            match f.cardinality {
                Cardinality::One => Value::String(ids.into_iter().next().unwrap_or_default()),
                Cardinality::Many => {
                    let mut seen: Vec<String> = Vec::new();
                    for i in ids {
                        if !seen.contains(&i) {
                            seen.push(i);
                        }
                    }
                    json!(seen)
                }
            }
        }
        Computed => return Err(bad(f, "is worked out automatically.")),
    })
}

pub fn normal_phone(s: &str) -> Option<String> {
    let plus = s.trim_start().starts_with('+');
    let digits: String = s.chars().filter(char::is_ascii_digit).collect();
    if !(7..=15).contains(&digits.len()) || s.chars().any(|c| c.is_alphabetic()) {
        return None;
    }
    Some(if plus { format!("+{digits}") } else { digits })
}

fn title_of(t: &TypeDef, fields: &Fields) -> String {
    match fields.get(&t.title_field) {
        Some(Value::String(s)) if !s.is_empty() => s.clone(),
        Some(v) if !v.is_null() => v.to_string(),
        _ if t.managed => format!("Draft {}", t.title.to_lowercase()),
        _ => format!("Untitled {}", t.title.to_lowercase()),
    }
}
fn search_body(t: &TypeDef, fields: &Fields) -> String {
    let mut out = String::new();
    for f in t.live_fields() {
        let v = fields.get(&f.key);
        match (f.kind, v) {
            (
                FieldKind::Text
                | FieldKind::LongText
                | FieldKind::Email
                | FieldKind::Phone
                | FieldKind::Url
                | FieldKind::Select,
                Some(Value::String(s)),
            ) => {
                out.push_str(s);
                out.push(' ');
                if f.kind == FieldKind::Email {
                    out.push_str(&s.replace(['@', '.'], " "));
                    out.push(' ');
                }
            }
            (FieldKind::MultiSelect, Some(Value::Array(a))) => {
                for s in a.iter().filter_map(Value::as_str) {
                    out.push_str(s);
                    out.push(' ');
                }
            }
            _ => {}
        }
    }
    out
}
pub(crate) fn index(tx: &Tx, id: &str, title: &str, body: &str) -> Result<()> {
    let seq: i64 = tx.query_row("SELECT seq FROM objects WHERE id=?", [id], |r| r.get(0))?;
    tx.execute("DELETE FROM objects_fts WHERE rowid=?", [seq])?;
    tx.execute("INSERT INTO objects_fts(rowid,title,body) VALUES(?,?,?)", params![seq, title, body])?;
    Ok(())
}
/// Refresh links and the search index after a write that bypassed `create` and `patch`.
pub(crate) fn resync(tx: &Tx, ws: &str, t: &TypeDef, id: &str, fields: &Fields, title: &str) -> Result<()> {
    sync_links(tx, ws, t, id, fields, None)?;
    index(tx, id, title, &search_body(t, fields))
}
/// Index a record again from what is stored now.
pub(crate) fn reindex(tx: &Tx, ws: &str, id: &str) -> Result<()> {
    if forgotten(tx, ws, id)? {
        return unindex(tx, id);
    }
    let o = load(tx, ws, id)?;
    let t = crate::types::get(tx, ws, &o.type_)?;
    index(tx, id, &o.title, &search_body(&t, &o.fields))
}
pub(crate) fn unindex(tx: &Tx, id: &str) -> Result<()> {
    tx.execute("DELETE FROM objects_fts WHERE rowid=(SELECT seq FROM objects WHERE id=?)", [id])?;
    Ok(())
}

pub(crate) fn refuse_managed(t: &TypeDef, managed: Managed) -> Result<()> {
    if managed == Managed::Yes {
        return Ok(());
    }
    if let Some(owner) = &t.managed_by {
        let how = t
            .change_with
            .as_deref()
            .map_or_else(|| format!("Use the {owner} operations."), |op| format!("Use {op}."));
        return Err(Error::new(
            Code::NotAllowedNow,
            format!("{} are kept by {owner}, so they can only be changed there.", t.plural),
        )
        .recovery(how)
        .data(json!({"managed_by": owner, "change_with": t.change_with})));
    }
    if t.managed {
        return Err(Error::new(Code::NotAllowedNow, format!("{} are kept by Chausar's money tools so numbers and totals stay right.", t.plural))
            .recovery("Use the money operations, such as money.invoice_create, money.payment_record or money.invoice_void.")
            .data(json!({"managed_by": "money"})));
    }
    Ok(())
}

fn check_unique(tx: &Tx, ws: &str, t: &TypeDef, fields: &Fields, id: &str) -> Result<()> {
    for f in t.live_fields().filter(|f| f.unique) {
        let Some(v) = fields.get(&f.key).filter(|v| !v.is_null()) else { continue };
        let path = types::json_path(&f.key, None);
        let dup: Option<String> = tx
            .query_row(
                &format!("SELECT id FROM objects o WHERE workspace_id=? AND type=? AND json_extract(fields,{path})=json_extract(?, '$') AND id<>? AND merged_into IS NULL AND archived_at IS NULL AND {} LIMIT 1", visible_sql("o")),
                params![ws, t.name, v.to_string(), id],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(d) = dup {
            return Err(Error::conflict(format!(
                "Another {} already has this {}.",
                t.title.to_lowercase(),
                f.title.to_lowercase()
            ))
            .data(json!({"field": f.key, "existing_id": d})));
        }
    }
    Ok(())
}

/// Keep the links table equal to the relation fields.
fn sync_links(
    tx: &Tx,
    ws: &str,
    t: &TypeDef,
    id: &str,
    fields: &Fields,
    only: Option<&[String]>,
) -> Result<()> {
    for f in t.live_fields().filter(|f| f.kind == FieldKind::Relation) {
        if only.is_some_and(|o| !o.contains(&f.key)) {
            continue;
        }
        tx.execute("DELETE FROM object_links WHERE from_id=? AND rel=?", params![id, f.key])?;
        let ids: Vec<String> = match fields.get(&f.key) {
            Some(Value::String(s)) => vec![s.clone()],
            Some(Value::Array(a)) => a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect(),
            _ => vec![],
        };
        for to in ids {
            tx.execute(
                "INSERT OR IGNORE INTO object_links(workspace_id,from_id,rel,to_id,created_at) VALUES(?,?,?,?,?)",
                params![ws, id, f.key, to, tx.now],
            )?;
        }
    }
    Ok(())
}

pub(crate) fn record(
    tx: &Tx,
    ws: &str,
    id: &str,
    version: u32,
    kind: &str,
    changes: Value,
    src: &Source,
) -> Result<()> {
    tx.prepare_cached("INSERT INTO object_changes(object_id,workspace_id,version,kind,changes,source,actor,at) VALUES(?,?,?,?,?,?,?,?)")?
        .execute(params![id, ws, version, kind, changes.to_string(), src.source, tx.actor(), tx.now])?;
    Ok(())
}
fn stamp(lineage: &mut Map<String, Value>, keys: &[String], src: &Source, tx: &Tx) {
    for k in keys {
        lineage.insert(k.clone(), json!({"source": src.source, "actor": tx.actor(), "at": tx.now}));
    }
}

pub struct NewObject {
    pub type_: String,
    pub fields: Fields,
    pub links: Vec<(String, String)>,
    pub origin: Option<String>,
    pub state: Option<String>,
}

pub fn create(tx: &Tx, ws: &str, n: NewObject, src: &Source, managed: Managed) -> Result<Object> {
    let t = types::get(tx, ws, &n.type_)?;
    let (fields, state) = checked_create(tx, ws, &t, n.fields, n.state, managed)?;
    let id = new_id(&t.name.chars().take(4).collect::<String>());
    check_unique(tx, ws, &t, &fields, &id)?;
    let title = title_of(&t, &fields);
    let keys: Vec<String> = fields.keys().cloned().collect();
    let mut lineage = Map::new();
    stamp(&mut lineage, &keys, src, tx);
    tx.execute(
        &format!("INSERT INTO objects({COLS}) VALUES(?,?,?,?,?,?,1,?,?,NULL,NULL,?,?)"),
        params![
            id,
            ws,
            t.name,
            title,
            Value::Object(fields.clone()).to_string(),
            state,
            n.origin,
            Value::Object(lineage).to_string(),
            tx.now,
            tx.now
        ],
    )?;
    sync_links(tx, ws, &t, &id, &fields, None)?;
    for (rel, to) in n.links {
        link(tx, ws, &id, &rel, &to, src)?;
    }
    index(tx, &id, &title, &search_body(&t, &fields))?;
    record(tx, ws, &id, 1, "created", Value::Object(fields.clone()), src)?;
    crate::whose::note(tx, ws, &id, crate::whose::How::First)?;
    tx.emit(NewEvent::new(
        ws,
        "objects",
        "created",
        &id,
        with_batch(json!({"type": t.name, "fields": keys, "state": state, "source": src.source}), src),
    ))?;
    load(tx, ws, &id)
}

/// The values and starting stage a create would save, including type defaults.
pub(crate) fn checked_create(
    c: &Connection,
    ws: &str,
    t: &TypeDef,
    input: Fields,
    state: Option<String>,
    managed: Managed,
) -> Result<(Fields, Option<String>)> {
    refuse_managed(t, managed)?;
    let mut fields = Fields::new();
    for (k, v) in input {
        let f = t.field(&k).ok_or_else(|| unknown_field(t, &k))?;
        let v = validate_value(c, ws, f, v, managed)?;
        if !v.is_null() {
            fields.insert(k, v);
        }
    }
    for f in t.live_fields() {
        if !fields.contains_key(&f.key)
            && let Some(d) = &f.default
        {
            fields.insert(f.key.clone(), validate_value(c, ws, f, d.clone(), managed)?);
        }
        if f.required && fields.get(&f.key).is_none_or(Value::is_null) {
            return Err(bad(f, "is needed.").recovery(format!("Fill in {}.", f.title)));
        }
    }
    let state = match (&t.states, state) {
        (Some(m), Some(s)) if managed == Managed::Yes || m.states.iter().any(|x| x.name == s) => Some(s),
        (Some(_), Some(s)) => {
            return Err(Error::invalid(format!("\"{s}\" is not a state of {}.", t.plural.to_lowercase())));
        }
        (Some(m), None) => m.initial().map(str::to_string),
        (None, _) => None,
    };
    Ok((fields, state))
}

pub(crate) fn unknown_field(t: &TypeDef, k: &str) -> Error {
    Error::invalid(format!("{} have no field called \"{k}\".", t.plural))
        .recovery(format!(
            "Fields are: {}.",
            t.live_fields()
                .filter(|f| f.kind != FieldKind::Computed)
                .map(|f| f.key.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ))
        .data(json!({"field": k}))
}

/// Validate and normalise a patch before either showing or applying it.
pub(crate) fn checked_patch(
    c: &Connection,
    ws: &str,
    t: &TypeDef,
    changes: &Fields,
    managed: Managed,
) -> Result<Fields> {
    changes
        .iter()
        .map(|(k, v)| {
            let f = t.field(k).ok_or_else(|| unknown_field(t, k))?;
            let v = validate_value(c, ws, f, v.clone(), managed)?;
            if f.required && v.is_null() {
                return Err(bad(f, "is needed and cannot be cleared."));
            }
            Ok((k.clone(), v))
        })
        .collect()
}

/// A version mismatch lets the caller reopen the record at its current version.
pub fn check_version(current: u32, expected: u32) -> Result<()> {
    if current == expected {
        return Ok(());
    }
    Err(Error::conflict("This record changed since you opened it.")
        .recovery("Open it again to see the latest values, then make your change.")
        .data(json!({"version": current})))
}

/// Change some fields. `version` is the one the caller saw; a different saved version is a conflict.
pub fn patch(
    tx: &Tx,
    ws: &str,
    id: &str,
    changes: Fields,
    version: Option<u32>,
    src: &Source,
    managed: Managed,
) -> Result<Object> {
    patch_record(tx, ws, id, changes, version, src, managed, false)
}

// Keep the event marker separate from source text, which generic updates may supply.
#[allow(clippy::too_many_arguments)]
pub(crate) fn patch_record(
    tx: &Tx,
    ws: &str,
    id: &str,
    changes: Fields,
    version: Option<u32>,
    src: &Source,
    managed: Managed,
    page_field: bool,
) -> Result<Object> {
    let old = load_visible(tx, ws, id)?;
    let t = types::get(tx, ws, &old.type_)?;
    refuse_managed(&t, managed)?;
    if old.merged_into.is_some() {
        return Err(Error::new(Code::NotAllowedNow, "This record was merged into another one.")
            .data(json!({"into": old.merged_into})));
    }
    if let Some(version) = version {
        check_version(old.version, version)?;
    }
    let mut fields = old.fields.clone();
    let mut diff = Map::new();
    let mut changed: Vec<String> = Vec::new();
    for (k, v) in checked_patch(tx, ws, &t, &changes, managed)? {
        let before = fields.get(&k).cloned().unwrap_or(Value::Null);
        if before == v {
            continue;
        }
        diff.insert(k.clone(), json!({"from": before, "to": v}));
        if v.is_null() {
            fields.remove(&k);
        } else {
            fields.insert(k.clone(), v);
        }
        changed.push(k);
    }
    if changed.is_empty() {
        return Ok(old);
    }
    check_unique(tx, ws, &t, &fields, id)?;
    let title = title_of(&t, &fields);
    let next = old.version + 1;
    let mut lineage = lineage_of(tx, id)?;
    stamp(&mut lineage, &changed, src, tx);
    tx.execute(
        "UPDATE objects SET fields=?, title=?, version=?, lineage=?, updated_at=? WHERE id=?",
        params![
            Value::Object(fields.clone()).to_string(),
            title,
            next,
            Value::Object(lineage).to_string(),
            tx.now,
            id
        ],
    )?;
    sync_links(tx, ws, &t, id, &fields, Some(&changed))?;
    index(tx, id, &title, &search_body(&t, &fields))?;
    record(tx, ws, id, next, "updated", Value::Object(diff), src)?;
    crate::whose::note(tx, ws, id, crate::whose::How::First)?;
    let mut data = with_batch(json!({"type": t.name, "changed": changed, "source": src.source}), src);
    if page_field {
        data["page_field"] = Value::Bool(true);
    }
    tx.emit(NewEvent::new(ws, "objects", "updated", id, data))?;
    load(tx, ws, id)
}

/// Move a data-machine object through its lifecycle.
pub fn move_state(
    c: &chausar_kernel::Ctx,
    tx: &Tx,
    ws: &str,
    id: &str,
    event: &str,
    reason: Option<&str>,
    version: Option<u32>,
) -> Result<Object> {
    let o = load_visible(tx, ws, id)?;
    if let Some(version) = version {
        check_version(o.version, version)?;
    }
    let t = types::get(tx, ws, &o.type_)?;
    refuse_managed(&t, Managed::No)?;
    let m = t.states.as_ref().ok_or_else(|| Error::invalid(format!("{} have no stages.", t.plural)))?;
    let from = o.state.clone().unwrap_or_default();
    let to = m.next(&from, event).ok_or_else(|| {
        let can: Vec<String> =
            m.transitions.iter().filter(|x| x.from == from).map(|x| x.event.clone()).collect();
        Error::new(Code::NotAllowedNow, format!("That is not possible while it is {from}.")).recovery(
            if can.is_empty() {
                "This is final.".into()
            } else {
                format!("Possible next: {}.", can.join(", "))
            },
        )
    })?;
    let updates = c.k.check_record_stage(
        tx,
        ws,
        &chausar_kernel::RecordStage {
            actor: &c.actor,
            type_: &o.type_,
            fields: &o.fields,
            event: Some(event),
            reason,
            to,
        },
    )?;
    let o = if updates.is_empty() {
        o
    } else {
        patch(tx, ws, id, updates, Some(o.version), &Source::default(), Managed::No)?
    };
    set_state(tx, ws, &o, &t, &from, event, to, reason)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn set_state(
    tx: &Tx,
    ws: &str,
    o: &Object,
    t: &TypeDef,
    from: &str,
    event: &str,
    to: &str,
    reason: Option<&str>,
) -> Result<Object> {
    let next = o.version + 1;
    tx.execute(
        "UPDATE objects SET state=?, version=?, updated_at=? WHERE id=?",
        params![to, next, tx.now, o.id],
    )?;
    tx.execute(
        "INSERT INTO transitions(machine,entity_id,workspace_id,from_state,event,to_state,reason,actor,at) VALUES(?,?,?,?,?,?,?,?,?)",
        params![format!("object:{}", t.name), o.id, ws, from, event, to, reason, tx.actor(), tx.now],
    )?;
    record(
        tx,
        ws,
        &o.id,
        next,
        "state",
        json!({"from": from, "event": event, "to": to, "reason": reason}),
        &Source::default(),
    )?;
    tx.emit(NewEvent::new(
        ws,
        "objects",
        "state",
        &o.id,
        json!({"type": t.name, "from": from, "event": event, "to": to}),
    ))?;
    load(tx, ws, &o.id)
}

/// After a Rust machine moved a managed document (`tx.advance`), keep its version and history in step.
pub(crate) fn note_advance(tx: &Tx, ws: &str, id: &str, from: &str, event: &str, to: &str) -> Result<()> {
    tx.execute("UPDATE objects SET version=version+1 WHERE id=?", [id])?;
    let v: u32 = tx.query_row("SELECT version FROM objects WHERE id=?", [id], |r| r.get(0))?;
    record(tx, ws, id, v, "state", json!({"from": from, "event": event, "to": to}), &Source::default())
}

pub fn link(tx: &Tx, ws: &str, from: &str, rel: &str, to: &str, src: &Source) -> Result<()> {
    if !types::valid_key(rel) {
        return Err(Error::invalid("Name the link with lower case letters and underscores."));
    }
    let a = load_visible(tx, ws, from)?;
    let b = load_visible(tx, ws, to)?;
    let t = types::get(tx, ws, &a.type_)?;
    if let Some(f) = t.field(rel) {
        if f.kind != FieldKind::Relation {
            return Err(Error::invalid(format!("\"{}\" is not a link.", f.title)));
        }
        refuse_managed(&t, Managed::No)?;
        let v = match f.cardinality {
            Cardinality::One => json!(b.id),
            Cardinality::Many => {
                let mut ids: Vec<Value> =
                    a.fields.get(rel).and_then(Value::as_array).cloned().unwrap_or_default();
                if !ids.contains(&json!(b.id)) {
                    ids.push(json!(b.id));
                }
                Value::Array(ids)
            }
        };
        patch(tx, ws, from, Map::from_iter([(rel.to_string(), v)]), None, src, Managed::No)?;
    } else {
        tx.execute(
            "INSERT OR IGNORE INTO object_links(workspace_id,from_id,rel,to_id,created_at) VALUES(?,?,?,?,?)",
            params![ws, from, rel, to, tx.now],
        )?;
        record(tx, ws, from, a.version, "linked", json!({"rel": rel, "to": to}), src)?;
    }
    tx.emit(NewEvent::new(
        ws,
        "objects",
        "linked",
        from,
        json!({"type": a.type_, "rel": rel, "to": to, "to_type": b.type_}),
    ))?;
    Ok(())
}

pub fn unlink(tx: &Tx, ws: &str, from: &str, rel: &str, to: &str) -> Result<()> {
    let a = load_visible(tx, ws, from)?;
    check_not_forgotten(tx, ws, to)?;
    let t = types::get(tx, ws, &a.type_)?;
    if let Some(f) = t.field(rel).filter(|f| f.kind == FieldKind::Relation) {
        let v = match f.cardinality {
            Cardinality::One if a.fields.get(rel) == Some(&json!(to)) => Value::Null,
            Cardinality::One => return Ok(()),
            Cardinality::Many => Value::Array(
                a.fields
                    .get(rel)
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|x| x != &json!(to))
                    .collect(),
            ),
        };
        if f.required && v.is_null() {
            return Err(bad(f, "is needed, so point it somewhere else instead."));
        }
        patch(tx, ws, from, Map::from_iter([(rel.to_string(), v)]), None, &Source::default(), Managed::No)?;
    } else {
        tx.execute("DELETE FROM object_links WHERE from_id=? AND rel=? AND to_id=?", params![from, rel, to])?;
        record(tx, ws, from, a.version, "unlinked", json!({"rel": rel, "to": to}), &Source::default())?;
    }
    tx.emit(NewEvent::new(ws, "objects", "unlinked", from, json!({"type": a.type_, "rel": rel, "to": to})))?;
    Ok(())
}

pub fn archive(tx: &Tx, ws: &str, id: &str, restore: bool, managed: Managed) -> Result<Object> {
    let o = load_visible(tx, ws, id)?;
    let t = types::get(tx, ws, &o.type_)?;
    refuse_managed(&t, managed)?;
    if restore && o.merged_into.is_some() {
        return Err(Error::new(Code::NotAllowedNow, "This record was merged into another one. Undo the merge to bring it back with everything the merge moved.")
            .recovery("Use Undo merge (objects.unmerge).")
            .data(json!({"into": o.merged_into})));
    }
    if o.archived != restore {
        return Ok(o);
    }
    let next = o.version + 1;
    let at: Option<Ms> = if restore { None } else { Some(tx.now) };
    tx.execute(
        "UPDATE objects SET archived_at=?, version=?, updated_at=? WHERE id=?",
        params![at, next, tx.now, id],
    )?;
    let kind = if restore { "restored" } else { "archived" };
    record(tx, ws, id, next, kind, json!({}), &Source::default())?;
    tx.emit(NewEvent::new(ws, "objects", kind, id, json!({"type": o.type_})))?;
    load(tx, ws, id)
}

/// Merge duplicates into one (`merge::merge`): it keeps a journal so the merge can be undone.
pub fn merge(tx: &Tx, ws: &str, into: &str, from: &[String]) -> Result<Object> {
    crate::merge::merge(tx, ws, into, from)
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Change {
    pub version: u32,
    /// `created`, `updated`, `state`, `linked`, `unlinked`, `archived`, `restored` or `merged`.
    pub kind: String,
    pub changes: Value,
    pub source: Option<String>,
    pub actor: String,
    pub at: Ms,
}
pub fn history(c: &Connection, ws: &str, id: &str) -> Result<Vec<Change>> {
    load_visible(c, ws, id)?;
    let mut q = c.prepare_cached("SELECT version, kind, changes, source, actor, at FROM object_changes WHERE object_id=? AND kind<>'whose' ORDER BY id DESC")?;
    let rows = q.query_map([id], |r| {
        Ok(Change {
            version: r.get(0)?,
            kind: r.get(1)?,
            changes: chausar_kernel::json_col(r, "changes")?,
            source: r.get(3)?,
            actor: r.get(4)?,
            at: r.get(5)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// How many objects hold a value the new field definition would refuse.
pub fn incompatible(c: &Connection, ws: &str, type_: &str, f: &FieldDef) -> Result<usize> {
    let path = types::json_path(&f.key, None);
    let mut q = c.prepare(&format!("SELECT 0, fields -> {path} FROM objects o WHERE workspace_id=? AND type=? AND json_type(fields, {path}) IS NOT NULL AND {}", visible_sql("o")))?;
    let vals: Vec<Option<String>> =
        q.query_map(params![ws, type_], |r| r.get(1))?.collect::<rusqlite::Result<_>>()?;
    let mut bad = 0;
    for v in vals.into_iter().flatten() {
        let v: Value = serde_json::from_str(&v).unwrap_or(Value::String(v));
        if f.kind == FieldKind::Computed || validate(c, ws, f, v).is_err() {
            bad += 1;
        }
    }
    Ok(bad)
}

/// Give every existing object of a type a value for a newly required field.
pub fn backfill(tx: &Tx, ws: &str, t: &TypeDef, key: &str, value: &Value) -> Result<()> {
    let f = t.field(key).ok_or_else(|| Error::internal("backfill of unknown field"))?;
    let v = validate(tx, ws, f, value.clone())?;
    let path = types::json_path(key, None);
    let mut q = tx.prepare(&format!(
        "SELECT id FROM objects o WHERE workspace_id=? AND type=? AND json_extract(fields,{path}) IS NULL AND {}",
        visible_sql("o"),
    ))?;
    let ids: Vec<String> =
        q.query_map(params![ws, t.name], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    let src = Source { source: Some(format!("type_change:{}:v{}", t.name, t.version)) };
    for id in ids {
        let mut o = load(tx, ws, &id)?;
        o.fields.insert(key.into(), v.clone());
        tx.execute(
            "UPDATE objects SET fields=?, version=version+1, updated_at=? WHERE id=?",
            params![Value::Object(o.fields).to_string(), tx.now, id],
        )?;
        record(tx, ws, &id, o.version + 1, "updated", json!({key: {"from": null, "to": v}}), &src)?;
        crate::whose::note(tx, ws, &id, crate::whose::How::First)?;
    }
    Ok(())
}

// ---- computed properties ----

#[derive(Debug, Clone, PartialEq)]
pub enum Val {
    Null,
    Int(i64),
    Num(f64),
    Money(Money),
    Text(String),
}
impl Val {
    fn from_json(v: Option<&Value>) -> Val {
        match v {
            None | Some(Value::Null) => Val::Null,
            Some(Value::Number(n)) => {
                n.as_i64().map_or_else(|| Val::Num(n.as_f64().unwrap_or(0.0)), Val::Int)
            }
            Some(Value::String(s)) => Val::Text(s.clone()),
            Some(Value::Bool(b)) => Val::Int(i64::from(*b)),
            Some(o @ Value::Object(_)) => {
                serde_json::from_value::<Money>(o.clone()).map_or(Val::Null, Val::Money)
            }
            Some(Value::Array(a)) => Val::Int(a.len() as i64),
        }
    }
    pub fn into_json(self) -> Value {
        match self {
            Val::Null => Value::Null,
            Val::Int(i) => json!(i),
            Val::Num(n) => json!(n),
            Val::Money(m) => serde_json::to_value(m).unwrap_or(Value::Null),
            Val::Text(s) => json!(s),
        }
    }
    fn text(&self) -> String {
        match self {
            Val::Null => String::new(),
            Val::Int(i) => i.to_string(),
            Val::Num(n) => n.to_string(),
            Val::Money(m) => m.display(),
            Val::Text(s) => s.clone(),
        }
    }
}

fn arith(op: char, a: Val, b: Val) -> Val {
    use Val::*;
    match (a, b) {
        (Null, _) | (_, Null) => Null,
        (Money(x), Money(y)) => match op {
            '+' => x.add(&y).map_or(Null, Money),
            '-' => x.sub(&y).map_or(Null, Money),
            _ => Null,
        },
        (Money(x), Int(n)) => match op {
            '*' => x.times(n).map_or(Null, Money),
            '/' if n != 0 => chausar_kernel::money::div_round(x.minor as i128, n as i128)
                .ok()
                .and_then(|m| chausar_kernel::Money::new(m, &x.currency).ok())
                .map_or(Null, Money),
            _ => Null,
        },
        (Int(x), Int(y)) => match op {
            '+' => x.checked_add(y).map_or(Null, Int),
            '-' => x.checked_sub(y).map_or(Null, Int),
            '*' => x.checked_mul(y).map_or(Null, Int),
            '/' if y != 0 => chausar_kernel::money::div_round(x as i128, y as i128).map_or(Null, Int),
            _ => Null,
        },
        (x, y) => {
            let f = |v: Val| match v {
                Int(i) => Some(i as f64),
                Num(n) => Some(n),
                _ => None,
            };
            match (f(x), f(y)) {
                (Some(x), Some(y)) => match op {
                    '+' => Num(x + y),
                    '-' => Num(x - y),
                    '*' => Num(x * y),
                    '/' if y != 0.0 => Num(x / y),
                    _ => Null,
                },
                _ => Null,
            }
        }
    }
}

pub fn eval(e: &Expr, fields: &Fields, today: NaiveDate) -> Val {
    let fold = |xs: &[Expr], op: char| {
        let mut it = xs.iter().map(|x| eval(x, fields, today));
        let first = it.next().unwrap_or(Val::Null);
        it.fold(first, |a, b| arith(op, a, b))
    };
    let day = |x: &Expr| match eval(x, fields, today) {
        Val::Text(s) => util::parse_date(&s).ok(),
        Val::Int(ms) => chrono::DateTime::from_timestamp_millis(ms).map(|d| d.date_naive()),
        _ => None,
    };
    match e {
        Expr::Field(k) => Val::from_json(fields.get(k)),
        Expr::Value(v) => Val::from_json(Some(v)),
        Expr::Add(xs) => fold(xs, '+'),
        Expr::Sub(xs) => fold(xs, '-'),
        Expr::Mul(xs) => fold(xs, '*'),
        Expr::Div(xs) => fold(xs, '/'),
        Expr::DaysSince(x) => day(x).map_or(Val::Null, |d| Val::Int((today - d).num_days())),
        Expr::DaysUntil(x) => day(x).map_or(Val::Null, |d| Val::Int((d - today).num_days())),
        Expr::Concat(xs) => Val::Text(xs.iter().map(|x| eval(x, fields, today).text()).collect()),
        Expr::Coalesce(xs) => xs
            .iter()
            .map(|x| eval(x, fields, today))
            .find(|v| !matches!(v, Val::Null) && !matches!(v, Val::Text(s) if s.is_empty()))
            .unwrap_or(Val::Null),
    }
}
