//! The welcome and its answer live in the normal conversation transcript.

use super::{Agent, AgentState};
use crate::conversation::{self, Conversation, ConversationCreate, ConversationKind, ConversationState};
use crate::message::{self, NewMessage};
use crate::types::{About, Part, Sender};
use chausar_kernel::{Code, Error, NewEvent, Result, Tx, new_id};
use serde_json::json;

pub(crate) const ANSWER_PREFIX: &str = "first_task:";
const ABOUT: &str = "first_task";

pub(super) fn welcome(tx: &Tx, agent: &Agent) -> Result<()> {
    let (title, question, options) = match agent.origin.as_str() {
        "first-task:en" => (
            format!("First task with {}", agent.name),
            "What would you like me to work on first?",
            [
                "Help me plan a small first assignment with a clear result.",
                "Review relevant open work and suggest what to tackle next.",
                "Suggest a regular check-in and what it should flag.",
            ],
        ),
        "first-task:hi" => (
            format!("{} के साथ पहला काम", agent.name),
            "आप मुझसे सबसे पहले कौन-सा काम करवाना चाहेंगे?",
            [
                "स्पष्ट नतीजे वाले एक छोटे पहले काम की योजना बनाने में मेरी मदद करें।",
                "मौजूदा काम देखें और सुझाएँ कि आगे क्या करना चाहिए।",
                "एक नियमित जाँच सुझाएँ और बताएँ कि मुझे कब सूचना मिलनी चाहिए।",
            ],
        ),
        _ => return Ok(()),
    };
    let chat = conversation::create(
        tx,
        &agent.workspace_id,
        ConversationCreate {
            title: Some(title),
            agent_ids: vec![agent.id.clone()],
            about: Some(About { kind: ABOUT.into(), id: agent.id.clone() }),
            ..ConversationCreate::default()
        },
    )?;
    let id = new_id("msg");
    let question = Part::Question {
        id: format!("{ANSWER_PREFIX}{id}"),
        text: question.into(),
        options: options.into_iter().map(String::from).collect(),
        multiple: false,
        answer: None,
        answered_by: None,
        gone: None,
    };
    message::insert(
        tx,
        NewMessage {
            id: Some(id),
            ..NewMessage::new(
                &agent.workspace_id,
                &chat.id,
                &Sender::Agent { agent_id: agent.id.clone() },
                vec![question],
            )
        },
    )?;
    Ok(())
}

pub(crate) fn closed() -> Error {
    Error::new(Code::NotAllowedNow, "This question is closed.")
        .recovery("Send your answer as a new message if it still matters.")
}

/// Resolve the original card in the reviewed chat. A branch can display a copy but has fresh message IDs.
pub(crate) fn review(tx: &Tx, chat: &Conversation, id: &str) -> Result<Part> {
    let [agent_id] = chat.agent_ids.as_slice() else { return Err(closed()) };
    let Some(message_id) = id.strip_prefix(ANSWER_PREFIX) else { return Err(closed()) };
    if chat.kind != ConversationKind::Direct
        || chat.state != ConversationState::Open
        || chat.parent_id.is_some()
        || !chat.about.as_ref().is_some_and(|about| about.kind == ABOUT && about.id == *agent_id)
    {
        return Err(closed());
    }
    if chausar_kernel::hold::is_held(tx, &chat.workspace_id)? {
        return Err(Error::conflict("Wait for the current reply or resume the chat."));
    }
    let m = message::in_workspace(tx, &chat.workspace_id, message_id)
        .map_err(|e| if e.code == Code::NotFound { closed() } else { e })?;
    let agent = super::in_workspace(tx, &chat.workspace_id, agent_id)?;
    if m.conversation_id != chat.id
        || m.sender.agent_id() != Some(agent_id.as_str())
        || agent.hidden
        || agent.state != AgentState::Active
    {
        return Err(closed());
    }
    match m.parts.as_slice() {
        [part @ Part::Question { id: key, answer: None, gone: None, .. }] if key == id => Ok(part.clone()),
        _ => Err(closed()),
    }
}

pub(crate) fn record(
    tx: &Tx,
    chat: &Conversation,
    message: &str,
    mut part: Part,
    text: &str,
    sender: &Sender,
) -> Result<()> {
    let Part::Question { answer, answered_by, .. } = &mut part else { return Err(closed()) };
    *answer = Some(text.into());
    *answered_by = Some(sender.clone());
    message::set_part(tx, message, 0, &part)?;
    message::index(tx, message)?;
    tx.emit(NewEvent::new(
        &chat.workspace_id,
        "messages",
        "updated",
        message,
        json!({"conversation_id": chat.id}),
    ))?;
    Ok(())
}
