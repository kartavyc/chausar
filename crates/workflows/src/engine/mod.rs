//! The durable executor.
//!
//! - `store`: rows of the journal.
//! - `data`: the values a step may use.
//! - `flow`: every decision, one transaction at a time.
//! - `start`: new runs, room for them, children.
//! - `perform`: steps that reach beyond the database.
//! - `jobs`: what wakes a run up.

mod agent_approval;
pub(crate) mod agent_review;
pub mod data;
pub mod flow;
pub(crate) mod incoming;
pub mod jobs;
pub(crate) mod origin;
pub mod perform;
pub mod start;
pub mod store;
