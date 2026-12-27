//! Durable private and shared computers on an operator-configured remote provider.

mod idle;
mod lifecycle;
mod operations;
mod provider;
mod recovery;
#[cfg(test)]
mod tests;
mod transfer;

pub use lifecycle::{request_stop, schedule};
pub use provider::{
    Backend, Location, Phase, Provider, RecoveryAction, RecoveryCondition, RecoveryStatus, Request, Response,
    Snapshot, Status, Target,
};

use chausar_kernel::{Error, Kernel, Ms, Result, Setup};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

chausar_kernel::machine! {
    /// The compute can stop while its assigned disk stays with the same owner.
    Machine: "computer_machine" on "computer_machines";
    states State {
        Queued = "queued" ("Waiting to start the remote computer."),
        Starting = "starting" ("Waiting for the remote computer to start."),
        Running = "running" ("The remote computer is running."),
        Stopping = "stopping" ("Waiting for the remote computer to stop."),
        Stopped = "stopped" ("Compute is stopped and its disk is kept."),
    }
    events Event {
        Start = "start", Ready = "ready", Stop = "stop", Stopped = "stopped", Retry = "retry",
        Repair = "repair", Restore = "restore"
    }
    Queued: Start => Starting, Stop => Stopping, Repair => Starting, Restore => Stopping;
    Starting: Ready => Running, Stop => Stopping, Repair => Starting, Restore => Stopping;
    Running: Stop => Stopping, Repair => Starting, Restore => Stopping;
    Stopping: Stopped => Stopped, Stop => Stopping, Repair => Starting, Restore => Stopping;
    Stopped: Retry => Queued, Repair => Starting, Restore => Stopping;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    Private,
    Shared,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Metering {
    #[default]
    Unknown,
    Running,
    Always,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct Record {
    pub id: String,
    pub workspace_id: String,
    pub scope: Scope,
    pub agent_id: Option<String>,
    #[serde(skip)]
    pub backend_id: String,
    #[serde(skip)]
    pub generation: u64,
    pub state: State,
    pub created_at: Ms,
    pub updated_at: Ms,
    pub running_since: Option<Ms>,
    pub last_used_at: Option<Ms>,
    pub metering: Metering,
    pub provider_active: Option<bool>,
    #[serde(skip)]
    pub disk_seen: bool,
    pub disk_used_bytes: Option<i64>,
    pub disk_free_bytes: Option<i64>,
    pub error: Option<String>,
    pub recovery_pending: bool,
    #[serde(skip)]
    pub(super) recovery_work: Option<String>,
}

impl Record {
    // Only a generation loaded from a nonnegative SQLite integer can own this lease.
    fn sql_generation(&self) -> rusqlite::Result<i64> {
        i64::try_from(self.generation).map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))
    }

    pub fn target(&self) -> Target {
        Target {
            id: self.id.clone(),
            workspace_id: self.workspace_id.clone(),
            scope: self.scope,
            agent_id: self.agent_id.clone(),
        }
    }
}

pub(super) fn row(r: &rusqlite::Row) -> rusqlite::Result<Record> {
    let recovery_work: Option<String> = r.get("recovery_work")?;
    Ok(Record {
        id: r.get("id")?,
        workspace_id: r.get("workspace_id")?,
        scope: chausar_kernel::enum_col(r, "scope")?,
        agent_id: r.get("agent_id")?,
        backend_id: r.get("backend_id")?,
        generation: u64::try_from(r.get::<_, i64>("generation")?).map_err(|e| {
            rusqlite::Error::FromSqlConversionFailure(
                r.as_ref().column_index("generation").unwrap_or_default(),
                rusqlite::types::Type::Integer,
                Box::new(e),
            )
        })?,
        state: chausar_kernel::enum_col(r, "state")?,
        created_at: r.get("created_at")?,
        updated_at: r.get("updated_at")?,
        running_since: r.get("running_since")?,
        metering: chausar_kernel::enum_col(r, "metering")?,
        provider_active: r.get("provider_active")?,
        last_used_at: r.get("last_used_at")?,
        disk_seen: r.get("disk_seen")?,
        disk_used_bytes: r.get("disk_used_bytes")?,
        disk_free_bytes: r.get("disk_free_bytes")?,
        error: r.get("error")?,
        recovery_pending: recovery_work.is_some(),
        recovery_work,
    })
}

pub(super) fn lookup(db: &Connection, ws: &str, id: &str) -> Result<Option<Record>> {
    Ok(db
        .query_row("SELECT * FROM computer_machines WHERE workspace_id=? AND id=?", params![ws, id], row)
        .optional()?)
}

pub fn get(db: &Connection, ws: &str, id: &str) -> Result<Record> {
    lookup(db, ws, id)?.ok_or_else(|| Error::not_found("remote computer", id))
}

pub(super) fn unavailable() -> Error {
    Error::unavailable("The remote computer provider is unavailable.")
        .recovery("Ask the engine administrator to check the remote computer provider.")
}

fn backend(k: &Kernel) -> Result<Arc<Backend>> {
    k.ext::<Backend>().ok_or_else(unavailable)
}

pub fn same_backend(k: &Kernel, record: &Record) -> Result<Arc<Backend>> {
    let driver = backend(k)?;
    if driver.identity() != record.backend_id {
        return Err(Error::unavailable("This computer’s original provider is unavailable.")
            .recovery("Restore the original remote computer provider on this engine."));
    }
    Ok(driver)
}

pub(super) fn register(s: &mut Setup) {
    if let Some(driver) = provider::CommandProvider::configured() {
        s.provide(Arc::new(Backend::new(Arc::new(driver))));
    }
    s.machine::<Machine>();
    s.job(lifecycle::JOB, lifecycle::Worker);
    s.subscribe("computer.remote_authority", &["holds", "workspaces", "agents"], lifecycle::AuthorityChanged);
    operations::register(s);
    recovery::register(s);
    transfer::register(s);
}

pub(super) fn start(k: &Kernel) -> Result<()> {
    lifecycle::start(k)
}
