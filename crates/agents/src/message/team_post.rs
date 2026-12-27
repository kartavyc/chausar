//! Plain group correspondence. Never enter the agent router, even when a
//! person types an @name or posts while an agent is waiting for an answer.
use super::{Message, NewMessage, get, insert};
use crate::conversation::{self, ConversationKind, ConversationState};
use crate::types::{Part, Sender, needed};
use chausar_kernel::base::{self, WorkspaceKind, WorkspaceState};
use chausar_kernel::{Actor, Code, Ctx, Error, Op, Result, Role, Setup};
use schemars::JsonSchema;
use serde::Deserialize;
use sha2::{Digest, Sha256};

#[derive(Deserialize, JsonSchema)]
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
}

fn changed() -> Error {
    Error::conflict("The team or chat changed. Review it before posting.")
}

pub(super) fn can_post(team: &[chausar_server::devices::WorkspacePerson], actor: &Actor) -> bool {
    team.iter().any(|p| {
        p.role == Role::Member
            && match actor {
                Actor::Person { device_id, .. } => *device_id == p.device_id,
                Actor::Owner => true,
                _ => false,
            }
    })
}

fn post(c: Ctx, i: TeamPost) -> Result<Message> {
    let ws = c.workspace()?;
    let text = needed(&i.text, "A message needs some words.")?;
    if text.encode_utf16().count() > 4000 {
        return Err(Error::invalid("Keep a team post within 4,000 characters."));
    }
    let request = uuid::Uuid::parse_str(&i.request_id).map_err(|_| changed())?;
    c.write(|tx| {
        match &c.actor {
            Actor::Owner => {}
            Actor::Person { role: Role::Member, device_id } if tx.member_can_write(device_id, ws)? => {}
            _ => return Err(Error::new(Code::Denied, "Only a current member or owner can post here.")),
        }
        let room = base::workspace(tx, ws)?;
        let chat = conversation::in_workspace(tx, ws, &i.conversation_id)?;
        let mut agents = chat.agent_ids.clone();
        agents.sort_unstable();
        if room.kind != WorkspaceKind::Business
            || room.state != WorkspaceState::Active
            || chat.kind != ConversationKind::Group
            || chat.state != ConversationState::Open
            || agents != i.expected_agents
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
        if tx.query_row("SELECT EXISTS(SELECT 1 FROM messages WHERE id=?)", [&id], |r| r.get(0))? {
            let prior = get(tx, &id)?;
            if prior.workspace_id == ws
                && prior.conversation_id == chat.id
                && prior.sender == sender
                && matches!(prior.parts.as_slice(), [Part::TeamPost { text: body, attachments }] if body == &text && attachments.is_empty())
            {
                return Ok(prior);
            }
            return Err(changed());
        }
        let mut m = NewMessage::new(ws, &chat.id, &sender, vec![Part::TeamPost { text, attachments: vec![] }]);
        m.id = Some(id);
        get(tx, &insert(tx, m)?)
    })
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::write("messages.post_to_team", "Post to the team without asking an agent")
            .describe("Share plain text in an open group chat with a current workspace team. Mentions are ordinary text.")
            .ui_only()
            .for_team(),
        |c: Ctx, i: TeamPost| async move { post(c, i) },
    );
}
