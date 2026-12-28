//! Installing a playbook: preview, install everything paused, activate, pause, resume a
//! half-finished install, and undo it. The install runs item by item through the owners'
//! operations and saves after each one, so a crash or a missing module leaves a record that can
//! be resumed or undone.

pub mod grants;
pub mod keep;
mod lease;
pub mod plan;
pub mod run;
pub mod types;
pub mod update;
pub mod yes;

chausar_kernel::machine! {
    /// An installed playbook or package.
    InstallMachine: "market_install" on "market_installations";
    states InstallState {
        Installing = "installing" ("Creating its items one by one."),
        Failed = "failed" ("Stopped part way. Resume to carry on, or remove to undo what was made."),
        Installed = "installed" ("Everything that could be made is made and paused. Nothing runs until you activate it."),
        Active = "active" ("Running."),
        Paused = "paused" ("Its workflows and routines are paused and its permissions are off."),
        Removing = "removing" ("Taking away what it made. Record types and records are kept."),
        Removed = "removed" final ("Taken away. Record types and their records were kept."),
    }
    events InstallEvent {
        Finish = "finish",
        Fail = "fail",
        Resume = "resume",
        Activate = "activate",
        Pause = "pause",
        Remove = "remove",
        Done = "done",
    }
    Installing: Finish => Installed, Fail => Failed;
    Failed: Resume => Installing, Remove => Removing;
    Installed: Activate => Active, Resume => Installing, Remove => Removing;
    Active: Pause => Paused;
    Paused: Activate => Active, Resume => Installing, Remove => Removing;
    Removing: Done => Removed, Fail => Failed;
}
