//! Review and post the same human message in one workspace. A forward is
//! correspondence, so it uses the team post format and never enters routing.
use super::{Message, NewMessage, get, in_workspace, insert, shareable, team_post};
use crate::access;
use crate::conversation::{self, Conversation, ConversationKind, ConversationState};
use crate::types::{ForwardAttachment, Part, Sender};
use chausar_files::Store;
use chausar_kernel::base::{self, WorkspaceKind, WorkspaceState};
use chausar_kernel::people::agents::AgentLevel;
use chausar_kernel::{Actor, Code, Ctx, Error, Ms, Op, Result, Role, Setup};
use chausar_server::devices::{WorkspacePerson, team_access};
use regex::Regex;
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::sync::LazyLock;

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ForwardSource {
    source_id: String,
    source_updated_at: Ms,
    conversation_id: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ForwardMessage {
    source: ForwardSource,
    revision: String,
    request_id: String,
}

#[derive(Serialize, JsonSchema)]
struct ForwardDestination {
    id: String,
    title: String,
}

#[derive(Serialize, JsonSchema)]
struct ForwardReview {
    destination: ForwardDestination,
    readers: Vec<WorkspacePerson>,
    pending_invite: bool,
    text: String,
    attachments: Vec<ForwardAttachment>,
    revision: String,
}

fn changed() -> Error {
    Error::conflict("The message, channel or access changed. Check them before forwarding.")
}

fn source_changed() -> Error {
    Error::conflict("The message changed. Open its menu again to review the new text.")
}

fn attachment_changed() -> Error {
    Error::conflict(
        "A file changed or is unavailable to this channel. Check the attachments before forwarding.",
    )
}

fn channel(chat: &Conversation) -> bool {
    chat.kind == ConversationKind::Group
        && chat.state == ConversationState::Open
        && chat.channel_id.is_none()
        && chat.parent_id.is_none()
        && chat.origin != "history_import"
}

fn content(source: &Message) -> Result<(String, Vec<ForwardAttachment>)> {
    static COMMENTS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)<!--.*?(?:-->|$)").unwrap());
    let mut words = vec![];
    let mut files = vec![];
    for part in &source.parts {
        match part {
            Part::Text { text } => words.push(text.as_str()),
            Part::TeamPost { text, attachments } => {
                words.push(text.as_str());
                files.extend(attachments.iter().cloned());
            }
            Part::File {
                file_id,
                version: Some(version),
                sha256: Some(sha256),
                excluded_at: None,
                name,
                mime,
                size,
            } => {
                files.push(ForwardAttachment {
                    file_id: file_id.clone(),
                    version: *version,
                    sha256: sha256.clone(),
                    name: name.clone(),
                    mime: mime.clone(),
                    size: *size,
                });
            }
            Part::File { .. } => return Err(attachment_changed()),
            Part::ImportedTurn { .. } => return Err(source_changed()),
            _ => {}
        }
    }
    let text = COMMENTS.replace_all(&words.join("\n\n"), "").trim().to_string();
    if (text.is_empty() && files.is_empty()) || text.encode_utf16().count() > 4000 || files.len() > 20 {
        return Err(source_changed());
    }
    Ok((text, files))
}

fn checked_files(
    db: &Connection,
    c: &Ctx,
    ws: &str,
    files: &[ForwardAttachment],
) -> Result<Vec<(String, Ms)>> {
    let store = Store::new(c.k.clone());
    files
        .iter()
        .map(|file| {
            let f = store
                .forwardable_revision(db, ws, &file.file_id, file.version, &file.sha256)
                .map_err(|_| attachment_changed())?
                .filter(|f| f.name == file.name && f.mime == file.mime && f.size == file.size)
                .ok_or_else(attachment_changed)?;
            Ok((f.path, f.updated_at))
        })
        .collect()
}

fn review(c: &Ctx, db: &Connection, ws: &str, i: &ForwardSource, now: Ms) -> Result<ForwardReview> {
    if !matches!(c.actor, Actor::Owner | Actor::Person { role: Role::Member, .. }) {
        return Err(Error::new(Code::Denied, "Only a current member or owner can post here."));
    }
    let workspace = base::workspace(db, ws)?;
    let destination = conversation::in_workspace(db, ws, &i.conversation_id)?;
    if workspace.kind != WorkspaceKind::Business
        || workspace.state != WorkspaceState::Active
        || !channel(&destination)
        || crate::queue::openai::private_chat(db, &destination.id)?
    {
        return Err(changed());
    }
    let team = team_access(db, ws, &c.actor, now)?;
    if !team_post::can_post(&team.readers, &c.actor) {
        return Err(changed());
    }
    let source = in_workspace(db, ws, &i.source_id)?;
    c.k.check_agent_access(db, &c.actor, ws, &source.id, AgentLevel::View)?;
    c.k.check_agent_access(db, &c.actor, ws, &destination.id, AgentLevel::Chat)?;
    if source.conversation_id == destination.id
        || source.updated_at != i.source_updated_at
        || !matches!(source.sender, Sender::Owner | Sender::Person { .. })
        || !shareable(db, ws, &source.conversation_id, &source.id, source.updated_at)?
    {
        return Err(source_changed());
    }
    let from = access::chat_readers(db, ws, &source.conversation_id)?.ok_or_else(source_changed)?;
    let to = access::chat_readers(db, ws, &destination.id)?.ok_or_else(changed)?;
    let (text, attachments) = content(&source)?;
    if !attachments.is_empty()
        && let Actor::Person { device_id, .. } = &c.actor
        && c.k.scope_in(db, device_id, ws)?.is_some()
    {
        return Err(attachment_changed());
    }
    let mut readers = vec![];
    for reader in team.readers {
        if let Some(scope) = c.k.scope_in(db, &reader.device_id, ws)? {
            if scope.least(&to) < AgentLevel::View {
                continue;
            }
            if scope.least(&from) < AgentLevel::View {
                return Err(changed());
            }
            // A device whose agents are assigned cannot open workspace files.
            if !attachments.is_empty() {
                return Err(attachment_changed());
            }
        }
        readers.push(reader);
    }
    let files = checked_files(db, c, ws, &attachments)?;
    let latest_chat_change: i64 = db.query_row(
        "SELECT coalesce(max(seq),0) FROM events WHERE workspace_id=?1
         AND entity_id IN (?2,?3) AND topic IN ('conversations','conversation')",
        params![ws, source.conversation_id, destination.id],
        |r| r.get(0),
    )?;
    let mut agents = destination.agent_ids;
    agents.sort_unstable();
    let destination = ForwardDestination { id: destination.id, title: destination.title };
    let revision = hex::encode(Sha256::digest(serde_json::to_vec(&json!([
        &c.actor,
        ws,
        workspace.name,
        &source.id,
        &source.conversation_id,
        source.updated_at,
        &source.sender,
        &destination,
        &from,
        &to,
        agents,
        &team.revision,
        &readers,
        team.pending_invite,
        latest_chat_change,
        &text,
        &attachments,
        files,
    ]))?));
    Ok(ForwardReview {
        destination,
        readers,
        pending_invite: team.pending_invite,
        text,
        attachments,
        revision,
    })
}

fn forward(c: &Ctx, i: ForwardMessage) -> Result<Message> {
    let ws = c.workspace()?;
    let request = uuid::Uuid::parse_str(&i.request_id).map_err(|_| changed())?;
    c.write(|tx| {
        let seen = review(c, tx, ws, &i.source, tx.now)?;
        if seen.revision != i.revision {
            return Err(changed());
        }
        let sender = Sender::of(&c.actor);
        let key = serde_json::to_vec(&("forward", ws, &sender, request.simple().to_string()))?;
        let id = format!("msg_{}", hex::encode(&Sha256::digest(key)[..16]));
        let prior: Option<Option<String>> = tx.query_row(
            "SELECT item FROM message_parts WHERE message_id=? AND idx=0",
            [&id],
            |r| r.get(0),
        ).optional()?;
        if let Some(prior) = prior {
            let message = get(tx, &id)?;
            if prior.as_deref() == Some(i.revision.as_str())
                && message.conversation_id == seen.destination.id
                && message.workspace_id == ws
                && message.sender == sender
                && matches!(message.parts.as_slice(), [Part::TeamPost { text, attachments }]
                    if text == &seen.text && attachments == &seen.attachments)
            {
                return Ok(message);
            }
            return Err(changed());
        }
        // A retry after the post was removed must not bring it back.
        if tx.prepare_cached("SELECT 1 FROM events WHERE workspace_id=? AND topic='messages' AND kind='created' AND entity_id=?")?
            .exists([ws, &id])?
        {
            return Err(changed());
        }
        let mut message = NewMessage::new(
            ws,
            &seen.destination.id,
            &sender,
            vec![Part::TeamPost { text: seen.text, attachments: seen.attachments }],
        );
        message.id = Some(id.clone());
        insert(tx, message)?;
        tx.execute("UPDATE message_parts SET item=? WHERE message_id=? AND idx=0", params![i.revision, id])?;
        get(tx, &id)
    })
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("messages.forward_preview", "Review a message before forwarding").ui_only(),
        |c: Ctx, i: ForwardSource| async move {
            let ws = c.workspace()?;
            c.read(|db| {
                let snapshot = db.unchecked_transaction()?;
                review(&c, &snapshot, ws, &i, c.k.now())
            })
        },
    );
    s.ops.add(
        Op::write("messages.forward", "Forward a reviewed message to a channel").ui_only().for_team(),
        |c: Ctx, i: ForwardMessage| async move { forward(&c, i) },
    );
}
