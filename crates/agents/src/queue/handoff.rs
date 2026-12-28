//! Count automatic handoffs by request, even if several agents answer it or the engine restarts.
use super::{QueueEvent, QueueMachine, QueueState, QueuedMessage, available, enqueue, mentions};
use crate::conversation::{self, Conversation, ConversationKind, ConversationState};
use crate::run::{self, Run, RunKind, RunState, flow, waits::kind};
use crate::{agent, mark, message, types::Sender};
use chausar_kernel::{Actor, Code, Result, Tx, new_id};
use rusqlite::{Connection, OptionalExtension, params};

pub(super) const LIMIT: &str = "handoff_limit";

fn request(tx: &Connection, run: &Run) -> Result<String> {
    Ok(tx
        .query_row("SELECT coalesce(channel_request_id, id) FROM runs WHERE id=?", [&run.id], |r| r.get(0))?)
}

fn relay(
    tx: &Tx,
    chat: &Conversation,
    source: &Run,
    target: &str,
    request: &str,
    automatic: bool,
) -> Result<()> {
    let from = Actor::Agent { agent_id: source.agent_id.clone(), run_id: source.id.clone() };
    let who = mark::name_of(tx, &Sender::of(&from));
    let mut next = flow::NewRun::new(&chat.id, target, RunKind::Chat, &source.title, &from).input(
        kind::NEWS,
        None,
        format!("{who} named you in the group. Answer if you have something to add."),
    );
    let reply: Option<String> = tx
        .query_row(
            "SELECT id FROM messages WHERE workspace_id=? AND conversation_id=? AND run_id=? AND turn=?
          AND sender='agent' AND state='complete' AND text<>'' ORDER BY seq DESC LIMIT 1",
            params![chat.workspace_id, chat.id, source.id, source.turn],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(reply) = reply {
        next = next.input(kind::MESSAGE, Some(reply), String::new());
    }
    // Even after the sender finishes, its tool and autonomy restrictions still follow the work.
    next.parent_run_id = None;
    next.channel_request_id = Some(request.into());
    next.automatic_handoff = automatic;
    flow::start(tx, &chat.workspace_id, next)?;
    Ok(())
}

fn authored_here(
    db: &Connection,
    chat: &Conversation,
    request: &str,
    can_write: impl Fn(&str) -> Result<bool>,
) -> Result<bool> {
    match message::get(db, request) {
        Ok(message) if message.conversation_id == chat.id && message.workspace_id == chat.workspace_id => {
            if let Sender::Person { device_id } = message.sender {
                return can_write(&device_id);
            }
        }
        Err(e) if e.code != Code::NotFound => return Err(e),
        _ => {}
    }
    Ok(true)
}

fn source(tx: &Connection, chat: &Conversation, queued: &QueuedMessage) -> Result<Option<Run>> {
    let Some(Actor::Agent { agent_id, run_id }) = &queued.actor else { return Ok(None) };
    let run = match run::in_workspace(tx, &chat.workspace_id, run_id) {
        Ok(run) => run,
        Err(e) if e.code == Code::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    if run.agent_id != *agent_id || run.conversation_id != chat.id || run.state != RunState::Done {
        return Ok(None);
    }
    Ok(Some(run))
}

pub(super) fn check_held(tx: &Tx, chat: &Conversation, queued: &QueuedMessage) -> Result<bool> {
    held_eligible(
        tx,
        chat,
        queued,
        |device| tx.member_can_write(device, &chat.workspace_id),
        |people, target| crate::access::may_give(tx, &chat.workspace_id, people, target),
    )
}

pub(super) fn held_eligible(
    db: &Connection,
    chat: &Conversation,
    queued: &QueuedMessage,
    can_write: impl Fn(&str) -> Result<bool>,
    may_give: impl Fn(&[String], &str) -> Result<bool>,
) -> Result<bool> {
    if chat.kind != ConversationKind::Group
        || chat.state == ConversationState::Archived
        || chat.channel_state == Some(ConversationState::Archived)
    {
        return Ok(false);
    }
    let Some(run) = source(db, chat, queued)? else { return Ok(false) };
    let people = crate::access::of_run(db, &run.id)?;
    for target in &queued.to {
        if !may_give(&people, target)? {
            return Ok(false);
        }
    }
    Ok(available(db, chat, &queued.to, Some(&run.agent_id))?
        && authored_here(db, chat, &request(db, &run)?, can_write)?)
}

pub(super) fn continue_held(tx: &Tx, chat: &Conversation, queued: &QueuedMessage) -> Result<()> {
    if let Some(run) = source(tx, chat, queued)? {
        let request = request(tx, &run)?;
        for target in &queued.to {
            relay(tx, chat, &run, target, &request, false)?;
        }
    }
    Ok(())
}

pub(crate) fn pass_floor(tx: &Tx, run: &Run) -> Result<()> {
    let chat = conversation::get(tx, &run.conversation_id)?;
    if chat.kind != ConversationKind::Group
        || run.kind != RunKind::Chat
        || !chat.agent_ids.contains(&run.agent_id)
    {
        return Ok(());
    }
    let text = run.result.as_deref().unwrap_or_default();
    if !text.contains('@') {
        return Ok(());
    }
    let mut team = vec![];
    for id in chat.agent_ids.iter().filter(|a| **a != run.agent_id) {
        team.push((id.clone(), agent::get(tx, id)?.name));
    }
    let targets = mentions(text, &team);
    if targets.is_empty() {
        return Ok(());
    }
    let request = request(tx, run)?;
    if !authored_here(tx, &chat, &request, |device| tx.member_can_write(device, &chat.workspace_id))? {
        return Ok(());
    }
    let limit: u32 = tx.query_row(
        "SELECT channel_handoff_limit FROM conversations WHERE id=?",
        [chat.channel_id.as_deref().unwrap_or(&chat.id)],
        |r| r.get(0),
    )?;
    let used: u32 = tx.query_row(
        "SELECT count(*) FROM runs WHERE conversation_id=? AND channel_request_id=?
         AND (automatic_handoff=1 OR (task_id IS NOT NULL AND key GLOB 'channel-route:*'))",
        [&chat.id, &request],
        |r| r.get(0),
    )?;
    let mut left = limit.saturating_sub(used);
    let mut held = vec![];
    let people = crate::access::of_run(tx, &run.id)?;
    for target in targets {
        if !crate::access::may_give(tx, &chat.workspace_id, &people, &target)?
            || !available(tx, &chat, std::slice::from_ref(&target), Some(&run.agent_id))?
            || tx
                .prepare_cached(&format!(
                    "SELECT 1 FROM runs WHERE conversation_id=? AND channel_request_id=? AND agent_id=?
                 AND (state IN {} OR key GLOB 'channel-route:*')",
                    run::OPEN,
                ))?
                .exists(params![chat.id, request, target])?
        {
            continue;
        }
        if left == 0 {
            held.push(target);
        } else {
            relay(tx, &chat, run, &target, &request, true)?;
            left -= 1;
        }
    }
    if !held.is_empty() {
        let actor = Actor::Agent { agent_id: run.agent_id.clone(), run_id: run.id.clone() };
        let queued = QueuedMessage {
            sender: Sender::of(&actor),
            id: new_id("msg"),
            conversation_id: chat.id,
            text: String::new(),
            files: vec![],
            skills: vec![],
            requested_tool: None,
            handoff_to: None,
            expect_skills: None,
            reply_to: None,
            state: QueueState::Waiting,
            reason: LIMIT.into(),
            created_at: tx.now,
            actor: Some(actor),
            owner_devices: None,
            to: held,
            follow_up: None,
            spoken: false,
        };
        enqueue(tx, &chat.workspace_id, &queued, &queued.to, LIMIT)?;
        tx.advance::<QueueMachine>(&queued.id, QueueEvent::Stop, None)?;
    }
    Ok(())
}
