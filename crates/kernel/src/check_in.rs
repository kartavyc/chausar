//! The routine owns the schedule and the agent owns the provider turn. These hooks
//! connect the two modules without either owning the other's tables.
use crate::{Actor, Kernel, Result, rusqlite::Connection};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Engine-owned provider metadata kept in installation settings.
pub const SIGN_IN_EXPIRY_PREFIX: &str = "providers.sign_in_expiry:";

pub struct ScheduledAgent {
    pub id: String,
    pub agent_id: Option<String>,
    pub conversation_id: Option<String>,
    pub choice: Option<CheckInChoice>,
    pub next_at: crate::Ms,
    pub ends_at: Option<crate::Ms>,
    pub once: bool,
}

/// Workflows supplies scheduled agent calls whose routines can still start.
pub struct ScheduledAgents {
    pub list: fn(&Connection, &str, crate::Ms) -> Result<Vec<ScheduledAgent>>,
    /// The first scheduled occurrence at or after this time, for a repeating routine.
    pub next: fn(&Connection, &str, &str, crate::Ms) -> Result<Option<crate::Ms>>,
}

pub struct ModelSignInNotice {
    pub provider_id: String,
    pub provider_name: String,
    pub revision: String,
    pub from: crate::Ms,
}

/// Agents resolves the providers actually used by those routines. The claim
/// rechecks the same selection under the writer lock before recording delivery.
pub struct ModelSignInNotices {
    pub list: fn(&Kernel, &Connection, &str, crate::Ms) -> Result<Vec<ModelSignInNotice>>,
    /// None when it cannot be shown now, false when it was already shown.
    pub claim: fn(&Kernel, &crate::Tx, &str, &str) -> Result<Option<bool>>,
}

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
    /// A published workflow pins the connected account reviewed for this step.
    ReviewedStep(CheckInChoice, String),
}

/// Agents checks a selection without starting a model or testing an account.
pub struct ValidateCheckIn(pub fn(&Kernel, &Connection, &str, &CheckInChoice) -> Result<()>);

/// Opaque local identity of the connected client, account and workspace grant.
pub struct StepAiRevision(pub fn(&Kernel, &Connection, &str, &CheckInChoice) -> Result<String>);

/// Workflows identifies the actual routine run and verifies the work still matches.
pub struct ResolveCheckIn(pub fn(&Connection, &str, &Actor, crate::Ms) -> Result<Option<CheckInModel>>);

/// Workflows confirms whether this scheduled occurrence should end on a provider limit.
pub struct SkipRoutineLimit(pub fn(&Connection, &str, &str) -> Result<bool>);

/// The preliminary check returns only readiness. The agent reads the work at dispatch.
pub const TASK_REVIEW_CHECK: &str = "tasks.check_in_ready";

/// Workflows confirms that this occurrence still belongs to an opted-in task review.
pub struct ResolveTaskReview(pub fn(&Connection, &str, &Actor, crate::Ms) -> Result<Option<String>>);

/// Agents checks an existing report chat and the requested agent (or workspace
/// lead) in the transaction switching a routine on, without opening a new chat.
pub struct ValidateRoutineDestination(pub fn(&crate::Tx, &str, &str, Option<&str>) -> Result<()>);

/// Agents owns the dedicated chat for a routine occurrence. The workflow
/// supplies its workspace and run ID. Settle returns true while work remains.
pub struct RoutineThreads {
    pub find: fn(&Connection, &str, &str) -> Result<Option<String>>,
    /// Confirm an actual ask in a pre-existing chat. Never use this for thread
    /// cleanup, handoffs or forwarding a reply.
    pub reported_in: fn(&Connection, &str, &str, &str, &str) -> Result<bool>,
    pub settle: fn(&crate::Tx, &str, &str) -> Result<bool>,
    /// Fixed guidance when this occurrence tried to ask for private input.
    pub private_input: fn(&Connection, &str, &str) -> Result<Option<&'static str>>,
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
    /// May this occurrence still receive a question answer on this keyed agent run?
    pub question: fn(&Connection, &str, &Actor, &str, &str) -> Result<bool>,
}

/// Agents names the owner's own open chat with this one agent that a run worked in. None when the
/// run, the chat or the agent is gone, put away or shared, and for channels, side and work threads.
/// Takes the workspace, the run and its agent.
pub struct PrivateChat(pub fn(&Connection, &str, &str, &str) -> Result<Option<String>>);

/// A page of a dashboard, in the version that was on screen.
pub struct PageSeen<'a> {
    pub dashboard: &'a str,
    pub page: &'a str,
    pub version: u32,
}

/// Who made a page, and in which private chat.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PageOrigin {
    pub agent_id: String,
    pub conversation_id: String,
}

/// Dashboards owns its pages and the buttons the owner approved on them. Workflows owns routines
/// and judges whether one fits. Each function refuses a page that is not the newest version.
pub struct PageRoutines {
    pub origin: fn(&Kernel, &Connection, &str, &PageSeen) -> Result<PageOrigin>,
    /// Keep the owner's approval of a routine on exactly this version.
    pub approve: fn(&Kernel, &crate::Tx, &str, &PageSeen, &str) -> Result<()>,
    /// The origin of the page, when this routine was approved on this very version of it.
    pub approved: fn(&Kernel, &Connection, &str, &PageSeen, &str) -> Result<PageOrigin>,
}
