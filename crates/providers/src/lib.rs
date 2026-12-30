//! AI runtimes and model APIs behind one streaming contract. See `runtime` for the contract,
//! `hub` for how the harness gets a runtime, and `testkit` for a scripted one.
pub mod acp;
mod attach;
pub mod backend;
pub mod bridge;
pub mod claude;
pub mod codex;
mod fault;
mod gate;
pub mod helper;
pub mod hub;
pub mod jail;
pub mod manage;
mod mcp;
pub mod models;
mod paths;
mod prices;
mod private;
pub mod process;
mod rpc;
pub mod runtime;
mod schema;
mod sessions;
pub mod started;
pub mod testkit;
pub mod workspace_rules;

pub use attach::VoiceAttachment;
pub use hub::{Choice, ProviderHub, Resolved, RunUsage};
pub use private::Private as PrivateDir;
