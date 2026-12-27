//! Personal Today decisions are owned by the engine where the evidence lives.
mod evidence;

use crate::devices::{hash, task_people};
use chausar_kernel::base::{Workspace, WorkspaceState, setting, workspace};
use chausar_kernel::rusqlite::{Connection, OptionalExtension, params};
use chausar_kernel::{Actor, Code, Ctx, DAY, Error, Ms, Op, Result, Role, Setup, hold, new_id};
use chrono::{DateTime, NaiveDate};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

pub(crate) const MIGRATION: &str = include_str!("follow_ups.sql");
const HISTORY: usize = 256;

#[derive(Clone, Copy, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "PersonalFollowUpTopic")]
enum Topic {
    Pinned,
    Unread,
    Reply,
    Meeting,
}

#[derive(Clone, Copy, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "PersonalFollowUpAction")]
enum Action {
    Close,
    Snooze,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "PersonalFollowUpChange")]
struct Decide {
    id: String,
    connection: Option<String>,
    topic: Topic,
    scope: String,
    day: Ms,
    revision: String,
    expected: Option<String>,
    action: Action,
}

#[derive(Clone, Deserialize, Serialize, JsonSchema)]
#[schemars(rename = "PersonalFollowUpDecision")]
struct Decision {
    id: String,
    #[serde(rename = "ref")]
    reference: String,
    source: Option<String>,
    topic: Option<Topic>,
    item_at: Option<Ms>,
    at: Ms,
    until: Option<Ms>,
}

#[derive(Deserialize)]
struct Legacy {
    #[serde(rename = "ref")]
    reference: String,
    at: Ms,
    until: Option<Ms>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "PersonalFollowUpQuery")]
struct Read {
    refs: Vec<String>,
}

#[derive(Serialize, JsonSchema)]
#[schemars(rename = "PersonalFollowUpState")]
struct State {
    scope: String,
    day: Ms,
    name: String,
    zone: String,
    created_at: Ms,
    decisions: Vec<Decision>,
}

struct Instance(String);

fn conflict() -> Error {
    Error::conflict("This follow-up changed. Refresh the list and review it again.")
}

fn day(ws: &Workspace, now: Ms) -> Result<NaiveDate> {
    let zone: chrono_tz::Tz = ws.timezone.parse().map_err(Error::internal)?;
    let now = DateTime::from_timestamp_millis(now).ok_or_else(conflict)?;
    Ok(now.with_timezone(&zone).date_naive())
}

fn day_label(date: NaiveDate) -> Result<Ms> {
    Ok(date.and_hms_opt(0, 0, 0).ok_or_else(conflict)?.and_utc().timestamp_millis())
}

fn live(c: &Ctx, db: &Connection) -> Result<(Workspace, String, String)> {
    let ws = c.workspace()?;
    let w = workspace(db, ws)?;
    if w.state != WorkspaceState::Active {
        return Err(conflict());
    }
    let (reader, grant) = match &c.actor {
        Actor::Owner => {
            let grant = match c.authenticated_device() {
                None => serde_json::Value::Null,
                Some(device) => {
                    let keys: String = db.query_row(
                        "SELECT task_keys FROM devices WHERE id=? AND role='owner' AND revoked_at IS NULL",
                        [device],
                        |r| r.get(0),
                    ).optional()?.ok_or_else(chausar_kernel::people::nothing_here)?;
                    json!([device, keys])
                }
            };
            ("owner".into(), grant)
        }
        Actor::Person { device_id, role: Role::Member } => {
            if !crate::teammates::member_can_write(db, device_id, ws)? {
                return Err(chausar_kernel::people::nothing_here());
            }
            let seat = task_people::reader(db, ws, device_id)?;
            if seat.cursor.starts_with("unlinked:") {
                return Err(chausar_kernel::people::nothing_here());
            }
            let agents = c.k.scope_in(db, device_id, ws)?.map(|scope| scope.0);
            (hash(&json!(["follow-ups", seat.cursor]).to_string()), json!([device_id, agents]))
        }
        _ => return Err(Error::new(Code::Denied, "Only the owner or a member can use personal follow-ups.")),
    };
    let instance = c.k.ext::<Instance>().ok_or_else(conflict)?;
    let scope = hash(&json!([instance.0, ws, reader, grant, w.created_at, w.name, w.timezone]).to_string());
    Ok((w, reader, scope))
}

fn is_hash(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn legacy(db: &Connection, w: &Workspace, reader: &str) -> Result<Vec<Decision>> {
    if reader != "owner" {
        return Ok(Vec::new());
    }
    // The old owner UI wrote these opaque revisions on the source engine.
    let key = format!("chausar.follow-ups.{}", hash(&json!(["owner", w.id, w.created_at]).to_string()));
    let values = setting(db, &key)?.and_then(|v| v.as_array().cloned()).unwrap_or_default();
    Ok(values
        .into_iter()
        .take(HISTORY)
        .enumerate()
        .filter_map(|(i, value)| {
            let id = hash(&json!([i, value]).to_string());
            let entry: Legacy = serde_json::from_value(value).ok()?;
            (is_hash(&entry.reference)
                && DateTime::from_timestamp_millis(entry.at).is_some()
                && entry.until.is_none_or(|until| DateTime::from_timestamp_millis(until).is_some()))
            .then_some(Decision {
                id,
                reference: entry.reference,
                at: entry.at,
                until: entry.until,
                source: None,
                topic: None,
                item_at: None,
            })
        })
        .collect())
}

fn load(row: &chausar_kernel::rusqlite::Row) -> chausar_kernel::rusqlite::Result<Decision> {
    Ok(Decision {
        id: row.get("id")?,
        reference: row.get("ref")?,
        source: row.get("source")?,
        topic: Some(chausar_kernel::db::enum_col(row, "topic")?),
        item_at: row.get("item_at")?,
        at: row.get("decided_at")?,
        until: row.get("until")?,
    })
}

fn read(c: &Ctx, i: Read) -> Result<State> {
    if i.refs.len() > 10_000 || i.refs.iter().any(|r| !is_hash(r)) {
        return Err(conflict());
    }
    c.read(|db| {
        let snapshot = db.unchecked_transaction()?;
        let db = &snapshot;
        let (w, reader, scope) = live(c, db)?;
        let day = day_label(day(&w, c.k.clock().now())?)?;
        let mut q = db.prepare_cached(
            "SELECT * FROM personal_follow_up_decisions
             WHERE workspace_id=?1 AND reader=?2
             ORDER BY decided_at DESC,id DESC LIMIT ?3",
        )?;
        let mut decisions = q
            .query_map(params![w.id, reader, HISTORY as i64], load)?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        let mut q = db.prepare_cached(
            "SELECT d.* FROM json_each(?3) AS wanted
             JOIN personal_follow_up_decisions d ON d.id=(
                SELECT id FROM personal_follow_up_decisions
                WHERE workspace_id=?1 AND reader=?2 AND ref=wanted.value
                ORDER BY decided_at DESC,id DESC LIMIT 1
             )",
        )?;
        let latest = q.query_map(params![w.id, reader, serde_json::to_string(&i.refs)?], load)?;
        let mut ids: std::collections::HashSet<_> = decisions.iter().map(|d| d.id.clone()).collect();
        for d in latest {
            let d = d?;
            if ids.insert(d.id.clone()) {
                decisions.push(d);
            }
        }
        decisions.sort_by(|a, b| b.at.cmp(&a.at).then_with(|| b.id.cmp(&a.id)));
        decisions.extend(legacy(db, &w, &reader)?);
        Ok(State { scope, day, name: w.name, zone: w.timezone, created_at: w.created_at, decisions })
    })
}

async fn decide(c: &Ctx, i: Decide) -> Result<Decision> {
    // Review with the usual source operations and their existing access rules. A
    // concurrent commit invalidates that read before any private decision is written.
    let observer = c.k.db().observe_commits()?;
    // Startup and background jobs can commit unrelated rows in quick succession.
    // Give those writers a chance to finish before rereading all source evidence.
    // A changed review, grant or previous decision still fails immediately.
    for delay_ms in [0, 2, 4, 8, 16, 32, 64, 128, 256] {
        if delay_ms > 0 {
            tokio::select! {
                _ = c.cancel.cancelled() => return Err(conflict()),
                _ = tokio::time::sleep(std::time::Duration::from_millis(delay_ms)) => {}
            }
        }
        let version = observer.version()?;
        let (w, _, scope) = c.read(|db| live(c, db))?;
        if i.scope != scope {
            return Err(conflict());
        }
        let now = c.k.clock().now();
        let shown = evidence::read(c, &w, &i, now).await?;
        if shown.revision != i.revision {
            return Err(conflict());
        }
        let saved = c.write(|tx| {
            if observer.version()? != version {
                return Ok(None);
            }
            let (w, reader, scope) = live(c, tx)?;
            let today = day(&w, tx.now)?;
            let label = day_label(today)?;
            if c.cancel.is_cancelled() || scope != i.scope || label != i.day
                || !shown.is_today(&w, tx.now)? || hold::is_held(tx, &w.id)?
            {
                return Err(conflict());
            }
            let last = tx.query_row(
                "SELECT * FROM personal_follow_up_decisions WHERE workspace_id=? AND reader=? AND ref=?
                 ORDER BY decided_at DESC,id DESC LIMIT 1",
                params![w.id, reader, shown.reference],
                load,
            ).optional()?;
            let last = match last {
                Some(_) => last,
                None => legacy(tx, &w, &reader)?.into_iter().find(|d| d.reference == shown.reference),
            };
            if last.as_ref().map(|d| &d.id) != i.expected.as_ref()
                || last.as_ref().is_some_and(|d| d.until.is_none_or(|until| until > label))
            {
                return Err(conflict());
            }
            let decision = Decision {
                id: new_id("fud"),
                reference: shown.reference,
                source: Some(shown.source),
                topic: Some(i.topic),
                item_at: Some(shown.at),
                at: tx.now,
                until: match i.action {
                    Action::Close => None,
                    Action::Snooze => Some(label + DAY),
                },
            };
            tx.execute(
                "INSERT INTO personal_follow_up_decisions(id,workspace_id,reader,ref,source,topic,item_at,decided_at,until)
                 VALUES(?,?,?,?,?,?,?,?,?)",
                params![
                    decision.id, w.id, reader, decision.reference, decision.source,
                    chausar_kernel::db::enum_str(&i.topic)?, decision.item_at, decision.at, decision.until
                ],
            )?;
            Ok(Some(decision))
        })?;
        if let Some(saved) = saved {
            return Ok(saved);
        }
    }
    Err(conflict())
}

pub(crate) fn register(s: &mut Setup) {
    s.provide(std::sync::Arc::new(Instance(uuid::Uuid::new_v4().to_string())));
    s.ops.add(
        Op::read("follow_ups.state", "Read your follow-up decisions").ui_only(),
        |c: Ctx, i: Read| async move { read(&c, i) },
    );
    s.ops.add(
        Op::write("follow_ups.decide", "Change your follow-up").ui_only().for_team(),
        |c: Ctx, i: Decide| async move { decide(&c, i).await },
    );
}
