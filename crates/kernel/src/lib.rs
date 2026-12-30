//! Chausar's kernel. Read `docs/architecture.md` first; then `op`, `kernel`, `job` and `external`.

pub mod address;
pub mod agent_limit;
pub mod approval;
pub mod base;
pub mod browser_excerpt;
pub mod check_in;
pub mod clock;
pub mod db;
pub mod environment;
pub mod error;
pub mod event;
pub mod external;
pub mod forget;
pub mod hold;
pub mod inbox_files;
pub mod job;
pub mod kernel;
pub mod machine;
pub mod mark;
pub mod mcp_events;
pub mod money;
pub mod op;
pub mod paid_media;
pub mod people;
pub mod policy;
pub mod provisioning;
pub mod quotation;
pub mod redact;
pub mod review;
pub mod saved_signins;
pub mod schema_ts;
mod shape;
pub mod shown;
pub mod team_help;
pub mod testkit;
pub mod tool_choice;
pub mod vault;

/// This build, the same everywhere it is said (`/health`, `system.health`, `chausar status` and
/// `--version`): the version, and after `+` the commit when the build names one (`CHAUSAR_BUILD`,
/// set by scripts/desktop.sh). Where versions decide whether data fits, only the part before `+`
/// counts ([`plain_version`]).
pub const VERSION: &str = match option_env!("CHAUSAR_BUILD") {
    Some(v) => v,
    None => env!("CARGO_PKG_VERSION"),
};
/// A version without what follows `+`, which only says which build it is.
pub fn plain_version(v: &str) -> &str {
    v.split('+').next().unwrap_or(v).trim()
}
pub use clock::{Clock, DAY, HOUR, MINUTE, Ms, SECOND};
pub use db::{Db, Migration, Tx, enum_col, enum_str, json_col, new_id};
pub use error::{Code, Error, Result};
pub use event::{Event, NewEvent, Signal};
pub use external::{Dispatch, Receipt};
pub use forget::{Forget, Forgotten, Kept, Known};
pub use job::{JobCtx, JobHandler, NewJob, Outcome};
pub use kernel::{
    Actor, Ctx, Drafted, Home, Kernel, Module, Options, Reach, RecordStage, Releasing, Role, Setup,
    Subscriber, Withheld, Writing,
};
pub use machine::Machine;
pub use money::Money;
pub use op::{ById, DONE, Done, Effect, Empty, Facts, Op, ToolSource, ToolSpec};
pub use people::{Theirs, Without};
pub use policy::Autonomy;
pub use rusqlite;
pub use vault::{Sealer, Secret, Vault};
