//! What is happening in memory right now: the runs being driven and the turns that can be steered.
//! Everything here can be lost; the database has what matters.

use super::Run;
use super::write::Writer;
use crate::plan::free::Programs;
use crate::types::Part;
use chausar_kernel::{Kernel, Ms};
use chausar_providers::runtime::{Input, Steering};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};
use tokio::sync::{Semaphore, mpsc};
use tokio_util::sync::CancellationToken;

/// Turns that may run at once on this computer.
const TURNS: usize = 16;

/// Signal `delta` on a conversation: more text for an item that is still being written.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct DeltaSignal {
    pub message_id: String,
    pub item: String,
    /// How much of this item came before, counted as a browser counts text (UTF-16), so a screen
    /// that opened in the middle or missed one can tell.
    pub at: usize,
    pub text: String,
}
/// Signal `part` on a conversation: a part was added or changed.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct PartSignal {
    pub message_id: String,
    pub index: u32,
    pub part: Part,
}
/// Signal `run` on a conversation: a run changed state or moved to another step.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct RunSignal {
    pub run_id: String,
    pub agent_id: String,
    pub state: super::RunState,
    /// What it is doing, in a few words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<String>,
}

pub fn signal(k: &Kernel, r: &Run, step: Option<String>) {
    let s = RunSignal { run_id: r.id.clone(), agent_id: r.agent_id.clone(), state: r.state, step };
    if let Ok(v) = serde_json::to_value(s) {
        k.signal(Some(&r.workspace_id), &r.conversation_id, "run", v);
    }
}
pub fn signal_part(k: &Kernel, ws: &str, conversation: &str, message_id: &str, index: u32, part: &Part) {
    if let Ok(v) =
        serde_json::to_value(PartSignal { message_id: message_id.into(), index, part: part.clone() })
    {
        k.signal(Some(ws), conversation, "part", v);
    }
}

pub(crate) enum SteeringStatus {
    Ready,
    Unsupported,
    Unavailable,
}

struct Turn {
    heard_at: Option<Ms>,
    number: u32,
    provider: Option<String>,
    cancel: CancellationToken,
    /// Missing when the runtime takes nothing while it works.
    steer: Option<mpsc::Sender<Vec<Input>>>,
    writer: Arc<Writer>,
    /// Inputs pushed into the turn: id, words, and how many items had been seen when it went in.
    pushed: Vec<(i64, String, usize)>,
    items: usize,
}
struct Driven {
    cancel: CancellationToken,
    /// Kicked again while being driven: look once more before letting go.
    again: bool,
}
pub struct Live {
    pub(super) codex: super::codex::Boot,
    turns: Mutex<HashMap<String, Turn>>,
    driven: Mutex<HashMap<String, Driven>>,
    pub permits: Arc<Semaphore>,
    /// Programs that have tools of their own right now.
    pub free: Programs,
}
impl Default for Live {
    fn default() -> Self {
        Live {
            codex: Default::default(),
            turns: Mutex::default(),
            driven: Mutex::default(),
            permits: Arc::new(Semaphore::new(TURNS)),
            free: Programs::default(),
        }
    }
}
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

impl Live {
    /// Take charge of a run. `None` when someone already has it; they will look again.
    pub fn take(&self, run: &str, stopping: &CancellationToken) -> Option<CancellationToken> {
        let mut all = lock(&self.driven);
        if let Some(d) = all.get_mut(run) {
            d.again = true;
            return None;
        }
        let cancel = stopping.child_token();
        all.insert(run.into(), Driven { cancel: cancel.clone(), again: false });
        Some(cancel)
    }
    /// Let go of a run. False when it was kicked meanwhile and must be looked at again.
    pub fn release(&self, run: &str) -> bool {
        let mut all = lock(&self.driven);
        match all.get_mut(run) {
            Some(d) if d.again && !d.cancel.is_cancelled() => {
                d.again = false;
                false
            }
            _ => {
                all.remove(run);
                true
            }
        }
    }
    pub fn cancel(&self, run: &str) {
        if let Some(d) = lock(&self.driven).get(run) {
            d.cancel.cancel();
        }
    }
    pub(crate) fn is_driving(&self, run: &str) -> bool {
        lock(&self.driven).get(run).is_some_and(|d| !d.cancel.is_cancelled())
    }
    /// The same runtime events that reset the silence timeout. Polling, a
    /// previous turn or a cancelled provider cannot keep a request fresh.
    pub(super) fn heard(&self, run: &Run, at: Ms) {
        if let Some(t) = lock(&self.turns).get_mut(&run.id).filter(|t| t.number == run.turn) {
            t.heard_at = Some(at);
        }
    }
    pub(crate) fn heard_at(&self, run: &str, turn: u32) -> Option<Ms> {
        lock(&self.turns).get(run).filter(|t| t.number == turn && !t.cancel.is_cancelled())?.heard_at
    }
    pub fn driving(&self) -> Vec<String> {
        lock(&self.driven).keys().cloned().collect()
    }

    pub fn open(
        &self,
        run: &Run,
        cancel: CancellationToken,
        steer: Option<mpsc::Sender<Vec<Input>>>,
        writer: Arc<Writer>,
    ) {
        let (number, pushed, items) = (run.turn, vec![], 0);
        let provider = writer.provider();
        lock(&self.turns).insert(
            run.id.clone(),
            Turn { heard_at: None, number, provider, cancel, steer, writer, pushed, items },
        );
    }
    pub(super) fn provider(&self, run: &Run) -> Option<String> {
        lock(&self.turns).get(&run.id).filter(|t| t.number == run.turn)?.provider.clone()
    }
    /// End this one turn and not the run. One that began since is left alone.
    pub fn cut(&self, run: &str, turn: u64) {
        if let Some(t) = lock(&self.turns).get(run).filter(|t| u64::from(t.number) == turn) {
            t.cancel.cancel();
        }
    }
    /// Whether a turn is in progress that accepts more input.
    pub fn steerable(&self, run: &str, turn: u32) -> bool {
        matches!(self.steering(run, turn), SteeringStatus::Ready)
    }

    pub(crate) fn steering(&self, run: &str, turn: u32) -> SteeringStatus {
        let turns = lock(&self.turns);
        let Some(t) = turns.get(run) else { return SteeringStatus::Unavailable };
        if t.number != turn || t.cancel.is_cancelled() {
            return SteeringStatus::Unavailable;
        }
        match &t.steer {
            None => SteeringStatus::Unsupported,
            Some(s) if s.is_closed() || s.capacity() == 0 => SteeringStatus::Unavailable,
            Some(_) => SteeringStatus::Ready,
        }
    }
    /// Where the turn in progress writes, for tools that show something in the conversation.
    pub fn writer(&self, run: &str) -> Option<Arc<Writer>> {
        lock(&self.turns).get(run).map(|t| t.writer.clone())
    }
    pub(crate) fn writer_for(&self, run: &Run) -> Option<Arc<Writer>> {
        lock(&self.turns).get(&run.id).filter(|t| t.number == run.turn).map(|t| t.writer.clone())
    }
    /// Put words into the running turn. False when there is no turn to put them in.
    pub fn push(&self, run: &str, turn: u32, input_id: i64, text: String) -> bool {
        let mut turns = lock(&self.turns);
        let Some(t) = turns.get_mut(run) else { return false };
        if t.number != turn
            || t.cancel.is_cancelled()
            || t.steer.as_ref().is_none_or(|s| s.try_send(vec![Input::Text { text: text.clone() }]).is_err())
        {
            return false;
        }
        let seen = t.items;
        t.pushed.push((input_id, text, seen));
        true
    }
    /// Only new output in the matching turn counts toward delivery.
    pub(super) fn saw(&self, run: &str, turn: u32) {
        if let Some(t) = lock(&self.turns).get_mut(run).filter(|t| t.number == turn) {
            t.items += 1;
        }
    }
    /// A receipt can arrive well before the turn ends. Never hold the live
    /// lock across a database write (the queue acquires them in reverse).
    pub(super) fn receipts(self: &Arc<Self>, k: &Kernel, run: &Run) -> Steering {
        let (live, k, run) = (self.clone(), k.clone(), run.clone());
        Steering::observing(move |position| {
            let input = lock(&live.turns)
                .get(&run.id)
                .filter(|t| t.number == run.turn)
                .and_then(|t| t.pushed.get(position))
                .map(|p| p.0);
            if let Some(id) = input
                && k.db().write(|tx| crate::queue::correction::accept(tx, &run, id, false)).is_err()
            {
                // Settlement checks the same receipt again in the final transaction.
                tracing::warn!(run = %run.id, "could not save a live correction receipt");
            }
        })
    }

    /// A failed turn still needs new output after a push to count it as delivered.
    pub fn close(
        &self,
        run: &str,
        turn: u32,
        leftover: Option<&[Input]>,
        receipts: Option<&Steering>,
    ) -> Vec<i64> {
        self.settle(run, turn, leftover, receipts).0
    }
    pub(super) fn settle(
        &self,
        run: &str,
        turn: u32,
        leftover: Option<&[Input]>,
        receipts: Option<&Steering>,
    ) -> (Vec<i64>, Vec<i64>) {
        let mut turns = lock(&self.turns);
        if turns.get(run).is_none_or(|t| t.number != turn) {
            return (vec![], vec![]);
        }
        let Some(t) = turns.remove(run) else { return (vec![], vec![]) };
        drop(turns);
        let unread = match (leftover, receipts) {
            (Some(_), Some(known)) => t.pushed.iter().skip(known.read_count()).map(|p| p.0).collect(),
            _ => vec![],
        };
        (delivered(t.pushed, t.items, leftover, receipts), unread)
    }
}

fn delivered(
    pushed: Vec<(i64, String, usize)>,
    items: usize,
    leftover: Option<&[Input]>,
    receipts: Option<&Steering>,
) -> Vec<i64> {
    // Only old runtimes have to match by text. Match from the end (the unread tail),
    // consuming each leftover at most once, then restore the original dispatch order.
    let mut late = HashMap::new();
    if receipts.is_none()
        && let Some(parts) = leftover
    {
        for part in parts {
            if let Input::Text { text } = part {
                *late.entry(text).or_insert(0_usize) += 1;
            }
        }
    }
    let mut ids = Vec::new();
    for (position, (id, text, seen)) in pushed.into_iter().enumerate().rev() {
        if let Some(known) = receipts {
            if !known.confirmed(position) {
                continue;
            }
        } else if let Some(count) = late.get_mut(&text)
            && *count > 0
        {
            *count -= 1;
            continue;
        }
        if leftover.is_some() || seen < items {
            ids.push(id);
        }
    }
    ids.reverse();
    ids
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pushes() -> Vec<(i64, String, usize)> {
        vec![(31, "Blue".into(), 0), (12, "Green".into(), 0), (25, "Blue".into(), 1)]
    }

    #[test]
    fn exact_corrections_survive_late_results_and_failures() {
        let mut receipts = Steering::default();
        let first = receipts.received();
        let middle = receipts.received();
        let last = receipts.received();
        receipts.confirm(last);
        receipts.confirm(middle);
        let late = [Input::Text { text: "Blue".into() }];
        assert_eq!(delivered(pushes(), 1, Some(&late), Some(&receipts)), [12, 25]);
        // A failed turn needs both an acknowledgement and new output.
        assert_eq!(delivered(pushes(), 1, None, Some(&receipts)), [12]);
        assert!(delivered(pushes(), 0, None, Some(&receipts)).is_empty());
        receipts.confirm(first);
        assert_eq!(delivered(pushes(), 1, Some(&[]), Some(&receipts)), [31, 12, 25]);
    }

    #[test]
    fn legacy_runtimes_return_one_copy_per_late_push() {
        let late = Input::Text { text: "Blue".into() };
        assert_eq!(delivered(pushes(), 1, Some(std::slice::from_ref(&late)), None), [31, 12]);
        assert_eq!(delivered(pushes(), 1, Some(&[late.clone(), late]), None), [12]);
        assert_eq!(delivered(pushes(), 1, None, None), [31, 12]);
    }
}
