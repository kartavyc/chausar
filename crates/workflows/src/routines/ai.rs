//! An account is chosen for one recurring prompt. A routine still runs through
//! the normal workflow actor, the normal agents.ask operation and its limits.
use super::{RoutineAction, RoutineBody, RoutineSave, RoutineState, get};
use crate::engine::store::{self, Mode, Source};
use crate::hands;
use chausar_kernel::check_in::{CheckInChoice, CheckInModel, ValidateCheckIn};
use chausar_kernel::rusqlite::Connection;
use chausar_kernel::shown::Shown;
use chausar_kernel::{Actor, Code, Ctx, Error, Result};

impl RoutineBody {
    pub(super) fn is_check_in(&self) -> bool {
        self.schedule.at.is_none()
            && matches!(self.action, RoutineAction::Agent { conversation_id: None, .. })
    }

    pub(crate) fn choice(&self) -> Option<&CheckInChoice> {
        match &self.action {
            RoutineAction::Agent { choice, .. } => choice.as_ref(),
            _ => None,
        }
    }

    pub(super) fn work_hash(&self) -> Result<String> {
        let mut work = self.clone();
        if let RoutineAction::Agent { choice, .. } = &mut work.action {
            *choice = None;
        }
        work.hash()
    }
}

pub(crate) fn shown(pick: &CheckInChoice) -> Shown {
    let CheckInChoice { provider_id, model, effort } = pick;
    match effort {
        Some(level) => Shown::new(
            "AI for this check-in",
            format!("AI account {provider_id}, model {model}, thinking level {level}."),
        ),
        None => Shown::new(
            "AI for this check-in",
            format!("AI account {provider_id}, model {model}, usual thinking level."),
        ),
    }
}

/// Protect removing or replacing a selection too, even on a paused draft.
pub(crate) fn authorise(ctx: &Ctx, db: &Connection, i: &RoutineSave) -> Result<()> {
    super::deadline::authorise(ctx, db, i)?;
    // An install may execute under the owner's actor with a playbook's input.
    if hands::is_owner(&ctx.actor)
        && ctx.approval().is_none()
        && hands::package(i.origin.as_deref()).is_empty()
    {
        return Ok(());
    }
    let selected = match &i.id {
        Some(id) => get(db, ctx.workspace()?, id)?.body.choice().is_some(),
        None => false,
    };
    if selected || i.body.choice().is_some() {
        return Err(Error::new(Code::Denied, "Only the owner can change a check-in with its own AI."));
    }
    Ok(())
}

pub(crate) fn validate(ctx: &Ctx, db: &Connection, body: &RoutineBody) -> Result<()> {
    let Some(pick) = body.choice() else { return Ok(()) };
    if !body.is_check_in() {
        return Err(Error::invalid("Choose an AI only for a recurring check-in outside a chat."));
    }
    let check = ctx
        .k
        .ext::<ValidateCheckIn>()
        .ok_or_else(|| Error::missing("provider", "No AI provider is set up."))?;
    check.0(&ctx.k, db, ctx.workspace()?, pick)
}

pub(super) fn changed() -> Error {
    Error::conflict("This check-in changed before it could start.")
        .recovery("Review the check-in and run it again.")
}

/// Called once the agent actually has a turn. An edited prompt, destination,
/// check or schedule must never redirect queued data to another account.
pub(super) fn resolve(
    db: &Connection,
    ws: &str,
    actor: &Actor,
    now: chausar_kernel::Ms,
) -> Result<Option<CheckInModel>> {
    let Actor::Workflow { workflow_id, run_id, step: Some(step), .. } = actor else { return Ok(None) };
    if step != "work" || !workflow_id.starts_with("rtn_") {
        return Ok(None);
    }
    let run = store::run(db, run_id)?;
    if run.workspace_id != ws
        || run.routine_id.as_ref() != Some(workflow_id)
        || run.mode != Mode::Live
        || run.workflow_id.is_some()
        || !matches!(run.state, crate::machines::RunState::Running | crate::machines::RunState::Waiting)
    {
        return Err(changed());
    }
    // A routine in a chat has no model override. Its original occurrence
    // must still be live, including while a saved session waits to reopen.
    let r = get(db, ws, workflow_id)?;
    super::deadline::check_start(&r, now)?;
    let Some(hash) = run.input.get("check_in_hash") else { return Ok(None) };
    let matches = match run.cause.source {
        Source::Schedule => {
            matches!(r.state, RoutineState::Active | RoutineState::Failing)
                && hash.as_str() == Some(&r.body.work_hash()?)
        }
        Source::Manual | Source::Test => r.state != RoutineState::Removed && hash.as_str() == Some(&r.hash),
        _ => false,
    };
    if !matches || !r.body.is_check_in() {
        return Err(changed());
    }
    Ok(Some(match r.body.choice() {
        Some(pick) => CheckInModel::Selected(pick.clone()),
        None => CheckInModel::FollowAgent,
    }))
}
