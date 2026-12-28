//! Turns what a runtime says into message parts: streamed to screens as it comes, saved as each
//! piece completes.

use super::live::{DeltaSignal, Live, signal_part};
use crate::message::{self, MessageEvent, MessageState, NewMessage};
use crate::types::*;
use chausar_kernel::{Code, Error, Kernel, Result, Tx};
use serde_json::to_value;
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// Half-written text is saved this often, so a reload in the middle shows most of it.
const SAVE_EVERY: Duration = Duration::from_millis(1500);

struct Slot {
    message: String,
    index: u32,
    part: Part,
    saved: Instant,
}
#[derive(Default)]
struct Inner {
    message: Option<String>,
    slots: HashMap<String, Slot>,
    provenance: Provenance,
    /// What calls said about themselves before the runtime showed their step, by call key.
    said: HashMap<String, VecDeque<String>>,
    /// Steps shown before their call arrived, by call key.
    unsaid: HashMap<String, VecDeque<String>>,
}
pub struct Writer {
    k: Kernel,
    live: Arc<Live>,
    workspace: String,
    conversation: String,
    run: String,
    turn: u32,
    sender: Sender,
    inner: Mutex<Inner>,
}

impl Writer {
    pub fn new(k: &Kernel, live: Arc<Live>, run: &super::Run, provenance: Provenance) -> Writer {
        Writer {
            k: k.clone(),
            live,
            workspace: run.workspace_id.clone(),
            conversation: run.conversation_id.clone(),
            run: run.id.clone(),
            turn: run.turn,
            sender: Sender::Agent { agent_id: run.agent_id.clone() },
            inner: Mutex::new(Inner { provenance, ..Default::default() }),
        }
    }
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|p| p.into_inner())
    }
    pub(crate) fn provider(&self) -> Option<String> {
        self.lock().provenance.provider.clone()
    }
    fn write<T>(&self, f: impl FnOnce(&Tx) -> Result<T>) -> Result<T> {
        self.k.db().write(|tx| {
            if !super::holds(tx, &self.run, self.turn)? {
                return Err(Error::new(Code::Cancelled, "This work was stopped."));
            }
            f(tx)
        })
    }
    /// The runtime said which model is really answering.
    pub fn model(&self, model: Option<String>) -> Result<()> {
        let mut i = self.lock();
        let Some(m) = model.filter(|m| i.provenance.model.as_ref() != Some(m)) else { return Ok(()) };
        i.provenance.model = Some(m.clone());
        if let Some(id) = &i.message {
            self.write(|tx| Ok(tx.execute("UPDATE messages SET model=? WHERE id=?", [&m, id])?))?;
        }
        Ok(())
    }

    fn message(&self, i: &mut Inner) -> Result<String> {
        if let Some(id) = &i.message {
            return Ok(id.clone());
        }
        let id = self.write(|tx| {
            let reply_to = tx.query_row(
                "SELECT m.id FROM runs r LEFT JOIN messages m ON m.id=r.channel_request_id
                 AND m.conversation_id=r.conversation_id AND m.workspace_id=r.workspace_id
                 AND m.sender IN ('owner','person') AND r.automatic_handoff=0 WHERE r.id=?",
                [&self.run],
                |r| r.get(0),
            )?;
            message::insert(
                tx,
                NewMessage {
                    state: MessageState::Writing,
                    reply_to,
                    run: Some((&self.run, self.turn)),
                    provenance: i.provenance.clone(),
                    ..NewMessage::new(&self.workspace, &self.conversation, &self.sender, vec![])
                },
            )
        })?;
        i.message = Some(id.clone());
        Ok(id)
    }
    fn next_message(&self, i: &mut Inner, item: &str) -> Result<String> {
        if self.live.saw(&self.run, item)
            && let Some(id) = i.message.take()
        {
            // Someone spoke in the middle. What comes next belongs below their words.
            self.write(|tx| message::close(tx, &id, MessageEvent::Finish, None))?;
        }
        self.message(i)
    }
    fn put(&self, i: &mut Inner, item: &str, part: Part) -> Result<()> {
        if let Some(s) = i.slots.get_mut(item) {
            self.write(|tx| message::set_part(tx, &s.message, s.index, &part))?;
            self.signal_part(&s.message, s.index, &part)?;
            (s.part, s.saved) = (part, Instant::now());
            return Ok(());
        }
        let message = self.next_message(i, item)?;
        let index = self.write(|tx| message::append(tx, &message, Some(item), &part))?;
        self.signal_part(&message, index, &part)?;
        i.slots.insert(item.into(), Slot { message, index, part, saved: Instant::now() });
        Ok(())
    }

    fn signal_part(&self, message: &str, index: u32, part: &Part) -> Result<()> {
        // The part was committed first. Serialize its live signal with a concurrent turn fence.
        self.write(|_| {
            signal_part(&self.k, &self.workspace, &self.conversation, message, index, part);
            Ok(())
        })
    }

    /// Set the part for an item, adding it the first time.
    pub fn item(&self, item: &str, part: Part) -> Result<()> {
        self.put(&mut self.lock(), item, part)
    }
    /// Add a part that did not come from the runtime, such as a card.
    pub fn add(&self, item: Option<&str>, part: Part) -> Result<()> {
        let key = item.map_or_else(|| chausar_kernel::new_id("part"), str::to_string);
        self.put(&mut self.lock(), &key, part)
    }
    /// A question is immutable here. Only the answer operation can change the saved card.
    /// Commit the card and its waits together, before telling any screen about it.
    pub(crate) fn question(
        &self,
        c: &chausar_kernel::Ctx,
        id: &str,
        part: &Part,
        open: impl FnOnce(&Tx) -> Result<()>,
    ) -> Result<()> {
        let mut inner = self.lock();
        let message = self.next_message(&mut inner, id)?;
        let index = c.write(|tx| {
            if !super::holds(tx, &self.run, self.turn)? {
                return Err(Error::new(Code::Cancelled, "This work was stopped."));
            }
            let index = message::append(tx, &message, Some(id), part)?;
            open(tx)?;
            Ok(index)
        })?;
        signal_part(&self.k, &self.workspace, &self.conversation, &message, index, part);
        Ok(())
    }
    /// A tool step. The runtime announces it and the call itself arrives by another road, in either
    /// order; `key` (see `toolbox::call_key`) joins the two.
    pub fn step(&self, item: &str, key: &str, mut part: Part) -> Result<()> {
        let mut i = self.lock();
        let shown = match i.slots.get(item).map(|s| &s.part) {
            Some(Part::Tool { summary, .. }) => Some(summary.clone()),
            _ => None,
        };
        let known = shown.unwrap_or_else(|| {
            let said = i.said.get_mut(key).and_then(VecDeque::pop_front);
            if said.is_none() {
                i.unsaid.entry(key.into()).or_default().push_back(item.into());
            }
            said
        });
        if let Part::Tool { summary, .. } = &mut part {
            *summary = known;
        }
        self.put(&mut i, item, part)
    }
    /// The call itself says what it does.
    pub fn called(&self, key: &str, what: String) -> Result<()> {
        let mut i = self.lock();
        let Some(item) = i.unsaid.get_mut(key).and_then(VecDeque::pop_front) else {
            i.said.entry(key.into()).or_default().push_back(what);
            return Ok(());
        };
        let Some(mut part) = i.slots.get(&item).map(|s| s.part.clone()) else { return Ok(()) };
        if let Part::Tool { summary, .. } = &mut part {
            *summary = Some(what);
        }
        self.put(&mut i, &item, part)
    }
    pub fn part(&self, item: &str) -> Option<Part> {
        self.lock().slots.get(item).map(|s| s.part.clone())
    }
    /// The displayed words can be ahead of the last checkpoint. Match both the
    /// message and part so a split or a new turn cannot substitute another item.
    pub(crate) fn current_text(&self, message: &str, index: usize) -> Option<String> {
        self.lock().slots.values().find_map(|slot| match &slot.part {
            Part::Text { text } if slot.message == message && slot.index as usize == index => {
                Some(text.clone())
            }
            _ => None,
        })
    }
    /// More text for an item.
    pub fn delta(&self, item: &str, more: &str, thinking: bool) -> Result<()> {
        let mut i = self.lock();
        if !i.slots.contains_key(item) {
            let part = if thinking { Part::Thinking { text: more.into() } } else { Part::text(more) };
            return self.put(&mut i, item, part);
        }
        let Some(s) = i.slots.get_mut(item) else { return Ok(()) };
        self.write(|tx| {
            let mut at = 0;
            if let Part::Text { text } | Part::Thinking { text } = &mut s.part {
                at = text.encode_utf16().count();
                text.push_str(more);
            }
            if s.saved.elapsed() > SAVE_EVERY {
                message::set_part(tx, &s.message, s.index, &s.part)?;
                s.saved = Instant::now();
            }
            let signal =
                DeltaSignal { message_id: s.message.clone(), item: item.into(), at, text: more.into() };
            if let Ok(v) = to_value(signal) {
                self.k.signal(Some(&self.workspace), &self.conversation, "delta", v);
            }
            Ok(())
        })
    }

    /// Save everything said so far and close the message.
    pub fn close(&self, e: MessageEvent, reason: Option<&str>) -> Result<()> {
        let mut i = self.lock();
        let Some(id) = i.message.take() else { return Ok(()) };
        self.k.db().write(|tx| {
            // Already closed and put in order when the turn was cut off.
            if !message::writing(tx, &id)? {
                return Ok(false);
            }
            for s in i.slots.values_mut().filter(|s| s.message == id) {
                // Only what may be ahead of its saved copy. The rest was saved when it was added, and
                // a question may have been answered or taken back since.
                match &mut s.part {
                    Part::Text { .. } | Part::Thinking { .. } => {}
                    Part::Tool { name, state, .. } if *state == ToolState::Running => {
                        // The parent finishing is not a final report from its helper.
                        let done = e == MessageEvent::Finish && name != "provider_helper";
                        *state = if done { ToolState::Done } else { ToolState::Interrupted };
                    }
                    _ => continue,
                }
                message::set_part(tx, &s.message, s.index, &s.part)?;
            }
            message::close(tx, &id, e, reason)
        })?;
        Ok(())
    }
}

pub const CRASHED: &str = "Chausar stopped while this was being written.";
/// Close what a turn left open when it was broken off.
pub fn close_broken(tx: &Tx, run: &str, why: &str) -> Result<()> {
    let mut q = tx.prepare_cached("SELECT id FROM messages WHERE run_id=? AND state='writing'")?;
    let ids: Vec<String> = q.query_map([run], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    for id in ids {
        for (n, mut p) in message::parts(tx, &id)?.into_iter().enumerate() {
            if let Part::Tool { state, .. } = &mut p
                && *state == ToolState::Running
            {
                *state = ToolState::Interrupted;
                message::set_part(tx, &id, n as u32, &p)?;
            }
        }
        message::close(tx, &id, MessageEvent::Stop, Some(why))?;
    }
    Ok(())
}
