//! Turns what a runtime says into message parts: streamed to screens as it comes, saved as each
//! piece completes.

use super::live::{DeltaSignal, Live, signal_part};
use crate::message::{self, MessageEvent, MessageState, NewMessage};
use crate::types::*;
use chausar_kernel::{Code, Ctx, Error, Kernel, NewEvent, Result, Tx};
use rusqlite::params;
use serde_json::{json, to_value};
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// Half-written text is saved this often, so a reload in the middle shows most of it.
const SAVE_EVERY: Duration = Duration::from_millis(1500);

mod tool_wait;
pub(crate) use tool_wait::{refresh_wait, settled_wait};

struct Slot {
    message: String,
    index: u32,
    part: Part,
    saved: Instant,
}
#[derive(Default)]
struct Inner {
    message: Option<String>,
    closed: bool,
    /// A final text event may replay the entire item across several corrections.
    prefixes: HashMap<String, String>,
    slots: HashMap<String, Slot>,
    provenance: Provenance,
    tool_waits: tool_wait::Bindings,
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
    pub(super) private_reply: Arc<AtomicBool>,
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
            private_reply: Arc::default(),
            inner: Mutex::new(Inner { provenance, ..Default::default() }),
        }
    }
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|p| p.into_inner())
    }
    pub(super) fn has_private_reply(&self) -> bool {
        self.private_reply.load(Ordering::Acquire)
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
        if i.closed {
            return Err(Error::new(Code::Cancelled, "This work was stopped."));
        }
        let Some(m) = model.filter(|m| i.provenance.model.as_ref() != Some(m)) else { return Ok(()) };
        i.provenance.model = Some(m.clone());
        if let Some(id) = &i.message {
            self.write(|tx| Ok(tx.execute("UPDATE messages SET model=? WHERE id=?", [&m, id])?))?;
        }
        Ok(())
    }

    fn message(&self, tx: &Tx, i: &mut Inner) -> Result<String> {
        if let Some(id) = &i.message {
            return Ok(id.clone());
        }
        let reply_to = tx.query_row(
            "SELECT m.id FROM runs r LEFT JOIN messages m ON m.id=r.channel_request_id
                 AND m.conversation_id=r.conversation_id AND m.workspace_id=r.workspace_id
                 AND m.sender IN ('owner','person') AND r.automatic_handoff=0 WHERE r.id=?",
            [&self.run],
            |r| r.get(0),
        )?;
        let id = message::insert(
            tx,
            NewMessage {
                state: MessageState::Writing,
                reply_to,
                run: Some((&self.run, self.turn)),
                provenance: i.provenance.clone(),
                ..NewMessage::new(&self.workspace, &self.conversation, &self.sender, vec![])
            },
        )?;
        i.message = Some(id.clone());
        Ok(id)
    }
    /// A correction may already carry its receipt when output arrives. Check
    /// under the same writer transaction as the next output, even for a reused item id.
    fn boundary(&self, tx: &Tx, i: &mut Inner) -> Result<()> {
        if i.closed {
            return Err(Error::new(Code::Cancelled, "This work was stopped."));
        }
        let Some(id) = &i.message else { return Ok(()) };
        if !tx
            .prepare_cached(
                "SELECT 1 FROM run_inputs i JOIN messages m ON m.id=i.ref
             WHERE i.run_id=?1 AND i.kind='message' AND (i.turn IS NULL OR i.turn=?4)
             AND m.conversation_id=?2 AND m.seq>(SELECT seq FROM messages WHERE id=?3)",
            )?
            .exists(params![self.run, self.conversation, id, self.turn])?
        {
            return Ok(());
        }
        checkpoint(tx, i, id)?;
        message::close(tx, id, MessageEvent::Finish, None)?;
        i.message = None;
        // Keep call identity so a delayed result updates the original step. Subsequent
        // narrative and plan updates, even with the same provider id, go below the owner.
        i.slots.retain(|key, slot| match &slot.part {
            Part::Text { text } => {
                i.prefixes.entry(key.clone()).or_default().push_str(text);
                false
            }
            Part::Thinking { .. } | Part::Plan { .. } => false,
            _ => true,
        });
        Ok(())
    }

    fn save(&self, tx: &Tx, i: &mut Inner, item: &str, part: Part) -> Result<()> {
        let (message, index) = if let Some(s) = i.slots.get(item) {
            message::set_part(tx, &s.message, s.index, &part)?;
            if i.message.as_ref() != Some(&s.message) {
                updated(tx, &s.message)?;
            }
            (s.message.clone(), s.index)
        } else {
            let message = self.message(tx, i)?;
            let index = message::append(tx, &message, Some(item), &part)?;
            self.live.saw(&self.run, self.turn);
            (message, index)
        };
        i.slots.insert(item.into(), Slot { message, index, part, saved: Instant::now() });
        Ok(())
    }

    fn announce(&self, i: &Inner, item: &str) -> Result<()> {
        if let Some(s) = i.slots.get(item)
            && i.message.as_ref() == Some(&s.message)
        {
            self.signal_part(&s.message, s.index, &s.part)?;
        }
        Ok(())
    }

    fn put(&self, i: &mut Inner, item: &str, mut part: Part) -> Result<()> {
        self.write(|tx| {
            self.boundary(tx, i)?;
            if let Part::Text { text } = &mut part
                && let Some(prefix) = i.prefixes.get(item)
                && let Some(rest) = text.strip_prefix(prefix)
            {
                if rest.is_empty() {
                    return Ok(());
                }
                *text = rest.to_owned();
            }
            refresh_wait(tx, &self.run, &mut part)?;
            self.save(tx, i, item, part)
        })?;
        self.announce(i, item)
    }

    /// Persist the run's current plan and the snapshot visible in this message together.
    pub(crate) fn plan<T>(
        &self,
        c: &Ctx,
        steps: Vec<PlanStep>,
        gate: impl FnOnce(&Tx) -> Result<T>,
    ) -> Result<T> {
        let mut i = self.lock();
        let next = c.write(|tx| {
            if !super::holds(tx, &self.run, self.turn)? || i.closed {
                return Err(Error::new(Code::Cancelled, "This work was stopped."));
            }
            super::flow::set_json(tx, &self.run, "plan", &steps)?;
            let next = gate(tx)?;
            self.boundary(tx, &mut i)?;
            self.save(tx, &mut i, "plan", Part::Plan { steps })?;
            Ok(next)
        })?;
        self.announce(&i, "plan")?;
        Ok(next)
    }

    fn signal_part(&self, message: &str, index: u32, part: &Part) -> Result<()> {
        // The part was committed first. Serialize its live signal with a concurrent turn fence.
        self.write(|tx| {
            let mut checked;
            let part = if matches!(part, Part::Tool { state: ToolState::Waiting, .. }) {
                checked = part.clone();
                refresh_wait(tx, &self.run, &mut checked)?;
                &checked
            } else {
                part
            };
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
        let (message, index) = c.write(|tx| {
            if !super::holds(tx, &self.run, self.turn)? {
                return Err(Error::new(Code::Cancelled, "This work was stopped."));
            }
            open(tx)?;
            self.boundary(tx, &mut inner)?;
            let message = self.message(tx, &mut inner)?;
            let index = message::append(tx, &message, Some(id), part)?;
            self.live.saw(&self.run, self.turn);
            Ok((message, index))
        })?;
        signal_part(&self.k, &self.workspace, &self.conversation, &message, index, part);
        Ok(())
    }
    /// A tool step. The runtime announces it and the call itself arrives by another road, in either
    /// order; `key` (see `toolbox::call_key`) joins the two.
    pub fn step(&self, item: &str, key: &str, mut part: Part) -> Result<()> {
        let mut i = self.lock();
        let shown = match i.slots.get(item).map(|s| &s.part) {
            Some(Part::Tool { state, .. }) if *state != ToolState::Running => return Ok(()),
            Some(Part::Tool { summary, .. }) => Some(summary.clone()),
            _ => None,
        };
        i.tool_waits.started(item, key);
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
        let new = self.write(|tx| {
            self.boundary(tx, &mut i)?;
            let Some(s) = i.slots.get_mut(item) else {
                let part = if thinking { Part::Thinking { text: more.into() } } else { Part::text(more) };
                self.save(tx, &mut i, item, part)?;
                return Ok(true);
            };
            let (Part::Text { text } | Part::Thinking { text }) = &mut s.part else {
                return Ok(false);
            };
            let at = text.encode_utf16().count();
            text.push_str(more);
            if s.saved.elapsed() > SAVE_EVERY {
                message::set_part(tx, &s.message, s.index, &s.part)?;
                s.saved = Instant::now();
            }
            let signal =
                DeltaSignal { message_id: s.message.clone(), item: item.into(), at, text: more.into() };
            if let Ok(v) = to_value(signal) {
                self.k.signal(Some(&self.workspace), &self.conversation, "delta", v);
            }
            Ok(false)
        })?;
        if new {
            self.announce(&i, item)?;
        }
        Ok(())
    }

    /// Close only this writer's turn. A replacement may already be streaming on the same run.
    pub fn close(&self, e: MessageEvent, reason: Option<&str>) -> Result<()> {
        self.seal(e, reason).map(drop)
    }

    /// Freeze the stream under the usual writer lock. Keep the last bubble writable
    /// for the run transaction if its files still have to be decided there.
    pub(super) fn seal(&self, e: MessageEvent, reason: Option<&str>) -> Result<Option<String>> {
        let mut i = self.lock();
        i.closed = true;
        self.k.db().write(|tx| {
            if !super::holds(tx, &self.run, self.turn)? {
                return Ok(None);
            }
            if let Some(id) = &i.message {
                checkpoint(tx, &i, id)?;
                if e == MessageEvent::Finish && super::deliverables::requested(tx, &self.run)? {
                    return Ok(Some(id.clone()));
                }
            }
            settle(tx, &self.run, Some(self.turn), e, reason)?;
            Ok(None)
        })
    }
}

/// A person can press Stop between the periodic saves. Checkpoint what they have
/// already seen before taking the stop transaction, in the writer's usual lock order.
/// This only saves the writer's own text. The caller still has to validate the target,
/// authority and any expected ids atomically with the actual stop.
pub(crate) fn before_stop(c: &Ctx, target: &super::RunsStop) -> Result<()> {
    let ws = c.workspace()?;
    let Some(live) = c.k.ext::<Live>() else { return Ok(()) };
    for id in live.driving() {
        let Some(w) = live.writer(&id) else { continue };
        let selected = if let Some(run) = &target.id {
            run == &id
        } else if let Some(chat) = &target.conversation_id {
            chat == &w.conversation
        } else if let Some(agent) = &target.agent_id {
            w.sender.agent_id() == Some(agent.as_str())
        } else {
            target.all
        };
        if selected && w.workspace == ws {
            let i = w.lock();
            if let Some(message) = &i.message
                && !i.closed
            {
                w.k.db().write(|tx| {
                    if super::holds(tx, &id, w.turn)? {
                        checkpoint(tx, &i, message)?;
                    }
                    Ok(())
                })?;
            }
        }
    }
    Ok(())
}

/// Deltas may be ahead of disk. Never write an in-memory copy of an answer or receipt back.
fn checkpoint(tx: &Tx, i: &Inner, id: &str) -> Result<()> {
    for s in i.slots.values().filter(|s| s.message == id) {
        if matches!(s.part, Part::Text { .. } | Part::Thinking { .. }) {
            message::set_part(tx, id, s.index, &s.part)?;
        }
    }
    Ok(())
}

// A split message is already complete, so it gets neither a message transition nor a live
// overlay. Publish a durable update for a result arriving in that earlier segment.
fn updated(tx: &Tx, id: &str) -> Result<()> {
    let (ws, chat): (String, String) = tx.query_row(
        "UPDATE messages SET updated_at=? WHERE id=? RETURNING workspace_id,conversation_id",
        params![tx.now, id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    tx.emit(NewEvent::new(&ws, "messages", "updated", id, json!({"conversation_id":chat})))?;
    Ok(())
}

/// Settling a turn is not evidence that all its calls succeeded. Only change unanswered
/// observations. The tool host and external receipts have their own completion rules.
pub(super) fn settle(
    tx: &Tx,
    run: &str,
    turn: Option<u32>,
    event: MessageEvent,
    why: Option<&str>,
) -> Result<()> {
    let mut q = tx.prepare_cached(
        "SELECT m.id,m.state='writing' FROM messages m WHERE m.run_id=?1 AND (?2 IS NULL OR m.turn=?2)
         AND (m.state='writing' OR EXISTS (SELECT 1 FROM message_parts p WHERE p.message_id=m.id
           AND p.body->>'$.type'='tool' AND p.body->>'$.state'='running')) ORDER BY m.seq",
    )?;
    let ids: Vec<(String, bool)> =
        q.query_map(params![run, turn], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
    for (id, writing) in ids {
        tx.execute(
            "UPDATE message_parts SET body=json_set(body,'$.state','interrupted')
            WHERE message_id=? AND body->>'$.type'='tool' AND body->>'$.state'='running'",
            [&id],
        )?;
        if writing {
            message::close(tx, &id, event, why)?;
        } else {
            updated(tx, &id)?;
        }
    }
    Ok(())
}

pub const CRASHED: &str = "Chausar stopped while this was being written.";
/// Called within the transaction fencing the run, never from a late runtime callback.
pub fn close_broken(tx: &Tx, run: &str, why: &str) -> Result<()> {
    settle(tx, run, None, MessageEvent::Stop, Some(why))
}
