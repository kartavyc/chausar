//! The plan: the chosen way to earn worked out in sections, each save a version. While it runs, only
//! the person changes it; what anyone else wants changed waits for their yes with the difference shown.

pub mod body;
mod ops;
mod print;
pub mod week;

use crate::diff::Change;
use crate::figures::Sums;
use crate::playbook;
use crate::profile::{self, Fact};
use crate::switch::{self, Switching};
use body::{Body, Section};
use chausar_kernel::rusqlite::{self, Connection, OptionalExtension, params};
use chausar_kernel::{Ctx, Error, Ms, Result, enum_col, json_col};
pub(crate) use ops::{news, register};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

chausar_kernel::machine! {
    /// A plan.
    PlanMachine: "plan" on "plans";
    states PlanState {
        Draft = "draft" ("Being written. Some parts are still empty."),
        Ready = "ready" ("Everything is there. It can be switched on."),
        Active = "active" ("Switched on."),
        Paused = "paused" ("Nothing in it starts by itself until you go on."),
        Ended = "ended" final ("Over. What it made stays."),
    }
    events PlanEvent {
        Complete = "complete", Reopen = "reopen", Activate = "activate", Pause = "pause", Resume = "resume", End = "end",
    }
    Draft: Complete => Ready, End => Ended;
    Ready: Reopen => Draft, Activate => Active, End => Ended;
    Active: Pause => Paused, End => Ended;
    Paused: Resume => Active, End => Ended;
}
chausar_kernel::machine! {
    /// A change to a running plan that waits for the person.
    PlanChangeMachine: "change to a plan" on "plan_changes";
    states PlanChangeState {
        Waiting = "waiting" ("Waits for your yes."),
        Accepted = "accepted" final ("You said yes; it is in the plan."),
        Declined = "declined" final ("You said no."),
        Replaced = "replaced" final ("A newer change took its place."),
    }
    events PlanChangeEvent { Accept = "accept", Decline = "decline", Replace = "replace" }
    Waiting: Accept => Accepted, Decline => Declined, Replace => Replaced;
}

/// One row with its current version.
pub struct Row {
    pub id: String,
    pub state: PlanState,
    pub version: u32,
    pub body: Body,
    pub why: String,
    pub option_id: Option<String>,
    pub conversation_id: Option<String>,
    pub started_at: Option<Ms>,
    pub created_at: Ms,
    pub updated_at: Ms,
}
const ROW: &str =
    "SELECT p.*, v.body, v.why FROM plans p JOIN plan_versions v ON v.plan_id=p.id AND v.version=p.version";
fn load(r: &rusqlite::Row) -> rusqlite::Result<Row> {
    Ok(Row {
        id: r.get("id")?,
        state: enum_col(r, "state")?,
        version: r.get("version")?,
        body: json_col(r, "body")?,
        why: r.get("why")?,
        option_id: r.get("option_id")?,
        conversation_id: r.get("conversation_id")?,
        started_at: r.get("started_at")?,
        created_at: r.get("created_at")?,
        updated_at: r.get("updated_at")?,
    })
}
pub fn row(c: &Connection, ws: &str, id: &str) -> Result<Row> {
    c.query_row(&format!("{ROW} WHERE p.workspace_id=? AND p.id=?"), [ws, id], load)
        .optional()?
        .ok_or_else(|| Error::not_found("plan", id))
}
/// The running one first, then those being written, the last changed first.
pub fn rows(c: &Connection, ws: &str) -> Result<Vec<Row>> {
    let mut q = c.prepare_cached(&format!(
        "{ROW} WHERE p.workspace_id=? ORDER BY CASE p.state WHEN 'active' THEN 0 WHEN 'paused' THEN 1 WHEN 'ended' THEN 3 ELSE 2 END, p.updated_at DESC, p.rowid DESC"
    ))?;
    Ok(q.query_map([ws], load)?.collect::<rusqlite::Result<_>>()?)
}
/// The plan meant when none is named: the only one that is not over, or the one that runs.
pub fn meant(c: &Connection, ws: &str, id: Option<&str>) -> Result<Row> {
    if let Some(id) = id.filter(|i| !i.trim().is_empty()) {
        return row(c, ws, id);
    }
    let mut all: Vec<Row> = rows(c, ws)?.into_iter().filter(|r| r.state != PlanState::Ended).collect();
    let running = all.iter().position(|r| matches!(r.state, PlanState::Active | PlanState::Paused));
    match (all.len(), running) {
        (0, _) => Err(Error::not_found("plan", "")),
        (_, Some(i)) => Ok(all.swap_remove(i)),
        (1, None) => Ok(all.swap_remove(0)),
        _ => Err(Error::invalid("There is more than one plan. Say which.")),
    }
}

/// A change to a running plan, against the plan as it stands now.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "PlanChangeWaiting")]
pub struct Waiting {
    pub id: String,
    pub why: String,
    /// Who wants it, as an actor.
    pub by: String,
    pub at: Ms,
    pub changes: Vec<Change>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<Sums>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "Plan")]
pub struct Plan {
    pub id: String,
    pub state: PlanState,
    pub version: u32,
    pub body: Body,
    /// Worked out now, from the assumptions and what the person said they want.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sums: Option<Sums>,
    /// What still has to be written before it can be switched on.
    pub missing: Vec<Section>,
    /// The facts it names that still stand.
    pub facts: Vec<Fact>,
    /// What the playbook it names needs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fit: Option<playbook::Fit>,
    /// Somebody other than the person wants it changed while it runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waiting: Option<Waiting>,
    /// Being switched on, or how the last time went.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub switching: Option<Switching>,
    /// Parts written since it was switched on that are not there yet.
    pub new_parts: u32,
    pub option_id: Option<String>,
    pub conversation_id: Option<String>,
    /// Why the latest version was made.
    pub why: String,
    pub started_at: Option<Ms>,
    pub created_at: Ms,
    pub updated_at: Ms,
}
/// One line for lists.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "PlanLine")]
pub struct Line {
    pub id: String,
    pub title: String,
    pub state: PlanState,
    pub version: u32,
    /// Somebody other than the person wants it changed.
    pub waiting: bool,
    pub option_id: Option<String>,
    pub conversation_id: Option<String>,
    pub updated_at: Ms,
}

struct ChangeRow {
    id: String,
    /// The sections it changes, whole.
    parts: serde_json::Map<String, serde_json::Value>,
    why: String,
    by: String,
    at: Ms,
}
fn waiting(c: &Connection, plan: &str) -> Result<Option<ChangeRow>> {
    Ok(c.query_row(
        "SELECT * FROM plan_changes WHERE plan_id=? AND state='waiting' ORDER BY created_at DESC LIMIT 1",
        [plan],
        |r| {
            Ok(ChangeRow {
                id: r.get("id")?,
                parts: json_col(r, "body")?,
                why: r.get("why")?,
                by: r.get("actor")?,
                at: r.get("created_at")?,
            })
        },
    )
    .optional()?)
}
/// The plan with a waiting change in it. Sections the person has changed meanwhile take the change's
/// words only where the change names them, and the difference shows it.
fn with(r: &Row, w: &ChangeRow) -> Result<Body> {
    crate::option::patched(&r.body, &w.parts)
}

pub async fn open(c: &Ctx, id: &str) -> Result<Plan> {
    let ws = c.workspace()?.to_string();
    let (r, facts, w, switching, made) = c.read(|db| {
        // One moment in time, or the plan could say "ready" beside a switching on that is done.
        let db = db.unchecked_transaction()?;
        let r = row(&db, &ws, id)?;
        let (w, switching, made) = (waiting(&db, id)?, switch::last(&db, id)?, switch::made(&db, id)?);
        Ok((r, profile::all(&db, &ws)?, w, switching, made))
    })?;
    let wants = profile::wants(&facts);
    let fit = match &r.body.playbook {
        Some(id) => playbook::fit(c, id).await?,
        None => None,
    };
    let waiting = match w {
        None => None,
        Some(w) => {
            let after = with(&r, &w)?;
            Some(Waiting {
                changes: body::changes(&r.body, &after)?,
                after: body::sums(&after, &wants),
                id: w.id,
                why: w.why,
                by: w.by,
                at: w.at,
            })
        }
    };
    let runs = matches!(r.state, PlanState::Active | PlanState::Paused);
    let new_parts = if runs { switch::parts::new(&r.body, &made).len() as u32 } else { 0 };
    Ok(Plan {
        sums: body::sums(&r.body, &wants),
        missing: r.body.missing(),
        facts: facts.into_iter().filter(|f| r.body.facts.contains(&f.id)).collect(),
        id: r.id,
        state: r.state,
        version: r.version,
        body: r.body,
        fit,
        waiting,
        switching,
        new_parts,
        option_id: r.option_id,
        conversation_id: r.conversation_id,
        why: r.why,
        started_at: r.started_at,
        created_at: r.created_at,
        updated_at: r.updated_at,
    })
}
fn lines(c: &Connection, ws: &str) -> Result<Vec<Line>> {
    rows(c, ws)?
        .into_iter()
        .map(|r| {
            let waits = c.query_row(
                "SELECT EXISTS(SELECT 1 FROM plan_changes WHERE plan_id=? AND state='waiting')",
                params![r.id],
                |r| r.get(0),
            )?;
            Ok(Line {
                id: r.id,
                title: r.body.title,
                state: r.state,
                version: r.version,
                waiting: waits,
                option_id: r.option_id,
                conversation_id: r.conversation_id,
                updated_at: r.updated_at,
            })
        })
        .collect()
}
