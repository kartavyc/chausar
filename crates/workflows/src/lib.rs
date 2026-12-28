//! Workflows as data, the durable executor that runs them, what sets them off, and routines.
//!
//! Read `def` for the shape, `graph` for which step comes next, `engine` for how a run survives
//! anything, then `trigger` and `routines`. The operations in `ops` are the only way in.

pub mod address;
pub mod code;
pub mod compare;
mod data_ports;
pub mod def;
pub mod diff;
pub mod engine;
pub mod events;
pub mod expr;
pub mod fixed;
pub mod forget;
pub mod graph;
pub mod hands;
pub mod hooks;
pub mod http;
pub mod library;
pub mod machines;
pub mod ops;
mod portable;
pub mod routines;
pub mod schedule;
pub mod shape;
mod step_ai;
pub mod trigger;
pub mod validate;
pub mod waking;

pub use hooks::Hooks;

use chausar_kernel::{Kernel, Migration, Module, Result, Setup};

pub const MIGRATIONS: &[Migration] = &[
    Migration { module: "workflows", version: 1, sql: include_str!("schema.sql") },
    Migration { module: "workflows", version: 2, sql: include_str!("drafts.sql") },
    Migration { module: "workflows", version: 3, sql: include_str!("draft_waits.sql") },
    Migration { module: "workflows", version: 4, sql: include_str!("hands.sql") },
    Migration { module: "workflows", version: 5, sql: include_str!("routines/history.sql") },
];

/// Workflows and routines. Its web addresses are served by `Hooks`.
#[derive(Default)]
pub struct Workflows;

#[async_trait::async_trait]
impl Module for Workflows {
    fn name(&self) -> &'static str {
        "workflows"
    }
    fn migrations(&self) -> Vec<Migration> {
        MIGRATIONS.to_vec()
    }
    fn pause_workspace(&self, tx: &chausar_kernel::Tx, ws: &str) -> Result<u32> {
        waking::pause(tx, ws)
    }
    fn resume_workspace(&self, tx: &chausar_kernel::Tx, ws: &str) -> Result<()> {
        routines::skip_missed(tx, ws)?;
        trigger::skip_missed(tx, ws)
    }
    fn waking(
        &self,
        c: &chausar_kernel::rusqlite::Connection,
        ws: &str,
    ) -> Result<Option<Vec<chausar_kernel::hold::Waking>>> {
        waking::waking(c, ws).map(Some)
    }
    fn wake(&self, tx: &chausar_kernel::Tx, ws: &str, keep: &chausar_kernel::hold::Keep) -> Result<()> {
        waking::wake(tx, ws, keep)
    }
    fn register(&self, s: &mut Setup) {
        s.provide(std::sync::Arc::new(chausar_kernel::inbox_files::WorkflowFiles(engine::incoming::files)));
        s.provide(std::sync::Arc::new(chausar_kernel::kernel::WorkflowSender(engine::incoming::author)));
        s.provide(std::sync::Arc::new(chausar_kernel::kernel::WorkflowForm(engine::perform::form)));
        ops::register(s);
        engine::jobs::register(s);
        trigger::register(s);
        routines::register(s);
        s.provide(std::sync::Arc::new(chausar_server::RoutineCalendar(routines::week::calendar::document)));
    }
    async fn start(&self, k: &Kernel) -> Result<()> {
        k.db().write_as("system:routines", routines::deadline::recover)?;
        trigger::start_tidying(k)?;
        // An answer may have come while nothing was listening. Looking again costs nothing.
        for key in k.db().read(ops::runs::waiting_keys)? {
            if let Err(e) = engine::jobs::heard(k, &key) {
                tracing::error!(key, error = ?e, "could not look again at a waiting step");
            }
        }
        Ok(())
    }
    fn forget(
        &self,
        tx: &chausar_kernel::Tx,
        f: &chausar_kernel::Forget,
    ) -> Result<Option<Vec<chausar_kernel::Kept>>> {
        forget::forget(tx, f).map(Some)
    }
}
