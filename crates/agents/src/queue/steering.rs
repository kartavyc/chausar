//! Fixed explanations shared by messages.send and messages.queue_steer. A queue
//! can be read by other people. Never include identities, prompts or runtime errors.
use super::{Actor, Run, RunKind};
use crate::run::live::{Live, SteeringStatus};

pub(super) const ROUTINE: &str = "A routine is running. Leave this message in line until it finishes.";
pub(super) const AGENT: &str =
    "Another agent requested this work. Leave this message in line for a separate reply.";
pub(super) const WORK: &str =
    "Only chat replies can take corrections. Leave this message in line until the work finishes.";
pub(super) const OTHER: &str =
    "Someone else started this reply. Leave your message in line for a separate reply.";
pub(super) const ACCESS: &str = "You do not have permission to add this message. It is still in line.";
pub(super) const RECIPIENT: &str = "This message is for a different agent. It is still in line.";
pub(super) const MULTIPLE: &str = "A message for several agents needs a separate reply. Leave it in line.";
pub(super) const CONTENT: &str =
    "Only plain text can join a reply. Leave this message in line to send it as written.";
pub(super) const UNSUPPORTED: &str =
    "This AI cannot take new messages while answering. Leave this message in line.";
pub(super) const UNAVAILABLE: &str =
    "This reply cannot take changes right now. Leave the message in line or try again later.";

pub(super) fn separate(run: &Run) -> Option<&'static str> {
    if run.reply_account.is_some() {
        Some(UNSUPPORTED)
    } else if run.kind == RunKind::Ask && crate::ask::routine_run(&run.actor).is_some() {
        Some(ROUTINE)
    } else if matches!(run.actor, Actor::Agent { .. }) {
        Some(AGENT)
    } else if run.kind != RunKind::Chat {
        Some(WORK)
    } else {
        None
    }
}

pub(super) fn unavailable(live: &Live, run: &Run) -> Option<&'static str> {
    match live.steering(&run.id, run.turn) {
        SteeringStatus::Ready => None,
        SteeringStatus::Unsupported => Some(UNSUPPORTED),
        SteeringStatus::Unavailable => Some(UNAVAILABLE),
    }
}
