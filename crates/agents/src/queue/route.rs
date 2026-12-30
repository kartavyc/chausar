//! Direct one waiting message without releasing its neighbours.
use super::*;
use chausar_kernel::{Op, Setup};

#[derive(Deserialize, JsonSchema)]
struct QueueSteer {
    id: String,
    expected_text: String,
    expected_run_id: String,
    expected_turn: u32,
}

#[derive(Deserialize, JsonSchema)]
struct QueueNewChat {
    id: String,
    expected_text: String,
    expected_agent_id: String,
}

fn waiting(tx: &Tx, c: &Ctx, id: &str, text: &str) -> Result<(QueuedMessage, Conversation)> {
    let ws = c.workspace()?;
    let m = item(tx, ws, id)?;
    ops::require_author(c, &m.sender)?;
    // A workflow written by a teammate can have their sender label. It is still the
    // workflow's work, with its own limits. Never turn it into a direct instruction.
    let allowed = match (&c.actor, m.actor.as_ref()) {
        (Actor::Owner, Some(Actor::Owner)) => true,
        (Actor::Person { device_id, .. }, Some(Actor::Person { .. })) => {
            tx.member_can_write(device_id, ws)?
        }
        _ => false,
    };
    if !allowed {
        return Err(Error::new(Code::Denied, "Only the author can change a waiting message."));
    }
    let conv = conversation::in_workspace(tx, ws, &m.conversation_id)?;
    if m.state == QueueState::AfterStop {
        return Err(Error::conflict("Choose Send again to release this message after Stop."));
    }
    if m.state != QueueState::Waiting || text != m.text || program::hold(tx, &conv, &m)?.is_some() {
        return Err(Error::conflict("This message changed or is on hold. Check the queue again."));
    }
    if conv.state != ConversationState::Open {
        return Err(Error::conflict("Open or resume the chat before moving this message."));
    }
    if m.to.iter().any(|id| !conv.agent_ids.contains(id)) {
        return Err(Error::conflict("The agent for this message changed. Check the chat again."));
    }
    if !channel_routing::follow_up::still_current(tx, &conv, &m)? {
        return Err(Error::conflict("Choose a recipient with an @mention."));
    }
    skills::verify(tx, &conv, &m)?;
    request::check(tx, &conv, &m)?;
    Ok((m, conv))
}

pub(super) struct Push {
    run: String,
    turn: u32,
    input: i64,
    reserved: bool,
    words: String,
}

impl Push {
    pub(super) fn offer(self, c: &Ctx, live: &Live, sent: &mut MessageSent) -> Result<()> {
        // If this turn just ended, the next one may already have taken the saved input.
        // Never push into that turn again.
        if !live.push(&self.run, self.turn, self.input, self.words) {
            if self.reserved {
                sent.delivery = Delivery::Queued;
                sent.run_id = None;
                sent.reason = Some(correction::MISSED.into());
                c.write(|tx| {
                    correction::missed(tx, &self.run, self.turn, self.input)?;
                    // The live turn closed after admission. A retry must recover the
                    // actual queue result, not the tentative offer to that turn.
                    tx.execute(
                        "UPDATE channel_continuations SET response=?1
                         WHERE conversation_id=(SELECT r.conversation_id FROM runs r
                           JOIN conversations c ON c.id=r.conversation_id WHERE r.id=?2 AND c.kind='direct')
                         AND message_id=?3 AND response->>'$.delivery'='steered' AND response->>'$.run_id'=?2",
                        params![serde_json::to_string(sent)?, self.run, sent.message_id],
                    )?;
                    Ok(())
                })?;
            } else {
                sent.reason =
                    Some("This reply could not take the message. It was saved for the next turn.".into());
            }
        }
        Ok(())
    }
}

pub(super) fn publish(tx: &Tx, m: &QueuedMessage, r: &Run) -> Result<()> {
    message::insert(
        tx,
        NewMessage {
            id: Some(m.id.clone()),
            reply_to: m.reply_to.clone(),
            state: MessageState::Complete,
            ..NewMessage::new(
                &r.workspace_id,
                &r.conversation_id,
                &m.sender,
                vec![Part::text(m.text.clone())],
            )
        },
    )?;
    owner_origin::save_message(tx, &m.id, m.owner_devices.as_deref())?;
    if m.spoken {
        spoken::mark(tx, &m.id)?;
    }
    Ok(())
}

// Guidance and explicit run continuations belong to the run even when
// there is no live input channel.
pub(super) fn prepare(tx: &Tx, m: &QueuedMessage, r: &Run, actor: &Actor) -> Result<(MessageSent, Push)> {
    publish(tx, m, r)?;
    hand::join(tx, r, actor)?;
    waits::tell(tx, &r.id, kind::MESSAGE, Some(&m.id), &m.text)?;
    push(tx, m, r, false)
}

pub(super) fn reserve(
    tx: &Tx,
    m: &QueuedMessage,
    r: &Run,
    actor: &Actor,
    fresh: bool,
) -> Result<(MessageSent, Push)> {
    hand::join(tx, r, actor)?;
    tx.advance::<QueueMachine>(&m.id, QueueEvent::Stop, None)?;
    tx.execute("UPDATE queued_messages SET reason=? WHERE id=?", params![correction::PENDING, m.id])?;
    changed(tx, &r.workspace_id, &r.conversation_id)?;
    // No prompt text and no undelivered input until this exact offer is settled.
    let kind = if fresh { "steer_fresh" } else { "steer_offer" };
    tx.execute(
        "INSERT INTO run_inputs(run_id,kind,ref,text,turn,at) VALUES(?,?,?,'',?,?)",
        params![r.id, kind, m.id, r.turn, tx.now],
    )?;
    push(tx, m, r, true)
}

fn push(tx: &Tx, m: &QueuedMessage, r: &Run, reserved: bool) -> Result<(MessageSent, Push)> {
    let push = Push {
        reserved,
        run: r.id.clone(),
        turn: r.turn,
        input: tx.last_insert_rowid(),
        words: crate::mark::said(tx, &m.sender, &m.text),
    };
    Ok((
        MessageSent {
            message_id: m.id.clone(),
            run_id: Some(r.id.clone()),
            delivery: Delivery::Steered,
            reason: None,
        },
        push,
    ))
}

fn reviewed_reply(
    tx: &Tx,
    c: &Ctx,
    i: &QueueSteer,
    m: &QueuedMessage,
    conv: &Conversation,
    steer: Option<&Live>,
) -> Result<Run> {
    let who = speakers(tx, conv, &m.text, &m.to, m.reply_to.as_deref(), None)?;
    if !conv
        .active
        .iter()
        .any(|r| r.id == i.expected_run_id && r.turn == i.expected_turn && r.state == RunState::Working)
        || !run::holds(tx, &i.expected_run_id, i.expected_turn)?
    {
        return Err(Error::conflict("The reply changed. Check the queue again."));
    }
    let r = run::in_workspace(tx, &conv.workspace_id, &i.expected_run_id)?;
    let reason = if who.len() > 1 {
        Some(steering::MULTIPLE)
    } else if who.as_slice() != std::slice::from_ref(&r.agent_id)
        || m.follow_up.as_ref().is_some_and(|id| id != &r.id)
    {
        Some(steering::RECIPIENT)
    } else if conv.kind == ConversationKind::Work || r.kind != RunKind::Chat {
        Some(steering::separate(&r).unwrap_or(steering::WORK))
    } else if Hand::of(tx, &c.actor)?.here(tx, &r.workspace_id)?.is_below(&r) {
        Some(steering::ACCESS)
    } else if agent::in_workspace(tx, &conv.workspace_id, &r.agent_id)?.state != agent::AgentState::Active {
        return Err(Error::conflict("The agent for this message changed. Check the chat again."));
    } else {
        steer.and_then(|live| steering::separate(&r).or_else(|| steering::unavailable(live, &r)))
    };
    if let Some(why) = reason {
        // Stop and send does not need a live input channel.
        if steer.is_none() {
            return Err(Error::conflict("This reply cannot take that message. It is still in line."));
        }
        return Err(Error::conflict(why));
    }
    Ok(r)
}

fn steer(c: Ctx, i: QueueSteer) -> Result<MessageSent> {
    let live = c.k.ext::<Live>().ok_or_else(|| Error::internal("agents module is not registered"))?;
    let (mut sent, push) = c.write(|tx| {
        let (mut m, conv) = waiting(tx, &c, &i.id, &i.expected_text)?;
        if super::openai::private_chat(tx, &conv.id)? {
            return Err(chausar_kernel::people::nothing_here());
        }
        if m.requested_tool.is_some()
            || !m.files.is_empty()
            || !m.skills.is_empty()
            || m.text.trim().is_empty()
        {
            return Err(Error::invalid("Only text can join a reply in progress."));
        }
        let r = reviewed_reply(tx, &c, &i, &m, &conv, Some(&live))?;
        owner_origin::queue_changed(tx, &c, &mut m)?;
        reserve(tx, &m, &r, &c.actor, false)
    })?;
    push.offer(&c, &live, &mut sent)?;
    Ok(sent)
}

/// An interrupt is for one live reply, not whatever happens to be running when
/// the click arrives. Validate, reorder and stop in one writer transaction.
fn interrupt(c: Ctx, i: QueueSteer) -> Result<chausar_kernel::Done> {
    run::write::before_stop(
        &c,
        &run::RunsStop { id: Some(i.expected_run_id.clone()), ..Default::default() },
    )?;
    c.write(|tx| {
        let (mut m, conv) = waiting(tx, &c, &i.id, &i.expected_text)?;
        if conv.active.len() != 1 {
            return Err(Error::conflict("The reply changed. Check the queue again."));
        }
        if m.text.is_empty() && super::quotes::held_without_content(tx, &conv, &m.files)? {
            return Err(super::quotes::removed_from_queue());
        }
        let r = reviewed_reply(tx, &c, &i, &m, &conv, None)?;
        if r.parent_run_id.is_some() || (c.actor != Actor::Owner && Sender::of(&r.actor) != m.sender) {
            return Err(Error::conflict("This reply cannot take that message. It is still in line."));
        }
        owner_origin::queue_changed(tx, &c, &mut m)?;
        tx.execute(
            "UPDATE queued_messages SET position=(
               SELECT min(position)-1 FROM queued_messages WHERE conversation_id=?1
             ) WHERE id=?2",
            params![conv.id, m.id],
        )?;
        // Ending the run delivers the first eligible message. Do not hold or
        // release any other messages, including ones being edited elsewhere.
        flow::stop(tx, &r.id, "You sent something more urgent", false)?;
        changed(tx, &conv.workspace_id, &conv.id)?;
        Ok(chausar_kernel::DONE)
    })
}

fn new_chat(c: Ctx, i: QueueNewChat, side: bool) -> Result<Conversation> {
    let ws = c.workspace()?;
    c.write(|tx| {
        let (mut m, conv) = waiting(tx, &c, &i.id, &i.expected_text)?;
        if super::openai::private_chat(tx, &conv.id)? {
            return Err(chausar_kernel::people::nothing_here());
        }
        if m.reply_to.is_some()
            || super::quotes::references(&m.files).next().is_some()
            || m.to.len() > 1
            || matches!(conv.kind, ConversationKind::Group | ConversationKind::Work)
            || (side && (conv.kind != ConversationKind::Direct || conv.parent_id.is_some() || m.requested_tool.is_some()))
            || conv.agent_ids.as_slice() != std::slice::from_ref(&i.expected_agent_id)
            || agent::in_workspace(tx, ws, &i.expected_agent_id)?.state != agent::AgentState::Active {
            return Err(Error::conflict("Only a separate message for one active agent can start a new chat."));
        }
        // Preserve the selected provider and attachment revisions. A side chat
        // gets a tab under its parent. Neither route copies the source history.
        let child = conversation::create(tx, ws, conversation::ConversationCreate {
            agent_ids: conv.agent_ids,
            parent_id: side.then(|| conv.id.clone()),
            ..Default::default()
        })?;
        if conv.choice.is_some() {
            tx.execute(
                "UPDATE conversations SET ai_choice=(SELECT ai_choice FROM conversations WHERE id=?) WHERE id=?",
                params![conv.id, child.id],
            )?;
        }
        tx.advance::<QueueMachine>(&m.id, QueueEvent::Deliver, None)?;
        owner_origin::include(&mut m.owner_devices, &c);
        deliver(tx, &child, &m, None)?;
        changed(tx, ws, &conv.id)?;
        flow::next(tx, &child.id)?;
        flow::next(tx, &conv.id)?;
        conversation::get_for(tx, &child.id, conversation::reader(&c, tx)?.as_ref())
    })
}

#[derive(Deserialize, JsonSchema)]
struct GuideHelper {
    id: String,
    expected_turn: u32,
    text: String,
}

// This instruction is for one particular active attempt. Never convert it into
// a top-level task or another message for whoever happens to be working now.
fn guide(c: Ctx, i: GuideHelper) -> Result<MessageSent> {
    let ws = c.workspace()?;
    let live = c.k.ext::<Live>().ok_or_else(|| Error::internal("agents module is not registered"))?;
    let text = needed(&i.text, "A message needs some words.")?;
    if text.chars().count() > 4000 {
        return Err(Error::invalid("Keep your guidance under 4,000 characters."));
    }
    let (mut sent, push) = c.write(|tx| {
        let r = run::in_workspace(tx, ws, &i.id)?;
        let allowed = match &c.actor {
            Actor::Owner => true,
            Actor::Person { device_id, .. } => tx.member_can_write(device_id, ws)?,
            _ => false,
        };
        if !allowed
            || r.turn != i.expected_turn
            || !run::holds(tx, &i.id, r.turn)?
            || !run::helpers::guide_allowed(tx, ws, &i.id)?
            || Hand::of(tx, &c.actor)?.here(tx, &r.workspace_id)?.is_below(&r)
            || !live.steerable(&i.id, r.turn)
        {
            return Err(Error::conflict(
                "This agent can no longer take that guidance. Check the task before trying again.",
            ));
        }
        let message = QueuedMessage {
            id: new_id("msg"),
            conversation_id: r.conversation_id.clone(),
            text,
            sender: Sender::of(&c.actor),
            actor: Some(c.actor.clone()),
            owner_devices: owner_origin::authenticated(&c),
            to: vec![r.agent_id.clone()],
            follow_up: None,
            spoken: false,
            files: vec![],
            skills: vec![],
            expect_skills: None,
            requested_tool: None,
            handoff_to: None,
            reply_to: None,
            state: QueueState::Waiting,
            reason: String::new(),
            created_at: c.k.now(),
        };
        prepare(tx, &message, &r, &c.actor)
    })?;
    push.offer(&c, &live, &mut sent)?;
    Ok(sent)
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::write("messages.queue_now", "Send a queued message now")
            .describe("Stop the work in progress in that conversation and deliver this message at once.")
            .ui_only()
            .for_team(),
        |c: Ctx, i: QueueSteer| async move { interrupt(c, i) },
    );
    s.ops.add(
        Op::write("runs.guide", "Guide a working agent").ui_only().for_team(),
        |c: Ctx, i: GuideHelper| async move { guide(c, i) },
    );
    s.ops.add(
        Op::write("messages.queue_steer", "Add a waiting message to the current reply").ui_only().for_team(),
        |c: Ctx, i: QueueSteer| async move { steer(c, i) },
    );
    s.ops.add(
        Op::write("messages.queue_new_chat", "Move a waiting message to a new chat").ui_only().for_team(),
        |c: Ctx, i: QueueNewChat| async move { new_chat(c, i, false) },
    );
    s.ops.add(
        Op::write("messages.queue_side_chat", "Move a waiting message to a side chat").ui_only().for_team(),
        |c: Ctx, i: QueueNewChat| async move { new_chat(c, i, true) },
    );
}
