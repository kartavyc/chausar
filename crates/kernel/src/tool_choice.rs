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

type GrantCheck = fn(&Connection, &str, &RequestedTool, crate::Ms, &str) -> Result<()>;

/// Read only the named server when checking a saved request. Never start it.
#[derive(Clone, Copy)]
pub struct ToolChoices(pub Lookup, pub GrantCheck);

/// Recheck the work behind a call, including when an approval wakes up later.
pub struct RunTool(pub fn(&Connection, &str, &Actor) -> Result<Option<RequestedTool>>);

/// A cached, classified search. The revision binds the installation, account,
/// definition and effect. A new grant requires a new owner selection.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, JsonSchema)]
pub struct MemoryProviderSource {
    pub revision: String,
    pub title: String,
    pub address: String,
    pub tool: String,
    pub scope: String,
    pub access_id: String,
    pub effect: Effect,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MemoryProviderSearch {
    pub source: String,
    pub query: String,
    pub scope_id: String,
}

/// Only the turn opener supplies this context. Models cannot supply search
/// arguments, request an extra lookup or receive the raw response as a tool.
#[async_trait::async_trait]
pub trait RecallTools: Send + Sync {
    fn sources(&self, db: &Connection, ws: &str) -> Result<Vec<MemoryProviderSource>>;
    async fn search(&self, ctx: &crate::Ctx, search: &MemoryProviderSearch) -> Result<serde_json::Value>;
}

pub struct MemoryProviders(pub std::sync::Arc<dyn RecallTools>);
