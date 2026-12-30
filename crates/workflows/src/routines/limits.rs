//! An account limit is independent of time missed while the engine was off.
use super::RoutineBody;
use crate::engine::store::{self, Mode, Run, Source};
use chausar_kernel::{Code, Error, Ms, Result, rusqlite::Connection, shown::Shown};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RoutineLimitPolicy {
    #[default]
    Wait,
    Skip,
}

impl RoutineLimitPolicy {
    // Keep hashes of pre-policy routines, including approved work, byte-for-byte stable.
    pub(super) fn is_wait(&self) -> bool {
        *self == Self::Wait
    }
}

impl RoutineBody {
    pub(super) fn skips_limits(&self) -> bool {
        self.schedule.at.is_none() && self.limit_policy == RoutineLimitPolicy::Skip
    }

    pub(crate) fn limit_line(&self) -> Option<Shown> {
        self.skips_limits().then(|| {
            Shown::new(
                "Account usage limit",
                "If the account reaches its usage limit, skip this run and keep the next scheduled time.",
            )
        })
    }
}

// Only a provider can report a temporary account limit. An empty balance with
// no future reset still needs the existing account recovery and pause rules.
pub(crate) fn temporary_limit(error: &Error, now: Ms) -> bool {
    let Some(data) = &error.data else { return false };
    data["provider"].as_str().is_some_and(|id| !id.is_empty())
        && (error.code == Code::RateLimited
            || error.code == Code::BudgetExceeded && data["retry_at"].as_i64().is_some_and(|at| at > now))
}

// The decision belongs to the admitted occurrence. A later edit cannot change
// an in-flight turn, and ordinary workflow input cannot opt into this rule.
pub(crate) fn skips_limits(run: &Run) -> bool {
    run.routine_id.is_some()
        && run.workflow_id.is_none()
        && run.mode == Mode::Live
        && run.cause.source == Source::Schedule
        && run.cause.by == "system:routines"
        && run.input["limit_policy"] == "skip"
}

pub(super) fn skip_agent_wait(db: &Connection, ws: &str, id: &str) -> Result<bool> {
    let run = store::run(db, id)?;
    Ok(run.workspace_id == ws && skips_limits(&run))
}
