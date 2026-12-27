//! Who is in control of the computer.

use chausar_kernel::machine;

machine! {
    /// Chausar's hold on this computer. Visible to the owner the whole time it is not idle; the
    /// emergency stop works from any state and only the owner clears it.
    ControlMachine: "computer_control" on "computer_control";
    states ControlState {
        Idle = "idle" ("Chausar is not using this computer."),
        Agent = "agent" ("Chausar is using this computer."),
        Person = "person" ("Handed to you. Chausar waits until you hand it back."),
        Stopped = "stopped" ("Stopped. Chausar will not use this computer until you allow it again."),
    }
    events ControlEvent { Start = "start", HandOver = "hand_over", HandBack = "hand_back", Release = "release", Stop = "stop", Reset = "reset" }
    Idle: Start => Agent, Stop => Stopped;
    Agent: HandOver => Person, Release => Idle, Stop => Stopped;
    Person: HandBack => Agent, Release => Idle, Stop => Stopped;
    Stopped: Reset => Idle;
}

machine! {
    /// A picture request can never turn into a live grant after review.
    ViewMachine: "computer_view" on "computer_views";
    states ViewState {
        Waiting = "waiting" ("Waiting for the owner to review a picture on this computer."),
        Ready = "ready" ("The owner allowed one picture for the paired device."),
        Viewed = "viewed" ("The device received the picture. Another needs permission."),
        LiveWaiting = "live_waiting" ("Waiting for the owner to review a live view request."),
        Live = "live" ("The owner allowed a short live view of one window."),
        Ended = "ended" final ("Window sharing ended.")
    }
    events ViewEvent { AskLive = "ask_live", AllowLive = "allow_live", Allow = "allow", Collect = "collect", Request = "request", End = "end" }
    Waiting: Allow => Ready, AskLive => LiveWaiting, End => Ended;
    LiveWaiting: AllowLive => Live, End => Ended;
    Live: End => Ended;
    Ready: Collect => Viewed, End => Ended;
    Viewed: Request => Waiting, End => Ended;
}
