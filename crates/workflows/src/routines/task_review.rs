//! Task review is an opt-in use of an ordinary recurring agent check-in.
use super::{OnlyIf, RoutineAction, RoutineBody, RoutineCheck, RoutineSave, ai, get};
use crate::def::CatchUp;
use crate::engine::store::{self, Mode, Run, Source};
use chausar_kernel::check_in::TASK_REVIEW_CHECK;
use chausar_kernel::{Actor, Code, Ctx, Error, Ms, Result, rusqlite::Connection};
use serde_json::Value;

pub(super) fn is_check(check: Option<&RoutineCheck>) -> bool {
    check.and_then(|c| c.op.as_deref()).map(str::trim) == Some(TASK_REVIEW_CHECK)
}

fn agent(body: &RoutineBody) -> Option<&str> {
    if !is_check(body.check.as_ref()) {
        return None;
    }
    match &body.action {
        RoutineAction::Agent { agent_id: Some(id), conversation_id: None, .. } => Some(id),
        _ => None,
    }
}

pub(super) fn validate(body: &RoutineBody) -> Result<()> {
    let Some(check) = body.check.as_ref().filter(|c| is_check(Some(c))) else { return Ok(()) };
    let daily = body.schedule.cron.as_ref().is_some_and(|cron| {
        let fields: Vec<_> = cron.split_whitespace().collect();
        matches!(fields.as_slice(), [minute, hour, "*", "*", "*"]
            if minute.parse::<u8>().is_ok_and(|n| n < 60) && hour.parse::<u8>().is_ok_and(|n| n < 24))
    });
    let target = agent(body).filter(|id| id.starts_with("agt_"));
    if !daily
        || body.schedule.at.is_some()
        || body.schedule.crons.is_some()
        || body.schedule.every.is_some()
        || body.catch_up != CatchUp::Skip
        || !body.quiet
        || body.ends_at.is_some()
        || body.telegram_reply.is_some()
        || target.is_none()
        || check.input.len() != 1
        || check.input.get("agent_id").and_then(Value::as_str) != target
        || check.only_if != OnlyIf::NotEmpty
        || check.query.is_some()
        || check.script.is_some()
        || check.mcp_event.is_some()
        || check.look_at.is_some()
        || !check.filter.is_empty()
        || !check.relative_dates.is_empty()
    {
        return Err(Error::invalid("Set up task review as a quiet daily check-in for one agent."));
    }
    Ok(())
}

pub(super) fn authorise(c: &Ctx, db: &Connection, input: &RoutineSave) -> Result<()> {
    let ws = c.workspace()?;
    let old = input.id.as_deref().map(|id| get(db, ws, id)).transpose()?;
    if !is_check(input.body.check.as_ref()) && !old.as_ref().is_some_and(|r| is_check(r.body.check.as_ref()))
    {
        return Ok(());
    }
    super::deadline::owner(c)?;
    if !crate::hands::package(input.origin.as_deref()).is_empty() {
        return Err(Error::new(Code::Denied, "Only the owner can do this directly."));
    }
    if let Some(agent) = agent(&input.body) {
        let duplicate: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM routines WHERE workspace_id=?1 AND id<>coalesce(?2,'')
                 AND state NOT IN ('finished','removed') AND trim(body->>'$.check.op')=?3
                 AND body->>'$.do.agent_id'=?4)",
            chausar_kernel::rusqlite::params![ws, input.id, TASK_REVIEW_CHECK, agent],
            |row| row.get(0),
        )?;
        if duplicate {
            return Err(Error::conflict("This agent already has a daily task review."));
        }
    }
    Ok(())
}

pub(crate) fn occurrence(db: &Connection, run: &Run) -> Result<bool> {
    if run.input["check"]["task_review"].as_bool() != Some(true) {
        return Ok(false);
    }
    let Some(id) = &run.routine_id else { return Ok(false) };
    Ok(is_check(get(db, &run.workspace_id, id)?.body.check.as_ref()))
}

pub(super) fn resolve(db: &Connection, ws: &str, actor: &Actor, now: Ms) -> Result<Option<String>> {
    let Actor::Workflow { workflow_id, run_id, step: Some(step), reach, .. } = actor else {
        return Ok(None);
    };
    if step != "work" || !workflow_id.starts_with("rtn_") {
        return Ok(None);
    }
    let r = get(db, ws, workflow_id)?;
    let Some(agent) = agent(&r.body) else { return Ok(None) };
    validate(&r.body)?;
    let run = store::run(db, run_id)?;
    if reach.is_some()
        || !r.hands.is_empty()
        || !run.hands.is_empty()
        || run.mode != Mode::Live
        || !matches!(run.cause.source, Source::Schedule | Source::Manual | Source::Test)
        || ai::resolve(db, ws, actor, now)?.is_none()
    {
        return Err(ai::changed());
    }
    Ok(Some(agent.to_owned()))
}
