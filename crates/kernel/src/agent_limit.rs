//! Host capacity, shared by agent creation and workspace transfers.

use crate::{Actor, Code, Ctx, Effect, Empty, Error, Op, Result, Setup, Tx, base};
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

pub(crate) const KEY: &str = "agents.server_limit";
const DEFAULT_LIMIT: i64 = 100;
const LIMITS: std::ops::RangeInclusive<i64> = 1..=500;

#[derive(Serialize, JsonSchema)]
struct ServerAgentLimit {
    limit: Option<i64>,
    default_limit: i64,
    agent_count: u64,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SetServerAgentLimit {
    /// Null restores the server default.
    #[serde(deserialize_with = "Deserialize::deserialize")]
    limit: Option<i64>,
    /// The saved limit the owner saw before making this change.
    expected_limit: Option<i64>,
}

fn saved(db: &Connection) -> Result<Option<i64>> {
    Ok(base::setting(db, KEY)?.and_then(|v| v.as_i64()).filter(|n| LIMITS.contains(n)))
}

fn count(db: &Connection) -> Result<u64> {
    Ok(db.query_row("SELECT count(*) FROM agents", [], |r| r.get(0))?)
}

/// Archived and paused agents still exist. Reserve one place for each workspace whose built-in
/// lead has yet to be created, so repairing an older workspace never needs a new place.
pub fn occupied(tx: &Tx) -> Result<u64> {
    Ok(tx.query_row(
        "SELECT (SELECT count(*) FROM agents) + (SELECT count(*) FROM workspaces w
           WHERE NOT EXISTS (SELECT 1 FROM agents a WHERE a.workspace_id=w.id AND a.lead=1))",
        [],
        |r| r.get(0),
    )?)
}

/// Use the same write transaction for the check and the change. An existing allocation can be
/// retained after a limit is lowered, including when a workspace move replaces its old copy.
pub fn check_growth(tx: &Tx, before: u64, after: u64) -> Result<()> {
    if after > before && after > saved(tx)?.unwrap_or(DEFAULT_LIMIT) as u64 {
        // Scoped callers can reach this check after approval. Keep host counts and settings private.
        return Err(Error::conflict("This server has reached its agent limit."));
    }
    Ok(())
}

pub fn admit_agent(tx: &Tx) -> Result<()> {
    let before = occupied(tx)?;
    check_growth(tx, before, before + 1)
}

/// Called after creating a workspace in the same transaction, before materializing its lead.
pub fn admit_workspace(tx: &Tx) -> Result<()> {
    let after = occupied(tx)?;
    check_growth(tx, after - 1, after)
}

fn owner(c: &Ctx) -> Result<()> {
    if c.actor == Actor::Owner && c.approval().is_none() {
        Ok(())
    } else {
        Err(Error::new(Code::Denied, "Only the owner can manage the server’s agent limit."))
    }
}

fn status(db: &Connection) -> Result<ServerAgentLimit> {
    Ok(ServerAgentLimit { limit: saved(db)?, default_limit: DEFAULT_LIMIT, agent_count: count(db)? })
}

/// Registered by the agents module, which supplies the agents table.
pub fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("agents.server_limit", "See the server’s agent limit").ui_only().owner_only(),
        |c: Ctx, _: Empty| async move {
            owner(&c)?;
            c.read(status)
        },
    );
    s.ops.add(
        Op::new(Effect::Admin, "agents.set_server_limit", "Change the server’s agent limit").ui_only(),
        |c: Ctx, i: SetServerAgentLimit| async move {
            owner(&c)?;
            if i.limit.is_some_and(|n| !LIMITS.contains(&n)) {
                return Err(Error::invalid("Enter a whole number from 1 to 500."));
            }
            c.write(|tx| {
                if saved(tx)? != i.expected_limit {
                    return Err(Error::conflict("The agent limit changed. Reload it before saving."));
                }
                base::set_setting(tx, KEY, &json!(i.limit))?;
                status(tx)
            })
        },
    );
}
