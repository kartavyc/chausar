//! The routine owns the schedule and the agent owns the provider turn. These hooks
//! connect the two modules without either owning the other's tables.
use crate::{Actor, Kernel, Result, rusqlite::Connection};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CheckInChoice {
    /// The connected account's provider ID, never a display name or credential.
    pub provider_id: String,
    pub model: String,
    /// Only a level offered by this model. Omit for the model's own setting.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
}

pub enum CheckInModel {
    FollowAgent,
    Selected(CheckInChoice),
}

/// Agents checks a selection without starting a model or testing an account.
pub struct ValidateCheckIn(pub fn(&Kernel, &Connection, &str, &CheckInChoice) -> Result<()>);

/// Workflows identifies the actual routine run and verifies the work still matches.
pub struct ResolveCheckIn(pub fn(&Connection, &str, &Actor, crate::Ms) -> Result<Option<CheckInModel>>);

/// Agents owns the dedicated chat for a routine occurrence. The workflow
/// supplies its workspace and run ID. Settle returns true while work remains.
pub struct RoutineThreads {
    pub find: fn(&Connection, &str, &str) -> Result<Option<String>>,
    pub settle: fn(&crate::Tx, &str, &str) -> Result<bool>,
}

/// Where one time a routine ran stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum OccurrenceState {
    Running,
    /// Under way, and waiting for a time, a person, an app or an event.
    Held,
    Done,
    Failed,
    Stopped,
}

pub struct Occurrence {
    pub state: OccurrenceState,
    /// What it reported, or why it did not work. Somebody else's words.
    pub said: Option<String>,
}

pub struct WatchedRoutine {
    pub title: String,
    /// Removed, or its time has passed: nothing more starts by itself.
    pub over: bool,
    pub paused: bool,
    pub next_at: Option<crate::Ms>,
    /// How far its history has come. Times logged after this started later, whatever the clock says.
    pub mark: i64,
}

/// What a chat that waits for a routine needs to know. Workflows answers; it owns the records.
pub struct RoutineWatch {
    pub routine: fn(&Connection, &str, &str) -> Result<Option<WatchedRoutine>>,
    /// The time to follow, never a test one and none of `seen`: one still under way or started by the
    /// agent run `asked_by`, else, with a mark, the first that started after it.
    #[allow(clippy::type_complexity)]
    pub follow: fn(&Connection, &str, &str, &str, Option<i64>, &[String]) -> Result<Option<String>>,
    pub occurrence: fn(&Connection, &str, &str, &str) -> Result<Option<Occurrence>>,
}
