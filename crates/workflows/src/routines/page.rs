//! Starting one of the owner's routines from a page of a dashboard. Dashboards keeps which routine
//! the owner approved on which version, and where the page came from. Here is judged whether the
//! routine belongs there, and the run itself is an ordinary `routines.run_now`.
use super::{Routine, RoutineAction, RoutineState, deadline, tick};
use crate::engine::store::Run;
use crate::hands;
use chausar_kernel::check_in::{PageOrigin, PageRoutines, PageSeen};
use chausar_kernel::rusqlite::Connection;
use chausar_kernel::{Code, Ctx, DONE, Done, Effect, Error, Kernel, Op, Result, Setup};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::sync::Arc;

/// A routine and the page, both as they were on screen.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RoutineOnPage {
    pub dashboard_id: String,
    pub page: String,
    /// The version of the dashboard that was read.
    pub version: u32,
    pub routine_id: String,
    /// `revision` of the routine that was read.
    pub expected: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RoutineFromPage {
    pub dashboard_id: String,
    pub page: String,
    pub version: u32,
    pub routine_id: String,
    pub expected: String,
    /// One press, one key. Sent again after a lost answer, it finds the run it started.
    pub key: String,
}

impl RoutineOnPage {
    fn seen(&self) -> PageSeen<'_> {
        PageSeen { dashboard: &self.dashboard_id, page: &self.page, version: self.version }
    }
}

fn pages(k: &Kernel) -> Result<Arc<PageRoutines>> {
    k.ext::<PageRoutines>()
        .ok_or_else(|| Error::new(Code::Missing, "Dashboards are not available on this engine."))
}

/// The routine is the owner's own words, for the agent that made the page, and reports in the chat
/// the page was made in.
fn fits(k: &Kernel, db: &Connection, r: &Routine, from: &PageOrigin) -> Result<()> {
    if r.state == RoutineState::Removed {
        return Err(Error::not_found("routine", &r.id));
    }
    let elsewhere = || {
        Error::invalid("This routine does not belong to the chat this page came from.")
            .recovery("Choose a routine of the same agent that reports in that chat.")
    };
    let RoutineAction::Agent { agent_id, conversation_id, .. } = &r.body.action else {
        return Err(elsewhere());
    };
    if conversation_id.as_deref() != Some(from.conversation_id.as_str()) {
        return Err(elsewhere());
    }
    let agent = k
        .ext::<chausar_server::RoutineScriptAgent>()
        .ok_or_else(|| Error::internal("routine script agent resolver is not registered"))?;
    if (agent.0)(db, &r.workspace_id, agent_id.as_deref())? != from.agent_id {
        return Err(elsewhere());
    }
    if r.body.event_watch().is_some() {
        return Err(Error::new(Code::NotAllowedNow, "This routine runs when it receives an MCP event."));
    }
    if !hands::owners(&r.hands) {
        return Err(Error::new(Code::NotAllowedNow, "Someone else wrote part of this routine.")
            .recovery("Pause it in Routines, then read it and switch it on yourself."));
    }
    Ok(())
}

fn put(ctx: &Ctx, i: &RoutineOnPage) -> Result<Done> {
    deadline::owner(ctx)?;
    let ws = ctx.workspace()?;
    let pages = pages(&ctx.k)?;
    ctx.write(|tx| {
        let r = super::get(tx, ws, &i.routine_id)?;
        r.check_revision(Some(&i.expected))?;
        fits(&ctx.k, tx, &r, &(pages.origin)(&ctx.k, tx, ws, &i.seen())?)?;
        (pages.approve)(&ctx.k, tx, ws, &i.seen(), &r.id)?;
        Ok(DONE)
    })
}

/// Everything the owner saw still holds: the page, its approval, its chat and the routine.
fn check(k: &Kernel, db: &Connection, ws: &str, i: &RoutineOnPage) -> Result<()> {
    let from = (pages(k)?.approved)(k, db, ws, &i.seen(), &i.routine_id)?;
    let r = super::get(db, ws, &i.routine_id)?;
    r.check_revision(Some(&i.expected))?;
    fits(k, db, &r, &from)
}

async fn run(ctx: &Ctx, i: RoutineFromPage) -> Result<Run> {
    deadline::owner(ctx)?;
    let ws = ctx.workspace()?.to_string();
    let press = i.key.trim();
    if press.is_empty() || press.len() > 100 {
        return Err(Error::invalid("Open the page again, then run the routine."));
    }
    // The page is part of the key, so a press on one page or version never answers for another.
    let request = json!(["page", i.dashboard_id, i.page, i.version, press]).to_string();
    let seen = RoutineOnPage {
        dashboard_id: i.dashboard_id,
        page: i.page,
        version: i.version,
        routine_id: i.routine_id,
        expected: i.expected,
    };
    let (r, before) = ctx.read(|db| {
        let r = super::get(db, &ws, &seen.routine_id)?;
        // Looked for first: the page or routine may have changed since the lost answer.
        let before = tick::requested(ctx, db, &r, &request)?;
        if before.is_none() {
            check(&ctx.k, db, &ws, &seen)?;
        }
        Ok((r, before))
    })?;
    if let Some(run) = before {
        return Ok(run);
    }
    let expected = seen.expected.clone();
    // A first look can take a while. The same check holds inside the write that starts the run.
    let k = ctx.k.clone();
    let guarded = ctx.clone().with_write_check(move |db| check(&k, db, &ws, &seen));
    super::run_now(&guarded, r, Some(&expected), Some(&request)).await
}

pub(crate) fn register(s: &mut Setup) {
    s.ops.add(
        Op::write("routines.put_on_page", "Add a routine to a page").ui_only().owner_only().idempotent(),
        |c: Ctx, i: RoutineOnPage| async move { put(&c, &i) },
    );
    s.ops.add(
        Op::new(Effect::Act, "routines.run_from_page", "Run a routine from a page").ui_only().owner_only(),
        |c: Ctx, i: RoutineFromPage| async move { run(&c, i).await },
    );
}
