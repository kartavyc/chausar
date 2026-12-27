//! Insights: things worth the owner's attention, found by deterministic detectors. Each carries the
//! ids of its evidence and a suggested one-click operation. The same alarm is never raised twice:
//! an insight is keyed by what it is about and fingerprinted by the situation, so it returns only
//! when the situation changes. When the cause goes away, an open insight goes stale.

use crate::detectors;
use chausar_kernel::machine;
use chausar_kernel::{Code, Ctx, Error, Kernel, Ms, NewEvent, Result, Tx, json_col, new_id};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

machine! {
    /// Something worth the owner's attention.
    InsightMachine: "insight" on "insights";
    states InsightState {
        Open = "open" ("Waiting for you to look."),
        Acting = "acting" ("The suggested step is running."),
        Done = "done" final ("Handled."),
        Dismissed = "dismissed" final ("You said it does not matter. It will not come back unless things change."),
        Stale = "stale" final ("The cause went away on its own."),
    }
    events InsightEvent { Act = "act", Succeed = "succeed", Fail = "fail", Dismiss = "dismiss", Resolve = "resolve", Clear = "clear" }
    Open: Act => Acting, Dismiss => Dismissed, Resolve => Done, Clear => Stale;
    Acting: Succeed => Done, Fail => Open;
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
pub struct Suggestion {
    pub title: String,
    pub op: String,
    pub input: Value,
}

/// Money at stake in an insight: what it costs to leave it, or what doing it brings in.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
pub struct Worth {
    pub minor: i64,
    pub currency: String,
}

/// What a detector found. `key` names the thing, `fingerprint` the situation.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
pub struct Finding {
    pub kind: String,
    pub key: String,
    pub fingerprint: String,
    pub title: String,
    pub body: String,
    /// `low`, `medium` or `high`.
    pub severity: String,
    pub evidence: Vec<String>,
    pub suggestion: Option<Suggestion>,
    /// Money at stake, when there is a figure for it.
    #[serde(default)]
    pub worth: Option<Worth>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Insight {
    pub id: String,
    pub kind: String,
    pub key: String,
    pub title: String,
    pub body: String,
    pub severity: String,
    pub evidence: Vec<String>,
    pub suggestion: Option<Suggestion>,
    /// A short written reading by an agent, when one was asked.
    pub reasoning: Option<String>,
    pub state: String,
    pub result: Option<Value>,
    pub seen_count: i64,
    pub created_at: Ms,
    pub updated_at: Ms,
    /// Money at stake, when there is a figure for it.
    pub worth: Option<Worth>,
}

const COLS: &str = "id, kind, key, title, body, severity, evidence, suggestion, reasoning, state, result, seen_count, created_at, updated_at, worth_minor, worth_currency";
fn row(r: &rusqlite::Row) -> rusqlite::Result<Insight> {
    Ok(Insight {
        id: r.get(0)?,
        kind: r.get(1)?,
        key: r.get(2)?,
        title: r.get(3)?,
        body: r.get(4)?,
        severity: r.get(5)?,
        evidence: json_col(r, "evidence")?,
        suggestion: r.get::<_, Option<String>>(7)?.and_then(|s| serde_json::from_str(&s).ok()),
        reasoning: r.get(8)?,
        state: r.get(9)?,
        result: r.get::<_, Option<String>>(10)?.and_then(|s| serde_json::from_str(&s).ok()),
        seen_count: r.get(11)?,
        created_at: r.get(12)?,
        updated_at: r.get(13)?,
        worth: match (r.get::<_, Option<i64>>(14)?, r.get::<_, Option<String>>(15)?) {
            (Some(minor), Some(currency)) => Some(Worth { minor, currency }),
            _ => None,
        },
    })
}

pub fn get(c: &Connection, ws: &str, id: &str) -> Result<Insight> {
    c.query_row(&format!("SELECT {COLS} FROM insights WHERE workspace_id=? AND id=?"), params![ws, id], row)
        .optional()?
        .ok_or_else(|| Error::not_found("insight", id))
}

/// The order on Home: the most serious first; among equals, the most money at stake; then the one
/// that has waited longest. Money in different currencies is compared by its minor units, which
/// only matters for a workspace that bills in more than one.
pub const ORDER: &str = "CASE severity WHEN 'high' THEN 0 WHEN 'medium' THEN 1 ELSE 2 END, coalesce(worth_minor, 0) DESC, created_at ASC";

pub fn list(c: &Connection, ws: &str, states: &[String], limit: usize) -> Result<Vec<Insight>> {
    let states: Vec<String> =
        if states.is_empty() { vec!["open".into(), "acting".into()] } else { states.to_vec() };
    let mut q = c.prepare(&format!(
        "SELECT {COLS} FROM insights WHERE workspace_id=?1 AND state IN (SELECT value FROM json_each(?2))
         ORDER BY {ORDER} LIMIT ?3"
    ))?;
    Ok(q.query_map(params![ws, serde_json::to_string(&states)?, limit.clamp(1, 500) as i64], row)?
        .collect::<rusqlite::Result<_>>()?)
}

/// Record a finding. Returns the id when this is new (a new thing, or a changed situation).
pub fn raise(tx: &Tx, ws: &str, f: &Finding) -> Result<Option<String>> {
    let same: Option<String> = tx
        .query_row(
            "SELECT id FROM insights WHERE workspace_id=? AND key=? AND fingerprint=?",
            params![ws, f.key, f.fingerprint],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(id) = same {
        tx.execute(
            "UPDATE insights SET seen_count=seen_count+1, last_seen_at=? WHERE id=?",
            params![tx.now, id],
        )?;
        return Ok(None);
    }
    // The situation changed: the older open alarm about the same thing is superseded.
    let older: Vec<String> = {
        let mut q = tx.prepare("SELECT id FROM insights WHERE workspace_id=? AND key=? AND state='open'")?;
        q.query_map(params![ws, f.key], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?
    };
    for id in older {
        tx.advance::<InsightMachine>(&id, InsightEvent::Clear, Some("the situation changed"))?;
    }
    let id = new_id("ins");
    tx.execute(
        "INSERT INTO insights(id, workspace_id, kind, key, fingerprint, title, body, severity, evidence, suggestion, reasoning, state, result, seen_count, last_seen_at, created_at, updated_at, worth_minor, worth_currency)
         VALUES(?,?,?,?,?,?,?,?,?,?,NULL,'open',NULL,1,?,?,?,?,?)",
        params![
            id,
            ws,
            f.kind,
            f.key,
            f.fingerprint,
            f.title,
            f.body,
            f.severity,
            serde_json::to_string(&f.evidence)?,
            f.suggestion.as_ref().map(serde_json::to_string).transpose()?,
            tx.now,
            tx.now,
            tx.now,
            f.worth.as_ref().map(|w| w.minor),
            f.worth.as_ref().map(|w| w.currency.clone()),
        ],
    )?;
    tx.emit(NewEvent::new(
        ws,
        "insights",
        "created",
        &id,
        json!({"kind": f.kind, "severity": f.severity, "title": f.title}),
    ))?;
    Ok(Some(id))
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct Scan {
    pub found: usize,
    pub new: Vec<String>,
    pub cleared: usize,
}

/// Run every detector and reconcile the open insights with what they found.
pub fn scan(tx: &Tx, ws: &str) -> Result<Scan> {
    let found = detectors::all(tx, ws, tx.now)?;
    let mut out = Scan { found: found.len(), ..Default::default() };
    let kinds: Vec<&str> = detectors::KINDS.to_vec();
    for f in &found {
        if let Some(id) = raise(tx, ws, f)? {
            out.new.push(id);
        }
    }
    let keys: std::collections::HashSet<&str> = found.iter().map(|f| f.key.as_str()).collect();
    let open: Vec<(String, String, String)> = {
        let mut q = tx.prepare("SELECT id, key, kind FROM insights WHERE workspace_id=? AND state='open'")?;
        q.query_map([ws], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<rusqlite::Result<_>>()?
    };
    for (id, key, kind) in open {
        if kinds.contains(&kind.as_str()) && !keys.contains(key.as_str()) {
            tx.advance::<InsightMachine>(&id, InsightEvent::Clear, Some("no longer the case"))?;
            out.cleared += 1;
        }
    }
    Ok(out)
}

/// Raise an insight from elsewhere, such as a dashboard alert. Same rules: never twice.
pub fn raise_external(tx: &Tx, ws: &str, f: Finding) -> Result<Option<String>> {
    if f.title.trim().is_empty() || f.key.trim().is_empty() {
        return Err(Error::invalid("An insight needs a key and a title."));
    }
    raise(tx, ws, &f)
}

pub fn dismiss(tx: &Tx, ws: &str, id: &str, reason: Option<&str>) -> Result<Insight> {
    get(tx, ws, id)?;
    tx.advance::<InsightMachine>(id, InsightEvent::Dismiss, reason)?;
    get(tx, ws, id)
}

/// Run the insight's suggested operation as the caller, with the caller's permissions.
/// The insight with the operation its suggestion runs and the whole input it runs with.
pub async fn step(c: &Ctx, id: &str) -> Result<(Insight, String, Value)> {
    let ws = c.workspace()?.to_string();
    let i = c.read(|db| get(db, &ws, id))?;
    let s = i.suggestion.clone().ok_or_else(|| {
        Error::new(Code::NotAllowedNow, "This insight has no suggested step.")
            .recovery("Mark it done when you have handled it.")
    })?;
    let input = if s.op == "inbox.draft" { complete_draft(c, s.input).await? } else { s.input };
    Ok((i, s.op, input))
}
pub async fn act(c: &Ctx, id: &str) -> Result<Insight> {
    let ws = c.workspace()?.to_string();
    let (_, op, input) = step(c, id).await?;
    c.write(|tx| tx.advance::<InsightMachine>(id, InsightEvent::Act, None).map(|_| ()))?;
    let r = Box::pin(c.call(&op, input)).await;
    c.write(|tx| {
        let (ev, result) = match &r {
            Ok(v) => (InsightEvent::Succeed, json!({"ok": true, "output": v})),
            Err(e) => (InsightEvent::Fail, json!({"ok": false, "error": e.message, "code": e.code})),
        };
        tx.advance::<InsightMachine>(id, ev, None)?;
        tx.execute("UPDATE insights SET result=? WHERE id=?", params![result.to_string(), id])?;
        Ok(())
    })?;
    match r {
        Ok(_) => c.read(|db| get(db, &ws, id)),
        Err(e) => Err(e),
    }
}

/// Email channels a written draft can leave from.
const EMAIL: &[&str] = &["gmail", "outlook", "mail"];

/// A draft to someone new needs an account to leave from. The one used is the first email
/// account that works now; with none, nothing is drafted and the owner is told what is missing.
async fn complete_draft(c: &Ctx, mut input: Value) -> Result<Value> {
    if input.get("thread_id").is_some() || input.get("channel").is_some() {
        return Ok(input);
    }
    let missing = || {
        Error::new(Code::NotAllowedNow, "There is no email account to write from.")
            .recovery("Connect an email account in Connections, then take this step again.")
    };
    if c.k.ops().get("connections.list").is_none() {
        return Err(missing());
    }
    let list = Box::pin(c.call("connections.list", json!({}))).await?;
    let found = list.as_array().into_iter().flatten().find(|x| {
        x.get("state").and_then(Value::as_str) == Some("ready")
            && x.get("connector").and_then(Value::as_str).is_some_and(|k| EMAIL.contains(&k))
            && x.get("orphaned").and_then(Value::as_bool) != Some(true)
    });
    let Some(conn) = found else { return Err(missing()) };
    if let Some(m) = input.as_object_mut() {
        m.insert("channel".into(), conn["connector"].clone());
        m.insert("from".into(), json!({"connection_id": conn["id"]}));
    }
    Ok(input)
}

pub fn resolve(tx: &Tx, ws: &str, id: &str) -> Result<Insight> {
    get(tx, ws, id)?;
    tx.advance::<InsightMachine>(id, InsightEvent::Resolve, Some("handled by the owner"))?;
    get(tx, ws, id)
}

/// Kinds where a written reading adds something the numbers alone do not say.
const WORTH_READING: &[&str] = &["revenue_drop", "unusual_spending"];

/// Ask an agent for a short reading of new insights that benefit from one, if agents are present.
/// Only new insights are sent, so nothing is asked when nothing changed.
pub async fn add_reasoning(k: &Kernel, ws: &str, ids: &[String]) -> Result<usize> {
    if k.ops().get("agents.ask").is_none() {
        return Ok(0);
    }
    let c = k.ctx(chausar_kernel::Actor::system("insights"), Some(ws));
    let mut n = 0;
    for id in ids {
        let i = c.read(|db| get(db, ws, id))?;
        if !WORTH_READING.contains(&i.kind.as_str()) {
            continue;
        }
        let prompt = format!(
            "In two sentences, say what most likely explains this and what to check first. Use only the facts given.\n\nFinding: {}\n{}",
            i.title, i.body
        );
        let r = Box::pin(c.call("agents.ask", json!({"prompt": prompt, "title": "Read an insight"}))).await;
        if let Ok(v) = r
            && let Some(t) = v.get("text").and_then(Value::as_str)
        {
            let t: String = t.trim().chars().take(600).collect();
            c.write(|tx| Ok(tx.execute("UPDATE insights SET reasoning=? WHERE id=?", params![t, id])?))?;
            n += 1;
        }
    }
    Ok(n)
}
