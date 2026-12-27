//! Lifecycles. Everything here changes only through `tx.advance`.

// The full names are for the contracts, where agents have runs and outreach has steps.
pub use WorkflowRunState as RunState;
pub use WorkflowStepState as StepState;

chausar_kernel::machine! {
    /// A workflow and whether it runs by itself.
    WorkflowMachine: "workflow" on "workflows";
    states WorkflowState {
        Draft = "draft" ("Not live yet. You can test it."),
        Live = "live" ("Live. It runs when its trigger fires."),
        Paused = "paused" ("Paused. Nothing starts it until you turn it back on."),
        Archived = "archived" ("Put away. Its history is kept."),
    }
    events WorkflowEvent { Publish = "publish", Pause = "pause", Archive = "archive", Restore = "restore" }
    Draft: Publish => Live, Archive => Archived;
    Live: Publish => Live, Pause => Paused, Archive => Archived;
    Paused: Publish => Live, Archive => Archived;
    Archived: Restore => Paused;
}

chausar_kernel::machine! {
    /// One run of a workflow, pinned to the version it started with.
    RunMachine: "workflow run" on "workflow_runs";
    states WorkflowRunState {
        Queued = "queued" ("Waiting for an earlier run to finish."),
        Running = "running" ("Working on it."),
        Waiting = "waiting" ("Waiting for a time, a person, an app or an event. It continues by itself."),
        Done = "done" final ("Finished."),
        Failed = "failed" ("Stopped at a step that did not work. It can continue from there."),
        Cancelled = "cancelled" final ("Stopped on request."),
    }
    events RunEvent {
        Start = "start", Rest = "rest", Resume = "resume", Finish = "finish", Fail = "fail",
        Retry = "retry", Cancel = "cancel",
    }
    Queued: Start => Running, Fail => Failed, Cancel => Cancelled;
    Running: Rest => Waiting, Finish => Done, Fail => Failed, Cancel => Cancelled;
    Waiting: Resume => Running, Finish => Done, Fail => Failed, Cancel => Cancelled;
    Failed: Retry => Running, Cancel => Cancelled;
}

chausar_kernel::machine! {
    /// One step of a run, or one step of one round of a loop.
    StepMachine: "workflow step" on "workflow_steps";
    states WorkflowStepState {
        Ready = "ready" ("Next in line."),
        Running = "running" ("Working on it."),
        Waiting = "waiting" ("Waiting before it continues."),
        Done = "done" final ("Finished."),
        Skipped = "skipped" final ("Not needed this time."),
        Failed = "failed" ("It did not work."),
        Stopped = "stopped" ("Put on hold because the run stopped."),
    }
    events StepEvent {
        Start = "start", Wait = "wait", Wake = "wake", Finish = "finish", Skip = "skip",
        Fail = "fail", Stop = "stop", Retry = "retry",
    }
    Ready: Start => Running, Wait => Waiting, Finish => Done, Skip => Skipped, Fail => Failed, Stop => Stopped;
    Running: Wait => Waiting, Finish => Done, Skip => Skipped, Fail => Failed, Stop => Stopped;
    Waiting: Wake => Ready, Finish => Done, Skip => Skipped, Fail => Failed, Stop => Stopped;
    Failed: Retry => Ready;
    Stopped: Retry => Ready;
}

chausar_kernel::machine! {
    /// Something Chausar does for you again and again.
    RoutineMachine: "routine" on "routines";
    states RoutineState {
        Active = "active" ("On. It runs at its next time."),
        Failing = "failing" ("The last time did not work. It tries less often until it does."),
        Paused = "paused" ("Paused."),
        Finished = "finished" ("Its time has passed. Give it a new one to use it again."),
        Removed = "removed" final ("Removed. Its history is kept."),
    }
    events RoutineEvent {
        Trouble = "trouble", Recover = "recover", Pause = "pause", Resume = "resume", Finish = "finish", Remove = "remove",
    }
    Active: Trouble => Failing, Pause => Paused, Finish => Finished, Remove => Removed;
    Failing: Recover => Active, Pause => Paused, Finish => Finished, Remove => Removed;
    Paused: Resume => Active, Finish => Finished, Remove => Removed;
    Finished: Resume => Active, Remove => Removed;
}

#[cfg(test)]
#[test]
fn machines_are_sound() {
    use chausar_kernel::machine::describe;
    for m in [
        describe::<WorkflowMachine>(),
        describe::<RunMachine>(),
        describe::<StepMachine>(),
        describe::<RoutineMachine>(),
        describe::<DraftMachine>(),
    ] {
        assert_eq!(m.audit(), Vec::<String>::new());
    }
}

chausar_kernel::machine! {
    /// A workflow being written from a description.
    DraftMachine: "workflow draft" on "workflow_drafts";
    states DraftState {
        Writing = "writing" ("Being written."),
        Ready = "ready" final ("Written. Look at it before you keep it."),
        Failed = "failed" final ("It could not be written."),
        Cancelled = "cancelled" final ("Stopped on request."),
    }
    events DraftEvent { Finish = "finish", Fail = "fail", Cancel = "cancel" }
    Writing: Finish => Ready, Fail => Failed, Cancel => Cancelled;
}
