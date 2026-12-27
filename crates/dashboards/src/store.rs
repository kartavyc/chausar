//! Saved dashboards, their versions, snapshots, comments and alerts.

use crate::doc::Doc;
use chausar_kernel::{Code, Error, Ms, NewEvent, Result, Tx, new_id};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Dashboard {
    pub id: String,
    pub title: String,
    pub pages: Vec<crate::doc::Page>,
    pub version: u32,
    /// `owner` when the owner has taken it over: agents can no longer change it.
    pub held_by: Option<String>,
    /// `daily` or `weekly` snapshots, if any.
    pub schedule: Option<String>,
    pub published: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub protected_until: Option<Ms>,
    pub created_by: String,
    pub created_at: Ms,
    pub updated_at: Ms,
}

const COLS: &str = "id, title, doc, version, held_by, schedule, created_by, created_at, updated_at, \
  EXISTS(SELECT 1 FROM dashboard_shares s WHERE s.dashboard_id=dashboards.id AND s.revoked_at IS NULL AND (s.expires_at IS NULL OR s.expires_at>?1)), \
  (SELECT max(s.expires_at) FROM dashboard_shares s WHERE s.dashboard_id=dashboards.id AND s.revoked_at IS NULL AND s.expires_at>?1)";
fn row(r: &rusqlite::Row) -> rusqlite::Result<Dashboard> {
    let mut doc: Doc = serde_json::from_str(&r.get::<_, String>(2)?).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(2, rusqlite::types::Type::Text, Box::new(e))
    })?;
    crate::doc::page_ids(&mut doc.pages);
    Ok(Dashboard {
        id: r.get(0)?,
        title: r.get(1)?,
        pages: doc.pages,
        version: r.get(3)?,
        held_by: r.get(4)?,
        schedule: r.get(5)?,
        created_by: r.get(6)?,
        created_at: r.get(7)?,
        updated_at: r.get(8)?,
        published: r.get(9)?,
        protected_until: r.get(10)?,
    })
}

pub fn get(c: &Connection, now: Ms, ws: &str, id: &str) -> Result<Dashboard> {
    c.query_row(
        &format!("SELECT {COLS} FROM dashboards WHERE workspace_id=? AND id=? AND archived_at IS NULL"),
        params![now, ws, id],
        row,
    )
    .optional()?
    .ok_or_else(|| Error::not_found("dashboard", id))
}
/// Bind to the exact document version and page. The page's figures stay live.
pub(super) fn shareable(c: &Connection, ws: &str, id: &str, page: &str, version: u32) -> Result<bool> {
    let body: Option<String> = c
        .query_row(
            "SELECT doc FROM dashboards WHERE workspace_id=? AND id=? AND version=? AND archived_at IS NULL",
            params![ws, id, version],
            |row| row.get(0),
        )
        .optional()?;
    let Some(body) = body else { return Ok(false) };
    let mut doc: Doc = serde_json::from_str(&body)?;
    crate::doc::page_ids(&mut doc.pages);
    Ok(doc.pages.iter().any(|p| p.id == page))
}

pub fn list(c: &Connection, now: Ms, ws: &str) -> Result<Vec<Dashboard>> {
    let mut q = c.prepare(&format!(
        "SELECT {COLS} FROM dashboards WHERE workspace_id=? AND archived_at IS NULL ORDER BY updated_at DESC"
    ))?;
    Ok(q.query_map(params![now, ws], row)?.collect::<rusqlite::Result<_>>()?)
}

pub fn is_agent(actor: &str) -> bool {
    actor.starts_with("agent:") || actor.starts_with("workflow:")
}

/// Save a checked document. Agents cannot change a dashboard the owner has taken over.
pub fn save(
    tx: &Tx,
    ws: &str,
    id: Option<&str>,
    doc: &Doc,
    version: Option<u32>,
    note: Option<&str>,
) -> Result<Dashboard> {
    let pages = if let Some(id) = id { Some(get(tx, tx.now, ws, id)?) } else { None };
    let mut checked = doc.clone();
    crate::reports::preserve(
        &mut checked.pages,
        pages.as_ref().map_or(&[], |d| d.pages.as_slice()),
        version.is_some(),
    )?;
    persist(tx, ws, id, &checked, version, note)
}

/// Only for a checked report edit or the owner restoring a stored version.
/// The version check in persist holds even after a lengthy preview.
pub(super) fn save_report(
    tx: &Tx,
    ws: &str,
    id: &str,
    doc: &Doc,
    version: u32,
    note: &str,
) -> Result<Dashboard> {
    persist(tx, ws, Some(id), doc, Some(version), Some(note))
}

fn persist(
    tx: &Tx,
    ws: &str,
    id: Option<&str>,
    doc: &Doc,
    version: Option<u32>,
    note: Option<&str>,
) -> Result<Dashboard> {
    let actor = tx.actor().to_string();
    let body = serde_json::to_string(doc)?;
    let id = match id {
        None => {
            let id = new_id("dsh");
            tx.execute(
                "INSERT INTO dashboards(id, workspace_id, title, doc, version, held_by, created_by, created_at, updated_at) VALUES(?,?,?,?,1,NULL,?,?,?)",
                params![id, ws, doc.title, body, actor, tx.now, tx.now],
            )?;
            id
        }
        Some(id) => {
            let cur = get(tx, tx.now, ws, id)?;
            if let Some(v) = version
                && v != cur.version
            {
                return Err(Error::conflict("Someone changed this dashboard since you opened it.")
                    .data(json!({"version": cur.version})));
            }
            if cur.held_by.as_deref() == Some("owner") && is_agent(&actor) {
                return Err(Error::new(Code::NotAllowedNow, "The owner has taken over this dashboard.")
                    .recovery("Suggest the change in a comment instead, or ask the owner to hand it back."));
            }
            tx.execute(
                "UPDATE dashboards SET title=?, doc=?, version=version+1, updated_at=? WHERE id=?",
                params![doc.title, body, tx.now, id],
            )?;
            id.to_string()
        }
    };
    let v: u32 = tx.query_row("SELECT version FROM dashboards WHERE id=?", [&id], |r| r.get(0))?;
    tx.execute(
        "INSERT INTO dashboard_versions(dashboard_id, version, doc, actor, note, at) VALUES(?,?,?,?,?,?)",
        params![id, v, body, actor, note, tx.now],
    )?;
    tx.emit(NewEvent::new(
        ws,
        "dashboards",
        if v == 1 { "created" } else { "updated" },
        &id,
        json!({"version": v, "by": actor}),
    ))?;
    get(tx, tx.now, ws, &id)
}

pub fn hold(tx: &Tx, ws: &str, id: &str, take: bool) -> Result<Dashboard> {
    get(tx, tx.now, ws, id)?;
    if is_agent(tx.actor()) {
        return Err(Error::new(Code::Denied, "Only the owner can take over or hand back a dashboard."));
    }
    tx.execute(
        "UPDATE dashboards SET held_by=?, updated_at=? WHERE id=?",
        params![take.then_some("owner"), tx.now, id],
    )?;
    get(tx, tx.now, ws, id)
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Version {
    pub version: u32,
    pub actor: String,
    pub note: Option<String>,
    pub at: Ms,
    pub title: String,
}
pub fn versions(c: &Connection, now: Ms, ws: &str, id: &str) -> Result<Vec<Version>> {
    get(c, now, ws, id)?;
    let mut q = c.prepare("SELECT version, actor, note, at, json_extract(doc,'$.title') FROM dashboard_versions WHERE dashboard_id=? ORDER BY version DESC")?;
    Ok(q.query_map([id], |r| {
        Ok(Version { version: r.get(0)?, actor: r.get(1)?, note: r.get(2)?, at: r.get(3)?, title: r.get(4)? })
    })?
    .collect::<rusqlite::Result<_>>()?)
}
pub fn version_doc(c: &Connection, ws: &str, id: &str, v: u32) -> Result<Doc> {
    let s: String = c
        .query_row(
            "SELECT v.doc FROM dashboard_versions v JOIN dashboards d ON d.id=v.dashboard_id
             WHERE d.workspace_id=? AND d.archived_at IS NULL AND v.dashboard_id=? AND v.version=?",
            params![ws, id, v],
            |r| r.get(0),
        )
        .optional()?
        .ok_or_else(|| Error::not_found("dashboard version", &v.to_string()))?;
    Ok(serde_json::from_str(&s)?)
}

pub fn archive(tx: &Tx, ws: &str, id: &str) -> Result<()> {
    let d = get(tx, tx.now, ws, id)?;
    if tx.actor() != "owner" && d.pages.iter().any(crate::reports::is_report) {
        return Err(Error::new(Code::Denied, "Only the owner can remove a dashboard with reports."));
    }
    tx.execute("UPDATE dashboards SET archived_at=?, updated_at=? WHERE id=?", params![tx.now, tx.now, id])?;
    tx.execute(
        "UPDATE dashboard_shares SET revoked_at=? WHERE dashboard_id=? AND revoked_at IS NULL",
        params![tx.now, id],
    )?;
    Ok(())
}

pub fn set_schedule(tx: &Tx, ws: &str, id: &str, schedule: Option<&str>, next: Option<Ms>) -> Result<()> {
    get(tx, tx.now, ws, id)?;
    if let Some(s) = schedule
        && !matches!(s, "daily" | "weekly")
    {
        return Err(Error::invalid("Snapshots can be daily or weekly."));
    }
    tx.execute(
        "UPDATE dashboards SET schedule=?, next_snapshot_at=? WHERE id=?",
        params![schedule, next, id],
    )?;
    Ok(())
}

// ---------- snapshots ----------

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Snapshot {
    pub id: String,
    pub dashboard_id: String,
    pub version: u32,
    /// Widget id to its data, or to `{error}`.
    pub data: Value,
    pub at: Ms,
}
pub fn snapshot_save(tx: &Tx, ws: &str, d: &Dashboard, data: &Value) -> Result<Snapshot> {
    let id = new_id("snp");
    tx.execute(
        "INSERT INTO dashboard_snapshots(id, dashboard_id, workspace_id, version, data, at) VALUES(?,?,?,?,?,?)",
        params![id, d.id, ws, d.version, data.to_string(), tx.now],
    )?;
    Ok(Snapshot { id, dashboard_id: d.id.clone(), version: d.version, data: data.clone(), at: tx.now })
}
pub fn snapshots(c: &Connection, ws: &str, id: &str, limit: usize) -> Result<Vec<Snapshot>> {
    let mut q = c.prepare("SELECT id, dashboard_id, version, data, at FROM dashboard_snapshots WHERE workspace_id=? AND dashboard_id=? ORDER BY at DESC LIMIT ?")?;
    Ok(q.query_map(params![ws, id, limit.clamp(1, 400) as i64], |r| {
        Ok(Snapshot {
            id: r.get(0)?,
            dashboard_id: r.get(1)?,
            version: r.get(2)?,
            data: serde_json::from_str(&r.get::<_, String>(3)?).unwrap_or(Value::Null),
            at: r.get(4)?,
        })
    })?
    .collect::<rusqlite::Result<_>>()?)
}

// ---------- comments ----------

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Comment {
    pub id: String,
    pub widget_id: Option<String>,
    pub text: String,
    pub actor: String,
    pub at: Ms,
}
pub fn comment(tx: &Tx, ws: &str, id: &str, widget: Option<&str>, text: &str) -> Result<Comment> {
    get(tx, tx.now, ws, id)?;
    let text = text.trim();
    if text.is_empty() || text.len() > 4000 {
        return Err(Error::invalid("Write a comment of up to 4,000 characters."));
    }
    let c = Comment {
        id: new_id("cmt"),
        widget_id: widget.map(str::to_string),
        text: text.into(),
        actor: tx.actor().to_string(),
        at: tx.now,
    };
    tx.execute(
        "INSERT INTO dashboard_comments(id, dashboard_id, workspace_id, widget_id, text, actor, at) VALUES(?,?,?,?,?,?,?)",
        params![c.id, id, ws, c.widget_id, c.text, c.actor, c.at],
    )?;
    tx.emit(NewEvent::new(
        ws,
        "dashboards",
        "commented",
        id,
        json!({"comment": c.id, "widget": c.widget_id}),
    ))?;
    Ok(c)
}
pub fn comments(c: &Connection, ws: &str, id: &str) -> Result<Vec<Comment>> {
    let mut q = c.prepare("SELECT id, widget_id, text, actor, at FROM dashboard_comments WHERE workspace_id=? AND dashboard_id=? ORDER BY at")?;
    Ok(q.query_map(params![ws, id], |r| {
        Ok(Comment { id: r.get(0)?, widget_id: r.get(1)?, text: r.get(2)?, actor: r.get(3)?, at: r.get(4)? })
    })?
    .collect::<rusqlite::Result<_>>()?)
}

// ---------- alerts ----------

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Alert {
    #[serde(default)]
    pub id: String,
    pub widget_id: String,
    pub title: String,
    /// Name of the metric, or `total` (the default).
    #[serde(default)]
    pub measure: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<crate::watch::AlertTarget>,
    /// `gt gte lt lte eq`.
    pub op: String,
    /// Whole number; minor units for money.
    pub value: i64,
    #[serde(default = "yes")]
    pub enabled: bool,
}
fn yes() -> bool {
    true
}
pub fn alert_save(tx: &Tx, ws: &str, dashboard: &str, mut a: Alert) -> Result<Alert> {
    let d = get(tx, tx.now, ws, dashboard)?;
    if !d.pages.iter().flat_map(|p| &p.widgets).any(|w| w.id == a.widget_id) {
        return Err(Error::invalid("That widget is not on this dashboard."));
    }
    if d.pages.iter().flat_map(|p| &p.widgets).any(|w| w.id == a.widget_id && crate::chat::pinned(w)) {
        return Err(Error::invalid("A pinned reply cannot trigger alerts."));
    }
    if d.pages.iter().flat_map(|p| &p.widgets).any(|w| w.id == a.widget_id && w.kind == "records") {
        return Err(Error::invalid("A live table cannot trigger alerts."));
    }
    if !matches!(a.op.as_str(), "gt" | "gte" | "lt" | "lte" | "eq") {
        return Err(Error::invalid("Compare with gt, gte, lt, lte or eq."));
    }
    if a.id.is_empty() {
        a.id = new_id("alr");
    }
    let measure = crate::watch::encode(&a)?;
    // An alert of another dashboard, or another workspace, is never changed by its id.
    let n = tx.execute(
        "INSERT INTO dashboard_alerts(id, dashboard_id, workspace_id, widget_id, title, measure, op, value, enabled, created_at) VALUES(?,?,?,?,?,?,?,?,?,?)
         ON CONFLICT(id) DO UPDATE SET widget_id=excluded.widget_id, title=excluded.title, measure=excluded.measure, op=excluded.op, value=excluded.value, enabled=excluded.enabled,
           last_value=CASE WHEN widget_id=excluded.widget_id AND measure IS excluded.measure
             AND op=excluded.op AND value=excluded.value AND enabled=excluded.enabled THEN last_value END
         WHERE dashboard_alerts.dashboard_id=excluded.dashboard_id AND dashboard_alerts.workspace_id=excluded.workspace_id",
        params![a.id, dashboard, ws, a.widget_id, a.title, measure, a.op, a.value, a.enabled, tx.now],
    )?;
    if n == 0 {
        return Err(Error::invalid("That alert watches another dashboard."));
    }
    tx.emit(NewEvent::new(ws, "dashboards", "alert_saved", dashboard, json!({"alert": a.id})))?;
    Ok(a)
}
pub fn alerts(c: &Connection, ws: &str, dashboard: &str) -> Result<Vec<Alert>> {
    let mut q = c.prepare("SELECT id, widget_id, title, measure, op, value, enabled FROM dashboard_alerts WHERE workspace_id=? AND dashboard_id=?")?;
    Ok(q.query_map(params![ws, dashboard], |r| {
        let (measure, target) = crate::watch::decode(r.get(3)?);
        Ok(Alert {
            id: r.get(0)?,
            widget_id: r.get(1)?,
            title: r.get(2)?,
            measure,
            target,
            op: r.get(4)?,
            value: r.get(5)?,
            enabled: r.get(6)?,
        })
    })?
    .collect::<rusqlite::Result<_>>()?)
}

pub fn fires(op: &str, got: i64, want: i64) -> bool {
    match op {
        "gt" => got > want,
        "gte" => got >= want,
        "lt" => got < want,
        "lte" => got <= want,
        _ => got == want,
    }
}
