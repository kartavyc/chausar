//! From plan to work. Looking lists everything that switching on would create and changes nothing.
//! Switching on is the person's yes to exactly that list; one job then makes it through the owners'
//! operations, carries on after a restart, and takes everything back when something cannot be made.

mod job;
mod make;
pub mod parts;
mod preview;
mod read;

use crate::plan::{self, Plan, PlanEvent, PlanMachine, PlanState};
use chausar_kernel::rusqlite::{self, Connection, OptionalExtension, params};
use chausar_kernel::{
    ById, Code, Ctx, Effect, Error, Machine, Ms, NewJob, Op, Result, Setup, Tx, enum_col, json_col, new_id,
};
use parts::{Kind, Step};
use preview::{Preview, look};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

pub use job::{arrived, resume};

chausar_kernel::machine! {
    /// One time of switching a plan on.
    ActivationMachine: "switching on" on "plan_activations";
    states ActivationState {
        Working = "working" ("Being made."),
        Done = "done" final ("Everything is there."),
        Undoing = "undoing" ("Something could not be made; the rest is being taken back."),
        Undone = "undone" final ("Taken back. The plan is as it was."),
    }
    events ActivationEvent { Finish = "finish", Fail = "fail", Clear = "clear" }
    Working: Finish => Done, Fail => Undoing;
    Undoing: Clear => Undone;
}

pub(crate) const JOB: &str = "plans.switch_on";

/// One activation as it is stored.
pub(crate) struct Activation {
    pub id: String,
    pub plan_id: String,
    pub workspace_id: String,
    pub state: ActivationState,
    pub steps: Vec<Step>,
    pub problem: Option<String>,
    pub still_there: Vec<String>,
    pub created_at: Ms,
}
fn load(r: &rusqlite::Row) -> rusqlite::Result<Activation> {
    Ok(Activation {
        id: r.get("id")?,
        plan_id: r.get("plan_id")?,
        workspace_id: r.get("workspace_id")?,
        state: enum_col(r, "state")?,
        steps: json_col(r, "steps")?,
        problem: r.get("problem")?,
        still_there: json_col(r, "still_there")?,
        created_at: r.get("created_at")?,
    })
}
/// Something switching on has made and that is still the plan's.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "PlanMade")]
pub struct Made {
    pub key: String,
    pub kind: Kind,
    pub title: String,
    /// Its id where it lives.
    pub id: String,
}
impl Made {
    /// A piece of work on the board.
    pub fn is_work(&self) -> bool {
        matches!(self.kind, Kind::Task | Kind::FirstTask)
    }
}
fn load_made(r: &rusqlite::Row) -> rusqlite::Result<Made> {
    Ok(Made { key: r.get("key")?, kind: enum_col(r, "kind")?, title: r.get("title")?, id: r.get("made_id")? })
}
pub fn made(c: &Connection, plan: &str) -> Result<Vec<Made>> {
    let mut q = c.prepare_cached(
        "SELECT * FROM plan_made WHERE plan_id=? AND removed_at IS NULL ORDER BY at, rowid",
    )?;
    Ok(q.query_map([plan], load_made)?.collect::<rusqlite::Result<_>>()?)
}
fn made_by(c: &Connection, activation: &str) -> Result<Vec<Made>> {
    let mut q = c.prepare_cached(
        "SELECT * FROM plan_made WHERE activation_id=? AND removed_at IS NULL ORDER BY at, rowid",
    )?;
    Ok(q.query_map([activation], load_made)?.collect::<rusqlite::Result<_>>()?)
}

/// How switching on goes, or how it went the last time.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "PlanSwitching")]
pub struct Switching {
    pub state: ActivationState,
    pub steps: Vec<SwitchStep>,
    /// Why it could not be done.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
    /// What could not be taken back, by name.
    pub still_there: Vec<String>,
    pub at: Ms,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "PlanSwitchStep")]
pub struct SwitchStep {
    pub kind: Kind,
    pub title: String,
    /// Its id where it lives, once it is there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
}
fn last_row(c: &Connection, plan: &str) -> Result<Option<Activation>> {
    Ok(c.query_row(
        "SELECT * FROM plan_activations WHERE plan_id=? ORDER BY created_at DESC, rowid DESC LIMIT 1",
        [plan],
        load,
    )
    .optional()?)
}
pub fn last(c: &Connection, plan: &str) -> Result<Option<Switching>> {
    let Some(a) = last_row(c, plan)? else { return Ok(None) };
    let made = made_by(c, &a.id)?;
    let at = |s: &Step| made.iter().find(|m| m.key == s.key).map(|m| m.id.clone());
    Ok(Some(Switching {
        steps: a
            .steps
            .iter()
            .map(|s| SwitchStep { kind: s.kind(), title: s.title.clone(), id: at(s) })
            .collect(),
        state: a.state,
        problem: a.problem,
        still_there: a.still_there,
        at: a.created_at,
    }))
}
/// Nothing in a plan changes while it is being switched on.
pub fn still(c: &Connection, plan: &str) -> Result<()> {
    match last_row(c, plan)?.map(|a| a.state) {
        Some(ActivationState::Working | ActivationState::Undoing) => {
            Err(Error::new(Code::NotAllowedNow, "The plan is being switched on right now.")
                .recovery("Try again in a moment."))
        }
        _ => Ok(()),
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct PlanActivate {
    pub id: String,
    /// The fingerprint of the list that was looked at.
    pub fingerprint: String,
}
/// The list as it is now, if it is the one that was looked at.
async fn looked_at(c: &Ctx, i: &PlanActivate) -> Result<Preview> {
    let seen = look(c, &i.id).await?;
    if seen.fingerprint != i.fingerprint {
        return Err(Error::conflict("What this would start has changed since you looked.")
            .recovery("Look at the list again."));
    }
    Ok(seen)
}

async fn activate(c: &Ctx, i: PlanActivate) -> Result<Plan> {
    let ws = c.workspace()?.to_string();
    let seen = looked_at(c, &i).await?;
    if !seen.can || seen.goes_on {
        return Err(Error::new(Code::NotAllowedNow, "The plan cannot be switched on yet.")
            .recovery("Settle what the list says is missing."));
    }
    let id = new_id("pact");
    c.write(|tx| {
        still(tx, &i.id)?;
        let r = plan::row(tx, &ws, &i.id)?;
        if r.version != seen.version {
            return Err(Error::conflict("The plan changed while you were looking at it. Look at it again."));
        }
        tx.execute(
            "INSERT INTO plan_activations(id,plan_id,workspace_id,state,version,steps,fingerprint,created_at,updated_at) VALUES(?1,?2,?3,'working',?4,?5,?6,?7,?7)",
            params![id, i.id, ws, r.version, serde_json::to_string(&seen.steps)?, i.fingerprint, tx.now],
        )?;
        line_up(tx, &ws, &id)?;
        plan::news(tx, &ws, &i.id, r.conversation_id.as_deref(), "switching_on")
    })?;
    plan::open(c, &i.id).await
}
/// One job for one activation, however often it is asked for.
fn line_up(tx: &Tx, ws: &str, activation: &str) -> Result<()> {
    tx.enqueue(
        NewJob::new(ws, JOB, json!({ "activation": activation })).dedupe(format!("switch_on:{activation}")),
    )?;
    Ok(())
}

/// Stop or go on with what a plan has made. Everything that could start by itself is stopped first,
/// and the plan says so only when it is true.
async fn turn(c: &Ctx, id: &str, event: PlanEvent, seen: Option<Preview>) -> Result<Plan> {
    let ws = c.workspace()?.to_string();
    let (r, made) = c.read(|db| {
        still(db, id)?;
        Ok((plan::row(db, &ws, id)?, made(db, id)?))
    })?;
    let on = event == PlanEvent::Resume;
    if PlanMachine::next(r.state, event).is_none() {
        // Asking for what is already so is no mistake.
        if matches!(
            (event, r.state),
            (PlanEvent::Pause, PlanState::Paused) | (PlanEvent::Resume, PlanState::Active)
        ) {
            return plan::open(c, id).await;
        }
        return Err(Error::new(Code::NotAllowedNow, "That cannot be done with this plan now."));
    }
    for m in &made {
        let hash = seen.as_ref().and_then(|s| s.hashes.get(&m.id));
        // Only what was on the list goes on.
        if on && m.kind == Kind::Routine && hash.is_none() {
            continue;
        }
        make::turn(c, m, on, hash.map(String::as_str)).await?;
    }
    c.write(|tx| {
        tx.advance::<PlanMachine>(id, event, None)?;
        tx.execute("UPDATE plans SET updated_at=? WHERE id=?", params![tx.now, id])?;
        let what = match event {
            PlanEvent::Pause => "paused",
            PlanEvent::Resume => "resumed",
            _ => "ended",
        };
        plan::news(tx, &ws, id, r.conversation_id.as_deref(), what)
    })?;
    plan::open(c, id).await
}

/// Let a paused plan go on with what was looked at.
async fn go_on(c: &Ctx, i: PlanActivate) -> Result<Plan> {
    let ws = c.workspace()?.to_string();
    if c.read(|db| plan::row(db, &ws, &i.id))?.state == PlanState::Active {
        return plan::open(c, &i.id).await;
    }
    let seen = looked_at(c, &i).await?;
    turn(c, &i.id, PlanEvent::Resume, Some(seen)).await
}

pub(crate) fn register(s: &mut Setup) {
    s.machine::<ActivationMachine>();
    s.job(JOB, job::SwitchOn);
    let o = &mut s.ops;
    o.add(
        Op::read("plans.preview", "See what switching a plan on would create")
            .describe("Everything that switching the plan on would create, in full: what each part is told, what sets it going, what it may do by itself and what it asks for first, and what is still missing. For a paused plan, what would go on. It creates and starts nothing."),
        |c: Ctx, i: ById| async move { look(&c, &i.id).await as Result<Preview> },
    );
    o.add(
        Op::new(Effect::Admin, "plans.activate", "Switch a plan on").ui_only(),
        |c: Ctx, i: PlanActivate| async move { activate(&c, i).await },
    );
    o.add(
        Op::write("plans.pause", "Pause a plan")
            .describe("Stop everything in the plan that starts by itself. Only the person can let it go on."),
        |c: Ctx, i: ById| async move { turn(&c, &i.id, PlanEvent::Pause, None).await },
    );
    o.add(
        Op::new(Effect::Admin, "plans.resume", "Go on with a plan").ui_only(),
        |c: Ctx, i: PlanActivate| async move { go_on(&c, i).await },
    );
    o.add(Op::write("plans.end", "End a plan").ui_only(), |c: Ctx, i: ById| async move {
        turn(&c, &i.id, PlanEvent::End, None).await
    });
}
