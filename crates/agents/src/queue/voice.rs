//! The ordinary queue stores the transcript. Only its original, unedited input may
//! consume the matching WAV, once, on the account and model the owner agreed to.
use super::{MessageSend, MessageSent, QueuedMessage, SendMode, agent, conversation, kind, run};
use crate::{context::Told, conversation::ConversationState, message, types::Part};
use chausar_kernel::{Actor, Code, Ctx, Error, Kernel, Op, Result, Setup, Tx};
use chausar_providers::{Choice, ProviderHub, Resolved, VoiceAttachment, runtime::PromptGuard};
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct VoiceDestination {
    agent_id: String,
    conversation_id: Option<String>,
    /// The reviewed selection for a new chat. Existing chats always use their saved choice.
    choice: Option<Choice>,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct VoiceRecipient {
    agent_id: String,
    provider_id: String,
    provider_name: String,
    client_id: String,
    model: String,
}

// The same program can switch signed-in accounts without replacing its client.
// Include that change in the opaque value the owner reviewed.
fn voice_client(db: &Connection, hub: &ProviderHub, r: &Resolved) -> Result<String> {
    use sha2::{Digest, Sha256};
    let revision = hub.review_account_revision(db, r)?;
    Ok(hex::encode(Sha256::digest(serde_json::to_vec(&(&r.client_id, revision))?)))
}

fn recipient(
    db: &Connection,
    k: &Kernel,
    ws: &str,
    dest: &VoiceDestination,
) -> Result<Option<VoiceRecipient>> {
    let Some(hub) = k.ext::<ProviderHub>() else { return Ok(None) };
    let agent = agent::in_workspace(db, ws, &dest.agent_id)?;
    if agent.hidden || agent.state != agent::AgentState::Active {
        return Ok(None);
    }
    let choice = if let Some(id) = &dest.conversation_id {
        let chat = conversation::in_workspace(db, ws, id)?;
        if !conversation::direct_context(db, &chat)?
            || chat.state != ConversationState::Open
            || chat.agent_ids.as_slice() != [agent.id.as_str()]
        {
            return Ok(None);
        }
        chat.choice
    } else {
        dest.choice.clone()
    };
    let pick = agent.ai(choice.as_ref());
    let Ok(r) = hub.resolve_in(db, ws, &pick) else { return Ok(None) };
    let Some(model) = hub.voice_model(db, &r)? else { return Ok(None) };
    Ok(Some(VoiceRecipient {
        agent_id: agent.id,
        client_id: voice_client(db, &hub, &r)?,
        provider_id: r.provider_id,
        provider_name: r.provider_name,
        model,
    }))
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct VoiceMessage {
    conversation_id: String,
    text: String,
    recipient: VoiceRecipient,
    #[schemars(length(max = 5120060))]
    audio: String,
}

struct Binding {
    recipient: VoiceRecipient,
    conversation_id: String,
    workspace_id: String,
    device: Option<String>,
    text: String,
}

pub(super) struct Clip {
    binding: Binding,
    wav: VoiceAttachment,
}

#[derive(Default)]
struct Recordings(Mutex<HashMap<String, Clip>>);

pub(super) fn discard(c: &Ctx, id: &str) {
    if let Some(store) = c.k.ext::<Recordings>() {
        store.0.lock().unwrap_or_else(|e| e.into_inner()).remove(id);
    }
}

impl Binding {
    fn current(&self, tx: &Tx, k: &Kernel) -> Result<bool> {
        if let Some(id) = &self.device
            && !super::owner_origin::device_is_current(tx, id)?
        {
            return Ok(false);
        }
        let dest = VoiceDestination {
            agent_id: self.recipient.agent_id.clone(),
            conversation_id: Some(self.conversation_id.clone()),
            choice: None,
        };
        Ok(recipient(tx, k, &self.workspace_id, &dest)?.as_ref() == Some(&self.recipient))
    }

    fn unchanged(&self, tx: &Tx, id: &str) -> Result<bool> {
        let m = message::get(tx, id)?;
        Ok(m.workspace_id == self.workspace_id
            && m.conversation_id == self.conversation_id
            && m.sender == crate::types::Sender::Owner
            && m.state == message::MessageState::Complete
            && m.edited_at.is_none()
            && matches!(m.parts.as_slice(), [Part::Text { text }] if text == &self.text))
    }
}

// Publish under the same write lock as the queue entry so a quick worker cannot miss it.
// A cancelled queue, a restart or a long wait leaves just the ordinary transcript.
pub(super) fn remember(c: &Ctx, tx: &Tx, m: &QueuedMessage, clip: Clip) -> Result<()> {
    crate::incoming_call::owner(c, tx)?;
    if !clip.binding.current(tx, &c.k)? {
        return Ok(());
    }
    let Some(store) = c.k.ext::<Recordings>() else { return Ok(()) };
    let mut pending = store.0.lock().unwrap_or_else(|e| e.into_inner());
    if pending.len() >= 8 {
        return Ok(());
    }
    let id = m.id.clone();
    pending.insert(id.clone(), clip);
    let weak = Arc::downgrade(&store);
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(120)).await;
        if let Some(store) = weak.upgrade() {
            store.0.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
        }
    });
    Ok(())
}

pub(crate) fn take(
    c: &Ctx,
    tx: &Tx,
    run: &run::Run,
    r: &Resolved,
    inputs: &[Told],
    guard: &mut Option<PromptGuard>,
) -> Result<Option<VoiceAttachment>> {
    let Some(store) = c.k.ext::<Recordings>() else { return Ok(None) };
    let mut messages = inputs.iter().filter(|i| i.kind == kind::MESSAGE);
    let Some(input) = messages.next() else { return Ok(None) };
    let Some(id) = input.reference.clone() else { return Ok(None) };
    let Some(Clip { binding, wav }) = store.0.lock().unwrap_or_else(|e| e.into_inner()).remove(&id) else {
        return Ok(None);
    };
    let to = &binding.recipient;
    let Some(hub) = c.k.ext::<ProviderHub>() else { return Ok(None) };
    if messages.next().is_some()
        || run.actor != Actor::Owner
        || run.kind != run::RunKind::Chat
        || run.parent_run_id.is_some()
        || run.task_id.is_some()
        || run.agent_id != to.agent_id
        || run.workspace_id != binding.workspace_id
        || run.conversation_id != binding.conversation_id
        || r.provider_id != to.provider_id
        || voice_client(tx, &hub, r)? != to.client_id
        || r.model.as_ref().is_some_and(|m| m != &to.model)
        || !binding.current(tx, &c.k)?
        || !binding.unchanged(tx, &id)?
    {
        return Ok(None);
    }
    // The HTTP guard runs on every chunk. Resolve grants again only after a database change.
    let observer = Mutex::new((c.k.db().observe_commits()?, None));
    let prior = guard.take();
    let (k, cancel, run) = (c.k.clone(), c.cancel.clone(), run.clone());
    *guard = Some(Arc::new(move || {
        if let Some(check) = &prior {
            check()?;
        }
        let stopped = || Error::new(Code::Cancelled, "This work was stopped.");
        if cancel.is_cancelled() {
            return Err(stopped());
        }
        let mut seen = observer.lock().unwrap_or_else(|e| e.into_inner());
        let version = seen.0.version()?;
        if seen.1 != Some(version) {
            k.db().write(|tx| {
                if !run::holds(tx, &run.id, run.turn)?
                    || !crate::access::run_is_allowed(tx, &run)?
                    || !binding.current(tx, &k)?
                    || !binding.unchanged(tx, &id)?
                {
                    return Err(stopped());
                }
                Ok(())
            })?;
            seen.1 = Some(version);
        }
        Ok(())
    }));
    Ok(Some(wav))
}

async fn send(c: Ctx, i: VoiceMessage) -> Result<MessageSent> {
    c.read(|db| crate::incoming_call::owner(&c, db))?;
    let input = MessageSend {
        conversation_id: i.conversation_id.clone(),
        text: i.text.trim().to_owned(),
        expected_agents: Some(vec![i.recipient.agent_id.clone()]),
        to: vec![i.recipient.agent_id.clone()],
        mode: Some(SendMode::Queue),
        spoken: true,
        ..Default::default()
    };
    let binding = Binding {
        recipient: i.recipient,
        conversation_id: i.conversation_id,
        workspace_id: c.workspace()?.to_owned(),
        device: c.protected_device().map(str::to_owned),
        text: input.text.clone(),
    };
    let clip =
        VoiceAttachment::wav(binding.recipient.model.clone(), i.audio).map(|wav| Clip { binding, wav });
    super::send_inner(&c, input, None, None, clip).await
}

pub(super) fn register(s: &mut Setup) {
    s.provide(Arc::new(Recordings::default()));
    s.ops.add(
        Op::read("voice.chat_target", "Check whether the selected AI accepts voice messages")
            .ui_only()
            .owner_only(),
        |c: Ctx, dest: VoiceDestination| async move {
            c.read(|db| {
                crate::incoming_call::owner(&c, db)?;
                recipient(db, &c.k, c.workspace()?, &dest)
            })
        },
    );
    s.ops.add(
        Op::write("voice.send_message", "Send a recording with its transcript for this reply")
            .ui_only()
            .owner_only(),
        send,
    );
}

#[cfg(test)]
mod tests;
