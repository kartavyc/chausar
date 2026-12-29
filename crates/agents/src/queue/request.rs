//! A selection is a constraint on a single direct request. Its immutable
//! identity stays in internal run and message keys, outside transcripts and events.
mod grant;

use super::{Conversation, ConversationKind, QueuedMessage, agent, conversation, run};
use crate::{only, run::flow::NewRun};
use chausar_kernel::tool_choice::{RequestedTool, RunTool, ToolChoices, changed};
use chausar_kernel::{Actor, Code, Ctx, Error, Op, Result, Setup, Tx};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Deserialize, JsonSchema)]
struct ChoicesFor {
    agent_id: String,
}

#[derive(Deserialize, JsonSchema)]
struct QueueTool {
    id: String,
    expected_text: String,
    expected: RequestedTool,
    replacement: RequestedTool,
}

// Replace only the selection the owner saw. Sending is a separate action,
// which checks the account and any accompanying skills and attachments again.
fn replace(c: Ctx, i: QueueTool) -> Result<QueuedMessage> {
    owner(&c.actor)?;
    let ws = c.workspace()?;
    c.write(|tx| {
        let mut m = super::item(tx, ws, &i.id)?;
        if m.state != super::QueueState::AfterStop
            || m.text != i.expected_text
            || m.requested_tool.as_ref() != Some(&i.expected)
            || i.replacement.agent_id != i.expected.agent_id
        {
            return Err(Error::conflict("This message changed or is on hold. Check the queue again."));
        }
        let conv = conversation::in_workspace(tx, ws, &m.conversation_id)?;
        m.requested_tool = Some(i.replacement);
        check(tx, &conv, &m)?;
        let saved = serde_json::to_string(&super::skills::Saved::for_queue(&m))?;
        tx.execute(
            "UPDATE queued_messages SET skills=?, updated_at=?,
             reason=CASE WHEN reason='tool_unavailable' THEN '' ELSE reason END WHERE id=?",
            params![saved, tx.now, m.id],
        )?;
        super::changed(tx, ws, &m.conversation_id)?;
        super::item(tx, ws, &m.id)
    })
}

fn owner(actor: &Actor) -> Result<()> {
    if actor == &Actor::Owner {
        return Ok(());
    }
    Err(Error::new(Code::Denied, "Only the owner can choose a connected tool for a message."))
}

fn allowed(agent: &agent::Agent, name: &str) -> bool {
    agent.state == agent::AgentState::Active
        && (agent.profile.tools.is_empty() || agent.profile.tools.iter().any(|p| only::fits(p, name)))
}

#[derive(Serialize, JsonSchema)]
struct MessageToolReview {
    #[serde(skip_serializing_if = "Option::is_none")]
    requested_tool: Option<RequestedTool>,
    same_agent: bool,
}

fn original(db: &Connection, id: &str) -> Result<Option<RequestedTool>> {
    part_key(db, id)?
        .map(|key| serde_json::from_str(&key["tool-choice:".len()..]).map_err(|_| changed()))
        .transpose()
}

/// A separate read avoids putting connector identifiers on every shared
/// message. A switch to another agent does not erase the original choice.
fn review(c: &Ctx, id: &str) -> Result<MessageToolReview> {
    owner(&c.actor)?;
    let ws = c.workspace()?;
    c.read(|db| {
        let m = super::message::get(db, id)?;
        if m.workspace_id != ws || m.sender != super::Sender::Owner {
            return Err(Error::not_found("message", id));
        }
        let requested_tool = original(db, id)?;
        let same_agent = match &requested_tool {
            Some(pin) => {
                let conv = conversation::in_workspace(db, ws, &m.conversation_id)?;
                conv.kind == ConversationKind::Direct
                    && conv.agent_ids.as_slice() == std::slice::from_ref(&pin.agent_id)
            }
            None => true,
        };
        Ok(MessageToolReview { requested_tool, same_agent })
    })
}

pub(super) fn register(s: &mut Setup) {
    grant::register(s);
    s.provide(Arc::new(RunTool(selected)));
    s.ops.add(
        Op::read("messages.tool_for_edit", "Check the tool chosen for a message").ui_only(),
        |c: Ctx, i: chausar_kernel::ById| async move { review(&c, &i.id) },
    );
    s.ops.add(
        Op::write("messages.queue_tool", "Choose a replacement tool for a waiting message").ui_only(),
        |c: Ctx, i: QueueTool| async move { replace(c, i) },
    );
    s.ops.add(
        Op::read("messages.tool_choices", "List connected tools for this agent").ui_only(),
        |c: Ctx, i: ChoicesFor| async move {
            owner(&c.actor)?;
            let ws = c.workspace()?;
            let Some(reader) = c.k.ext::<ToolChoices>() else { return Ok(Vec::<RequestedTool>::new()) };
            c.read(|db| {
                let a = agent::in_workspace(db, ws, &i.agent_id)?;
                let mut choices = (reader.0)(db, ws, &a.id, None)?;
                choices.retain(|t| allowed(&a, &t.tool));
                Ok(choices)
            })
        },
    );
}

fn verify(tx: &Tx, c: &Conversation, pin: &RequestedTool, actor: &Actor, who: &[String]) -> Result<()> {
    owner(actor)?;
    if c.kind != ConversationKind::Direct
        || c.agent_ids.as_slice() != std::slice::from_ref(&pin.agent_id)
        || who != c.agent_ids
        || !allowed(&agent::in_workspace(tx, &c.workspace_id, &pin.agent_id)?, &pin.tool)
    {
        return Err(changed());
    }
    let reader = tx.choices.ok_or_else(changed)?;
    let choices =
        (reader.0)(tx, &c.workspace_id, &pin.agent_id, Some(&pin.server_id)).map_err(|_| changed())?;
    if !choices.contains(pin) {
        return Err(changed());
    }
    Ok(())
}

pub(super) fn check(tx: &Tx, c: &Conversation, m: &QueuedMessage) -> Result<()> {
    let Some(pin) = &m.requested_tool else { return Ok(()) };
    verify(tx, c, pin, m.actor.as_ref().ok_or_else(changed)?, &m.to)
}

pub(super) fn input(n: NewRun, pin: Option<&RequestedTool>) -> Result<NewRun> {
    let Some(pin) = pin else { return Ok(n) };
    let key = serde_json::to_string(pin)?;
    // Only the generated qualified name is sent. Never embed an account
    // label, endpoint, credentials or server-supplied description here.
    let text = format!(
        "The owner chose {} for this request. If needed, use tools.search and tools.call with this exact name. Do not substitute another account or tool. This grants no permission to act.",
        pin.tool
    );
    Ok(n.input("tool_choice", Some(key), text))
}

/// One agent may use the chosen account. A helper cannot inherit that
/// choice or silently use its own account. This follows the stored hand on
/// a task as well as the direct parent of a live run.
pub(crate) fn restricted(db: &Connection, run_id: &str) -> Result<bool> {
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM run_inputs WHERE run_id=? AND kind IN ('tool_choice','tool_blocked'))",
        [run_id],
        |r| r.get(0),
    )?)
}
pub(crate) fn blocked(db: &Connection, run_id: &str) -> Result<bool> {
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM run_inputs WHERE run_id=? AND kind='tool_blocked')",
        [run_id],
        |r| r.get(0),
    )?)
}
pub(super) const BLOCK_NOTICE: &str = "The owner chose a connected tool for the original agent only. Do not substitute a different tool or account. Return your findings to that agent.";

pub(crate) fn block(tx: &Tx, run_id: &str) -> Result<()> {
    tx.execute(
        "INSERT INTO run_inputs(run_id,kind,ref,text,at) VALUES(?,'tool_blocked',NULL,?,?)",
        params![run_id, BLOCK_NOTICE, tx.now],
    )?;
    Ok(())
}

pub(crate) fn saved(db: &Connection, id: &str) -> Result<Option<RequestedTool>> {
    let value: Option<String> = db
        .query_row("SELECT ref FROM run_inputs WHERE run_id=? AND kind='tool_choice' LIMIT 1", [id], |r| {
            r.get(0)
        })
        .optional()?;
    value.map(|v| serde_json::from_str(&v).map_err(|_| changed())).transpose()
}

pub(crate) fn recheck(tx: &Tx, run: &run::Run) -> Result<()> {
    if let Some(pin) = saved(tx, &run.id)? {
        let c = conversation::in_workspace(tx, &run.workspace_id, &run.conversation_id)?;
        verify(tx, &c, &pin, &run.actor, std::slice::from_ref(&run.agent_id))?;
        if !only::within(run.tools.as_deref(), &pin.tool) {
            return Err(changed());
        }
    }
    Ok(())
}

/// The actor of an approved call is the original agent, even when the
/// operation runs later. A stale cached tool list must not sidestep this.
fn selected(db: &Connection, ws: &str, actor: &Actor) -> Result<Option<RequestedTool>> {
    let Actor::Agent { agent_id, run_id } = actor else { return Ok(None) };
    if blocked(db, run_id)? {
        return Err(changed());
    }
    let Some(pin) = saved(db, run_id)? else { return Ok(None) };
    let r = run::in_workspace(db, ws, run_id)?;
    let conv = conversation::in_workspace(db, ws, &r.conversation_id)?;
    if conv.kind != ConversationKind::Direct
        || conv.agent_ids.as_slice() != std::slice::from_ref(agent_id)
        || &pin.agent_id != agent_id
        || &r.agent_id != agent_id
        || r.actor != Actor::Owner
        || !only::within(r.tools.as_deref(), &pin.tool)
        || !allowed(&agent::in_workspace(db, ws, agent_id)?, &pin.tool)
    {
        return Err(changed());
    }
    Ok(Some(pin))
}

/// The hidden first-part key travels with a copied message. A branch
/// does not copy runs. No messages API returns this key in its parts.
pub(super) fn remember(tx: &Tx, message: &str, pin: &RequestedTool) -> Result<()> {
    let key = format!("tool-choice:{}", serde_json::to_string(pin)?);
    tx.execute("UPDATE message_parts SET item=? WHERE message_id=? AND idx=0", params![key, message])?;
    Ok(())
}

pub(crate) fn part_key(db: &Connection, message: &str) -> Result<Option<String>> {
    Ok(db
        .query_row(
            "SELECT item FROM message_parts WHERE message_id=? AND idx=0 AND item GLOB 'tool-choice:*'",
            [message],
            |r| r.get(0),
        )
        .optional()?)
}

/// Editing and asking again must not quietly drop or retarget a pin.
pub(super) fn previous(
    tx: &Tx,
    c: &Conversation,
    id: &str,
    actor: &Actor,
    who: &[String],
) -> Result<Option<RequestedTool>> {
    let Some(pin) = original(tx, id)? else { return Ok(None) };
    verify(tx, c, &pin, actor, who)?;
    Ok(Some(pin))
}

pub(super) fn visible(mut rows: Vec<QueuedMessage>, actor: &Actor) -> Vec<QueuedMessage> {
    for row in &mut rows {
        if actor != &Actor::Owner {
            row.requested_tool = None;
        }
        // Why a correction waited can reflect its author's permissions or
        // intended recipients. Keep the existing hold notices for everyone.
        if row.actor.as_ref() != Some(actor)
            && !matches!(
                row.reason.as_str(),
                "recipient_unavailable"
                    | "skill_unavailable"
                    | "tool_unavailable"
                    | super::handoff::LIMIT
                    | super::correction::PENDING
                    | super::correction::MISSED
                    | super::correction::UNCONFIRMED
            )
        {
            row.reason.clear();
        }
    }
    rows
}
