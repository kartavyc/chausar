//! Human group correspondence. Never enter the agent router, even when a
//! person types an @name or posts while an agent is waiting for an answer.
use super::{Message, NewMessage, get, insert, parts, shareable};
use crate::conversation::{self, Conversation, ConversationKind, ConversationState};
use crate::types::{ForwardAttachment, Part, Sender};
use chausar_files::Store;
use chausar_kernel::base::{self, WorkspaceKind, WorkspaceState};
use chausar_kernel::people::agents::AgentLevel;
use chausar_kernel::{Actor, Code, Ctx, Error, Ms, Op, Result, Role, Setup, Tx};
use chausar_server::devices::WorkspacePerson;
use rusqlite::{OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct TeamAttachmentRevision {
    id: String,
    version: u32,
    sha256: String,
    /// A rename does not change the file version or digest.
    name: String,
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct TeamPost {
    conversation_id: String,
    text: String,
    /// A new UUID per draft. Retry a lost receipt with the same key.
    request_id: String,
    /// Agent ids in sorted order.
    expected_agents: Vec<String>,
    /// Workspace review from people.audiences with for_post enabled.
    expected_access: String,
    /// Workspace file ids in the order to show them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    files: Vec<String>,
    /// Required when attaching files, in the same order as files.
    #[serde(skip_serializing_if = "Option::is_none")]
    expect_files: Option<Vec<TeamAttachmentRevision>>,
    /// A message to reply to in this same chat.
    #[serde(skip_serializing_if = "Option::is_none")]
    reply_to: Option<String>,
    /// The revision shown when choosing the reply, required exactly for replies.
    #[serde(skip_serializing_if = "Option::is_none")]
    expected_reply_updated_at: Option<Ms>,
}

fn changed() -> Error {
    Error::conflict("The team or chat changed. Review it before posting.")
}

pub(super) fn can_post(team: &[WorkspacePerson], actor: &Actor) -> bool {
    team.iter().any(|p| {
        p.role == Role::Member
            && match actor {
                Actor::Person { device_id, .. } => *device_id == p.device_id,
                Actor::Owner => true,
                _ => false,
            }
    })
}

fn check_author(c: &Ctx, tx: &Tx, ws: &str) -> Result<()> {
    let allowed = match &c.actor {
        Actor::Owner => match c.authenticated_device() {
            Some(id) => tx
                .prepare_cached("SELECT 1 FROM devices WHERE id=? AND role='owner' AND revoked_at IS NULL")?
                .exists([id])?,
            None => !c.is_paired(),
        },
        Actor::Person { role: Role::Member, device_id } => tx.member_can_write(device_id, ws)?,
        _ => false,
    };
    if allowed && c.model_request().is_none() {
        Ok(())
    } else {
        Err(Error::new(Code::Denied, "Only a current member or owner can post here."))
    }
}

fn check_reply(c: &Ctx, tx: &Tx, chat: &Conversation, id: &str) -> Result<Ms> {
    let updated_at = tx
        .query_row(
            "SELECT updated_at FROM messages WHERE id=? AND workspace_id=? AND conversation_id=?",
            params![id, chat.workspace_id, chat.id],
            |r| r.get::<_, Ms>(0),
        )
        .optional()?
        .ok_or_else(changed)?;
    if !shareable(tx, &chat.workspace_id, &chat.id, id, updated_at)? {
        return Err(changed());
    }
    c.k.check_agent_access(tx, &c.actor, &chat.workspace_id, id, AgentLevel::View)?;
    let parts = parts(tx, id)?;
    if parts.iter().any(|p| matches!(p, Part::ImportedTurn { .. } | Part::AutomatedUpdate { .. }))
        || !parts.iter().any(|p| match p {
            Part::Text { text } => !text.trim().is_empty(),
            Part::File { .. } | Part::TeamPost { .. } => true,
            _ => false,
        })
    {
        return Err(changed());
    }
    Ok(updated_at)
}

fn attachments(
    c: &Ctx,
    tx: &Tx,
    chat: &Conversation,
    team: &[WorkspacePerson],
    revisions: &[TeamAttachmentRevision],
) -> Result<Vec<ForwardAttachment>> {
    if revisions.is_empty() {
        return Ok(vec![]);
    }
    let stale = || Error::conflict("An attachment changed. Check the file and attach it again.");
    let ws = &chat.workspace_id;
    let agents = crate::access::chat_readers(tx, ws, &chat.id)?.ok_or_else(stale)?;
    // People limited to selected agents cannot open workspace Files. Match the
    // access checks used to forward files into a team chat.
    for person in team {
        if let Some(scope) = c.k.scope_in(tx, &person.device_id, ws)?
            && (matches!(&c.actor, Actor::Person { device_id, .. } if device_id == &person.device_id)
                || scope.least(&agents) >= AgentLevel::View)
        {
            return Err(stale());
        }
    }
    let store = Store::new(c.k.clone());
    revisions
        .iter()
        .map(|r| {
            let file = store
                .forwardable_revision(tx, ws, &r.id, r.version, &r.sha256)
                .map_err(|_| stale())?
                .ok_or_else(stale)?;
            Ok(ForwardAttachment {
                file_id: file.id,
                version: file.version,
                sha256: file.sha256,
                name: file.name,
                mime: file.mime,
                size: file.size,
            })
        })
        .collect()
}

fn post(c: Ctx, i: TeamPost) -> Result<Message> {
    let ws = c.workspace()?;
    let text = i.text.trim().to_owned();
    let revisions = i.expect_files.as_deref().unwrap_or_default();
    if text.is_empty() && i.files.is_empty() {
        return Err(Error::invalid("A message needs some words."));
    }
    if text.encode_utf16().count() > 4000 {
        return Err(Error::invalid("Keep a team post within 4,000 characters."));
    }
    if i.files.len() > 20 {
        return Err(Error::invalid("Attach up to 20 files at a time."));
    }
    if revisions.iter().map(|file| &file.id).ne(&i.files)
        || i.files.iter().enumerate().any(|(n, id)| i.files[..n].contains(id))
    {
        return Err(Error::invalid("The attachments do not match the files you selected."));
    }
    let request = uuid::Uuid::parse_str(&i.request_id).map_err(|_| changed())?;
    c.write(|tx| {
        check_author(&c, tx, ws)?;
        let room = base::workspace(tx, ws)?;
        let chat = conversation::in_workspace(tx, ws, &i.conversation_id)?;
        c.k.check_agent_access(tx, &c.actor, ws, &chat.id, AgentLevel::Chat)?;
        let mut agents = chat.agent_ids.clone();
        agents.sort_unstable();
        if room.kind != WorkspaceKind::Business
            || room.state != WorkspaceState::Active
            || chat.kind != ConversationKind::Group
            || chat.state != ConversationState::Open
            || agents != i.expected_agents
            || crate::queue::openai::private_chat(tx, &chat.id)?
        {
            return Err(changed());
        }
        // A role change, new reader or invitation must be reviewed first.
        // Reordering agents leaves the audience alone.
        let team = chausar_server::devices::team_access(tx, ws, &c.actor, tx.now)?;
        if team.revision != i.expected_access || !can_post(&team.readers, &c.actor) {
            return Err(changed());
        }
        let sender = Sender::of(&c.actor);
        let key = serde_json::to_vec(&(ws, &chat.id, &sender, request.simple().to_string()))?;
        let id = format!("msg_{}", hex::encode(Sha256::digest(key)));
        let reply = i.reply_to.as_deref().map(|id| check_reply(&c, tx, &chat, id)).transpose()?;
        if reply != i.expected_reply_updated_at {
            return Err(changed());
        }
        let attachments = attachments(&c, tx, &chat, &team.readers, revisions)?;
        // The UUID identifies the post, while this marker binds the receipt to
        // the original review. Keep the marker outside the visible message parts.
        let receipt = |files: &[ForwardAttachment]| -> Result<String> {
            let review = serde_json::to_vec(&(&agents, &i.expected_access, &i.reply_to, reply, files))?;
            Ok(format!("team-post:{}", hex::encode(Sha256::digest(review))))
        };
        let prior: Option<Option<String>> = tx
            .query_row(
                "SELECT p.item FROM messages m LEFT JOIN message_parts p ON p.message_id=m.id AND p.idx=0 WHERE m.id=?",
                [&id],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(prior_review) = prior {
            let prior = get(tx, &id)?;
            // Current access and the bytes were checked above. Use the original
            // display metadata for a lost receipt even if Files now has another name.
            if let [Part::TeamPost { text: body, attachments: files }] = prior.parts.as_slice()
                && prior.workspace_id == ws
                && prior.conversation_id == chat.id
                && prior.sender == sender
                && prior.reply_to == i.reply_to
                && body == &text
                && files.len() == revisions.len()
                && files.iter().zip(revisions).all(|(f, r)| f.file_id == r.id
                    && f.version == r.version && f.sha256 == r.sha256 && f.name == r.name)
                && prior_review.as_deref() == Some(receipt(files)?.as_str())
            {
                return Ok(prior);
            }
            return Err(changed());
        }
        if attachments.iter().zip(revisions).any(|(f, r)| f.name != r.name) {
            return Err(Error::conflict("An attachment changed. Check the file and attach it again."));
        }
        let review = receipt(&attachments)?;
        // Creation is journaled in this same transaction. Erasing a post must
        // never make a retry publish it again.
        if tx.prepare_cached("SELECT 1 FROM events WHERE workspace_id=? AND topic='messages' AND kind='created' AND entity_id=?")?
            .exists([ws, &id])?
        {
            return Err(changed());
        }
        let mut m = NewMessage::new(ws, &chat.id, &sender, vec![Part::TeamPost { text, attachments }]);
        m.id = Some(id.clone());
        m.reply_to = i.reply_to;
        insert(tx, m)?;
        tx.execute("UPDATE message_parts SET item=? WHERE message_id=? AND idx=0", params![review, id])?;
        get(tx, &id)
    })
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::write("messages.post_to_team", "Post to the team without asking an agent")
            .describe("Share a message, a reply or reviewed workspace files with people in an open team chat. Mentions are ordinary text.")
            .ui_only()
            .for_team(),
        |c: Ctx, i: TeamPost| async move { post(c, i) },
    );
}
