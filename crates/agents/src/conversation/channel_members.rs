//! A human roster identifies participants, never grants access. Only the owner
//! can see the list. Each selected member can see their own status in the chat.
use super::{Conversation, ConversationCreate, ConversationKind, channel, clear_channel, in_workspace};
use chausar_kernel::base::{self, WorkspaceKind, WorkspaceState};
use chausar_kernel::kernel::{OwnerDevices, TaskPeople};
use chausar_kernel::people::{agents::AgentLevel, nothing_here};
use chausar_kernel::{Actor, Code, Ctx, Error, Ms, Op, Result, Role, Setup, Tx};
use chausar_server::devices::{team_access, workspace_reader};
use rusqlite::{Connection, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ChannelMemberSelection {
    revision: String,
    keys: Vec<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ChannelMemberQuery {
    /// Omit for a new chat. Existing chats return just the current selection.
    id: Option<String>,
    #[serde(default)]
    agent_ids: Vec<String>,
}

#[derive(Serialize, JsonSchema)]
struct ChannelMember {
    key: String,
    name: String,
}

#[derive(Serialize, JsonSchema)]
struct ChannelMembers {
    revision: String,
    people: Vec<ChannelMember>,
    pending_invite: bool,
}

fn changed() -> Error {
    Error::conflict("The team or chat changed. Review it before posting.")
}

// Private engine settings are unavailable to settings.get/set and stay off
// workspace transfers. Store only opaque, continuous grants, never names.
fn key(chat: &Conversation) -> String {
    format!("account:channel_members:{}:{}", chat.workspace_id, chat.id)
}

fn saved(db: &Connection, chat: &Conversation) -> Result<BTreeSet<String>> {
    Ok(base::setting(db, &key(chat))?.map(serde_json::from_value).transpose()?.unwrap_or_default())
}

pub(super) fn forget(tx: &Tx, chat: &Conversation) -> Result<()> {
    if clear_channel::eligible(chat) {
        tx.execute("DELETE FROM settings WHERE key=?", [key(chat)])?;
    }
    Ok(())
}

fn owner(c: &Ctx, db: &Connection) -> Result<Option<String>> {
    channel::settings_owner(c)?;
    let ws = c.workspace()?;
    let room = base::workspace(db, ws)?;
    if room.kind != WorkspaceKind::Business || room.state != WorkspaceState::Active {
        return Err(nothing_here());
    }
    Ok(match c.authenticated_device() {
        Some(id) => {
            let resolve = c.k.ext::<OwnerDevices>().ok_or_else(nothing_here)?;
            Some(resolve.0(db, id)?.ok_or_else(nothing_here)?.grant)
        }
        None if !c.is_host_owner() => return Err(nothing_here()),
        None => None,
    })
}

fn review(
    c: &Ctx,
    db: &Connection,
    owner: Option<String>,
    agents: &[String],
    now: Ms,
) -> Result<ChannelMembers> {
    let ws = c.workspace()?;
    let list = c.k.ext::<TaskPeople>().ok_or_else(nothing_here)?;
    let team = team_access(db, ws, &c.actor, now)?;
    // An agent restriction removed and restored while reviewing is a new decision.
    let devices: Vec<_> = team.readers.iter().map(|person| &person.device_id).collect();
    let epoch: i64 = db.query_row(
        "SELECT coalesce(max(seq),0) FROM events WHERE topic='devices' AND kind='updated'
         AND entity_id IN (SELECT value FROM json_each(?))",
        [serde_json::to_string(&devices)?],
        |row| row.get(0),
    )?;
    let mut eligible = BTreeSet::new();
    for person in team.readers {
        if person.role != Role::Member
            || c.k.scope_in(db, &person.device_id, ws)?.is_some_and(|s| s.least(agents) < AgentLevel::Chat)
        {
            continue;
        }
        // Use the same active grant as direct chats and reader preferences.
        // Linked devices count once, while a replacement grant starts fresh.
        let actor = Actor::Person { device_id: person.device_id, role: Role::Member };
        match workspace_reader(&c.clone().with_actor(actor), db, ws) {
            Ok(Some(grant)) => {
                eligible.insert(grant);
            }
            Ok(None) => {}
            Err(e) if e.code == Code::NotFound => {}
            Err(e) => return Err(e),
        }
    }
    let people: Vec<_> = list.0(db, ws, &c.actor)?
        .into_iter()
        .filter(|p| !p.owner && eligible.contains(&p.key))
        .map(|p| ChannelMember { key: p.key, name: p.name })
        .collect();
    let binding = serde_json::to_vec(&(ws, owner, agents, team.revision, epoch, &people))?;
    Ok(ChannelMembers {
        revision: hex::encode(Sha256::digest(binding)),
        people,
        pending_invite: team.pending_invite,
    })
}

fn check_agents(db: &Connection, ws: &str, agents: &[String]) -> Result<()> {
    if !(1..=12).contains(&agents.len()) {
        return Err(changed());
    }
    let mut active = db.prepare_cached(
        "SELECT 1 FROM agents WHERE workspace_id=? AND id=? AND state='active' AND NOT hidden",
    )?;
    for id in agents {
        if !active.exists([ws, id])? {
            return Err(changed());
        }
    }
    Ok(())
}

fn read(c: &Ctx, input: ChannelMemberQuery) -> Result<ChannelMembers> {
    let ws = c.workspace()?;
    c.read(|db| {
        let db = db.unchecked_transaction()?;
        let grant = owner(c, &db)?;
        if let Some(id) = input.id {
            let chat = in_workspace(&db, ws, &id)?;
            if !clear_channel::eligible(&chat)
                || !input.agent_ids.is_empty()
                || crate::queue::openai::private_chat(&db, &id)?
            {
                return Err(nothing_here());
            }
            let agents = crate::access::chat_readers(&db, ws, &id)?.ok_or_else(nothing_here)?;
            let mut current = review(c, &db, grant, &agents.into_iter().collect::<Vec<_>>(), c.k.now())?;
            let keys = saved(&db, &chat)?;
            current.people.retain(|p| keys.contains(&p.key));
            Ok(current)
        } else {
            check_agents(&db, ws, &input.agent_ids)?;
            review(c, &db, grant, &input.agent_ids, c.k.now())
        }
    })
}

pub(super) fn create(c: &Ctx, tx: &Tx, mut input: ConversationCreate) -> Result<Conversation> {
    let ws = c.workspace()?;
    let grant = owner(c, tx)?;
    let selection = input.members.take().ok_or_else(changed)?;
    if input.kind != Some(ConversationKind::Group)
        || input.parent_id.is_some()
        || input.origin.as_deref() == Some("history_import")
        || selection.keys.is_empty()
    {
        return Err(changed());
    }
    check_agents(tx, ws, &input.agent_ids)?;
    let current = review(c, tx, grant, &input.agent_ids, tx.now)?;
    let mut available: BTreeSet<_> = current.people.into_iter().map(|p| p.key).collect();
    if selection.revision != current.revision || selection.keys.iter().any(|k| !available.remove(k)) {
        return Err(changed());
    }
    let chat = super::create(tx, ws, input)?;
    // The regular creation event is enough. No global settings event for a private roster.
    tx.execute(
        "INSERT INTO settings(key,value,updated_at) VALUES(?,?,?)",
        params![key(&chat), serde_json::to_string(&selection.keys)?, tx.now],
    )?;
    Ok(chat)
}

pub(super) fn selected(c: &Ctx, db: &Connection, chat: &Conversation) -> Result<bool> {
    let Actor::Person { role: Role::Member, device_id } = &c.actor else { return Ok(false) };
    if !clear_channel::eligible(chat)
        || c.authenticated_device().is_some_and(|id| id != device_id)
        || c.model_request().is_some()
        || c.approval().is_some()
    {
        return Ok(false);
    }
    let keys = saved(db, chat)?;
    if keys.is_empty() {
        return Ok(false);
    }
    let grant = workspace_reader(c, db, &chat.workspace_id)?.ok_or_else(nothing_here)?;
    if !keys.contains(&grant) {
        return Ok(false);
    }
    match c.k.check_agent_access(db, &c.actor, &chat.workspace_id, &chat.id, AgentLevel::Chat) {
        Ok(()) => Ok(true),
        Err(e) if matches!(e.code, Code::Denied | Code::NotFound) => Ok(false),
        Err(e) => Err(e),
    }
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("conversations.channel_members", "See team chat members").ui_only().owner_only(),
        |c: Ctx, i: ChannelMemberQuery| async move { read(&c, i) },
    );
}
