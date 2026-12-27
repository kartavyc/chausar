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
