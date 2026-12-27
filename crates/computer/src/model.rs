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
