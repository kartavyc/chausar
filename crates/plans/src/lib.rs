//! From the first conversation to work that runs (`docs/design/first-conversation.md`).
//!
//! - `profile`: what we know about the person, each fact with where it comes from.
//! - `option`: ways to earn, with the sum worked out and every version kept.
//! - `plan`: the plan itself, its versions, its week; `switch`: from plan to work.
//! - `skill`: how a good adviser behaves, given to the lead agent.
//! - `ground`, `said`, `honest`, `words`, `figures`, `sensitive`: what a model says is checked here:
//!   quotes, opened pages, numbers, promises.
//!
//! A model talks and proposes. Nothing it wrote becomes a fact, a figure or a running thing without
//! passing through the operations in here.

mod diff;
mod figures;
mod forget;
mod ground;
mod honest;
mod option;
mod plan;
mod playbook;
mod profile;
mod said;
mod sensitive;
mod skill;
mod switch;
mod words;

use chausar_kernel::hold::{Keep, Waking};
use chausar_kernel::rusqlite::Connection;
use chausar_kernel::{Forget, Kept, Kernel, Migration, Module, Result, Setup, Tx};

pub const MIGRATIONS: &[Migration] = &[
    Migration { module: "plans", version: 1, sql: include_str!("schema.sql") },
    Migration { module: "plans", version: 2, sql: include_str!("schema_2.sql") },
    Migration { module: "plans", version: 3, sql: include_str!("schema_3.sql") },
];

/// The plans module. Add it to the engine assembly.
pub struct Plans;

#[async_trait::async_trait]
impl Module for Plans {
    fn name(&self) -> &'static str {
        "plans"
    }
    fn migrations(&self) -> Vec<Migration> {
        MIGRATIONS.to_vec()
    }
    fn register(&self, s: &mut Setup) {
        profile::register(s);
        option::register(s);
        plan::register(s);
        switch::register(s);
        skill::register(s);
    }
    async fn start(&self, k: &Kernel) -> Result<()> {
        switch::resume(k)?;
        skill::all(k).await
    }
    /// Nothing of a plan starts by itself in a workspace that arrived: what it made is named by the
    /// modules that own it, and one that was being switched on needs a new yes.
    fn waking(&self, _: &Connection, _: &str) -> Result<Option<Vec<Waking>>> {
        Ok(Some(vec![]))
    }
    fn wake(&self, tx: &Tx, ws: &str, _: &Keep) -> Result<()> {
        switch::arrived(tx, ws)
    }
    fn forget(&self, tx: &Tx, f: &Forget) -> Result<Option<Vec<Kept>>> {
        forget::forget(tx, f).map(Some)
    }
}
