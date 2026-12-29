//! Shared boundary between routine scheduling and the configured MCP connection.

use crate::policy::{self, Question, Rule};
use crate::rusqlite::Connection;
use crate::{Autonomy, Code, Ctx, Effect, Error, Facts, Ms, Result, Tx};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

pub const POLL: &str = "mcp.events_poll";
pub const MAX_EVENTS: usize = 10;
pub const LOOKBACK_DAYS: i64 = 2;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct McpEventWatch {
    pub server_id: String,
    pub name: String,
    pub arguments: Map<String, Value>,
    /// The connection and event definition the owner selected.
    pub connection: String,
    pub definition: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PollAt {
    pub id: String,
    pub at: Ms,
}

#[derive(PartialEq)]
pub struct DueWatch {
    pub watch: McpEventWatch,
    /// When the owner switched the routine on, even before the first successful poll.
    pub anchor: Ms,
}

/// Only the scheduler can resolve a poll. Its callback checks the actor and due slot.
pub struct ResolveWatch(pub fn(&Ctx, &Connection, &PollAt) -> Result<DueWatch>);
/// Connect checks the live connection and policy, including under the run's writer lock.
/// Returns a local source fingerprint for matching handled IDs across fresh reviews.
pub struct EventAccess(pub fn(&Ctx, &Tx, &McpEventWatch) -> Result<String>);
/// Show the configured destination before the owner switches on recurring reads.
pub struct EventDestination(pub fn(&Connection, &str, &McpEventWatch) -> Result<String>);

#[derive(Default, Serialize, Deserialize)]
pub struct Progress {
    pub watch: String,
    /// Kept inside the Vault. Older checkpoints are valid only for their exact watch.
    #[serde(default)]
    pub source: Option<String>,
    pub cursor: Option<String>,
    /// Fingerprints of recently consumed positions, including intermediate pages.
    #[serde(default)]
    pub consumed: Vec<String>,
    #[serde(default)]
    pub checked_at: Option<Ms>,
    pub seen: Vec<String>,
    pub after: Ms,
}

#[derive(Serialize, Deserialize)]
pub struct Batch {
    pub cursor: Option<String>,
    pub consumed: Vec<String>,
    pub events: Vec<Event>,
    pub gap: bool,
    pub delay: Ms,
}

#[derive(Serialize, Deserialize)]
pub struct Event {
    pub key: String,
    pub timestamp: String,
    pub data: Value,
}

pub fn progress_key(id: &str) -> String {
    format!("routine:{id}:mcp_event")
}

pub fn watch_key(watch: &McpEventWatch) -> Result<String> {
    use sha2::{Digest, Sha256};
    Ok(hex::encode(Sha256::digest(serde_json::to_vec(watch)?)))
}

/// Fetches never consume an allowance. Recheck without opening a new approval when
/// an in-flight reply is about to advance the cursor or start work.
pub fn permit(ctx: &Ctx, tx: &Tx, facts: &Facts) -> Result<()> {
    if ctx
        .actor
        .reach()
        .and_then(|r| r.tools.as_ref())
        .is_some_and(|tools| !tools.iter().any(|tool| policy::matches_tool(tool, POLL)))
    {
        return Err(refused());
    }
    let ws = ctx.workspace()?;
    if crate::hold::is_held(tx, ws)? {
        return Err(crate::hold::asleep(ws));
    }
    let q = Question {
        workspace_id: ws,
        agent_id: ctx.actor.agent_id(),
        workflow_id: ctx.actor.workflow_id(),
        authors: &ctx.hands(tx)?,
        tool: POLL,
        usual: Effect::Fetch,
        effect: Effect::Fetch,
        facts,
        // Fetch is allowed at every autonomy level unless a rule restricts it.
        autonomy: Autonomy::Suggest,
        timezone: "UTC",
    };
    if policy::decide(tx, &q)?.rule == Rule::Allow { Ok(()) } else { Err(refused()) }
}

fn refused() -> Error {
    Error::new(Code::Denied, "The current rules do not allow this routine to read MCP events.")
}
