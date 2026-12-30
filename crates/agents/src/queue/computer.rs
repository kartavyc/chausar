//! One selection, one new direct run. Never queue, steer or replay a computer
//! request as an ordinary chat message, even when a second client races it.
mod clients;

use super::{
    ConversationKind, ConversationState, NewMessage, NewRun, Part, RunKind, Sender, agent, conversation,
    flow, kind, message, run,
};
use chausar_kernel::kernel::{ComputerTask, ComputerTaskStarted, ComputerTasks};
use chausar_kernel::{Actor, Error, Result, Setup, Tx};
use rusqlite::{Connection, OptionalExtension, params};
use std::sync::Arc;

pub(crate) const MARK: &str = "computer-task";

pub(super) fn register(s: &mut Setup) {
    clients::register(s);
    s.provide(Arc::new(ComputerTasks { start, selection }));
}

pub(super) fn changed() -> Error {
    Error::conflict("Check the chat and select the open app again.")
}

// This marker follows edits and branches. The process identity does not.
pub(crate) fn marked(db: &Connection, message: &str) -> Result<bool> {
    Ok(db
        .prepare_cached("SELECT 1 FROM message_parts WHERE message_id=? AND idx=0 AND item=?")?
        .exists(params![message, MARK])?)
}

fn start(tx: &Tx, ws: &str, i: ComputerTask) -> Result<ComputerTaskStarted> {
    let chat = conversation::in_workspace(tx, ws, &i.conversation_id)?;
    let a = agent::in_workspace(tx, ws, &i.agent_id)?;
    if chat.kind != ConversationKind::Direct
        || super::openai::private_chat(tx, &chat.id)?
        || chat.state != ConversationState::Open
        || !chat.active.is_empty()
        || chat.queued != 0
        || chat.agent_ids.as_slice() != std::slice::from_ref(&a.id)
        || a.hidden
        || a.state != agent::AgentState::Active
        || (!a.profile.tools.is_empty()
            && ["computer.apps", "computer.tree", "computer.release"]
                .iter()
                .any(|name| !crate::only::within(Some(&a.profile.tools), name)))
    {
        return Err(changed());
    }
    let text = i.text.trim();
    if text.is_empty() || text.len() > 400_000 {
        return Err(Error::invalid("Write a short message for this computer task."));
    }
    let message_id =
        message::insert(tx, NewMessage::new(ws, &chat.id, &Sender::Owner, vec![Part::text(text)]))?;
    tx.execute("UPDATE message_parts SET item=? WHERE message_id=? AND idx=0", params![MARK, message_id])?;
    conversation::title_from(tx, &chat.id, text)?;
    // The host creates this reference only after consuming a one-use review.
    let window = i.instance.starts_with("window_");
    let instruction = if window {
        format!(
            "For one minute you may read the reviewed window of process {} only. Read computer.tree first. Only use computer.screenshot if needed. Never request input. Release when finished. If access ends, ask for a fresh review.",
            i.pid
        )
    } else {
        format!(
            "Use computer controls only in the selected open app (process {}). Stop if it closes or another app is needed. Release control when finished.",
            i.pid
        )
    };
    let mut n = NewRun::new(&chat.id, &a.id, RunKind::Chat, text, &Actor::Owner)
        .input(kind::MESSAGE, Some(message_id.clone()), text)
        .input("computer_choice", Some(i.instance), instruction);
    // No general-purpose runtime tools, other agents or workflow dispatch.
    // The agent's own tools and every normal policy check still apply.
    n.tools = Some(
        [
            "computer.apps",
            "computer.windows",
            "computer.status",
            "computer.tree",
            "computer.show",
            "computer.menus",
            "computer.press",
            "computer.set_value",
            "computer.click",
            "computer.key",
            "computer.type",
            "computer.screenshot",
            "computer.hand_over",
            "computer.release",
            "computer.stop",
            "runs.plan",
            "runs.report",
            "runs.wait",
            "messages.ask",
        ]
        .into_iter()
        .filter(|name| {
            !window
                || matches!(
                    *name,
                    "computer.status"
                        | "computer.apps"
                        | "computer.windows"
                        | "computer.tree"
                        | "computer.screenshot"
                        | "computer.release"
                        | "computer.stop"
                        | "runs.report"
                        | "runs.plan"
                )
        })
        .map(str::to_owned)
        .collect(),
    );
    let run_id = flow::start(tx, ws, n)?;
    flow::next(tx, &chat.id)?;
    Ok(ComputerTaskStarted { message_id, run_id })
}

pub(crate) fn restricted(db: &Connection, run: &str) -> Result<bool> {
    Ok(db
        .prepare_cached("SELECT 1 FROM run_inputs WHERE run_id=? AND kind='computer_choice'")?
        .exists([run])?)
}

fn selection(db: &Connection, ws: &str, actor: &Actor) -> Result<Option<String>> {
    let Actor::Agent { agent_id, run_id } = actor else { return Ok(None) };
    // A failed validity check must never look like an ordinary, unbound run.
    let row = db
        .prepare_cached(
            "SELECT i.ref,r.workspace_id=? AND r.agent_id=? AND r.computer_blocked=0,r.state,r.actor
         FROM run_inputs i JOIN runs r ON r.id=i.run_id WHERE i.run_id=? AND i.kind='computer_choice'",
        )?
        .query_row(params![ws, agent_id, run_id], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, bool>(1)?,
                chausar_kernel::enum_col::<run::RunState>(r, "state")?,
                chausar_kernel::json_col::<Actor>(r, "actor")?,
            ))
        })
        .optional()?;
    match row {
        None => Ok(None),
        Some((instance, true, state, Actor::Owner)) if state.is_open() => Ok(Some(instance)),
        Some(_) => Err(changed()),
    }
}
