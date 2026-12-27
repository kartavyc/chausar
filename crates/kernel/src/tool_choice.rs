//! Optional, account-specific tool requests. Connections own availability,
//! agents own run scope. A choice never supplies credentials or permission.
use crate::{Actor, Effect, Error, Result};
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RequestedTool {
    pub agent_id: String,
    pub server_id: String,
    pub tool: String,
    pub access_id: String,
    pub effect: Effect,
}

pub fn changed() -> Error {
    Error::conflict("This tool, account or agent’s access changed. Choose the tool again before sending.")
}

type Lookup = fn(&Connection, &str, &str, Option<&str>) -> Result<Vec<RequestedTool>>;

/// Read only the named server when checking a saved request. Never start it.
#[derive(Clone, Copy)]
pub struct ToolChoices(pub Lookup);

/// Recheck the work behind a call, including when an approval wakes up later.
pub struct RunTool(pub fn(&Connection, &str, &Actor) -> Result<Option<RequestedTool>>);
