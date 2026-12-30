//! A client request spends a place only if admission and its work commit together.

use chausar_kernel::rusqlite::{Connection, params};
use chausar_kernel::{Code, Ctx, DONE, Effect, Error, HOUR, Ms, Op, Result, Setup, Tx};
use schemars::JsonSchema;
use serde::Deserialize;

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SetClientRequestLimit {
    per_hour: u32,
    expected_per_hour: u32,
}

pub(crate) fn limit(db: &Connection) -> Result<u32> {
    Ok(db.query_row("SELECT per_hour FROM client_request_limit WHERE singleton=1", [], |r| r.get(0))?)
}

/// Agents resolves the saved routine's target, including an omitted agent or a name.
pub struct RoutineScriptAgent(pub fn(&Connection, &str, Option<&str>) -> Result<String>);

/// Check before running a routine's preliminary read. Admission rechecks in the write transaction.
pub fn check_client_request(db: &Connection, agent: &str, now: Ms) -> Result<()> {
    crate::script_access::Policy::read(db)?.require(agent)?;
    let used: u32 = db.query_row(
        "SELECT count(*) FROM client_requests WHERE agent_id=? AND accepted_at>?",
        params![agent, now.saturating_sub(HOUR)],
        |r| r.get(0),
    )?;
    if used >= limit(db)? {
        return Err(Error::new(
            Code::RateLimited,
            "This agent has reached its hourly limit for local scripts.",
        )
        .recovery("Try again later or change the limit in client key settings."));
    }
    Ok(())
}

/// Shared by MCP, model API and local routine scripts for the same agent.
pub fn admit_client_request(tx: &Tx, agent: &str) -> Result<()> {
    check_client_request(tx, agent, tx.now)?;
    tx.execute("DELETE FROM client_requests WHERE accepted_at<=?", [tx.now.saturating_sub(HOUR)])?;
    tx.execute("INSERT INTO client_requests(agent_id,accepted_at) VALUES (?,?)", params![agent, tx.now])?;
    Ok(())
}

pub(crate) fn register(s: &mut Setup) {
    s.ops.add(
        Op::new(
            Effect::Admin,
            "devices.set_client_request_limit",
            "Set the hourly request limit for local scripts",
        )
        .ui_only()
        .owner_only(),
        |c: Ctx, input: SetClientRequestLimit| async move {
            if !c.is_host_owner() || c.approval().is_some() {
                return Err(Error::new(
                    Code::Denied,
                    "Only the owner on this computer can manage client keys.",
                ));
            }
            if !matches!(input.per_hour, 30 | 60 | 120 | 300 | 1000) {
                return Err(Error::invalid("Choose 30, 60, 120, 300 or 1,000 requests an hour."));
            }
            c.write(|tx| {
                if tx.execute(
                    "UPDATE client_request_limit SET per_hour=? WHERE singleton=1 AND per_hour=?",
                    params![input.per_hour, input.expected_per_hour],
                )? == 0
                {
                    return Err(Error::conflict("The hourly limit changed. Reload before saving."));
                }
                super::devices::model_keys::changed(tx, "limit_changed", "per_hour")?;
                Ok(DONE)
            })
        },
    );
}
