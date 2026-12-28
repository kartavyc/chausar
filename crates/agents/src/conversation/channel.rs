//! A discussion owns its timeline. Resolve the roster, lead and AI at the
//! channel, even for an old client with the discussion already open.
use super::{
    Conversation, ConversationEvent, ConversationKind, ConversationMachine, ConversationState, New, get_for,
    in_workspace, insert, reader,
};
use crate::{message, run};
use chausar_kernel::{Actor, ById, Ctx, Error, NewEvent, Op, Result, Role, Setup, Tx};
use rusqlite::{Connection, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct StartDiscussion {
    channel_id: String,
    title: String,
}

fn is_root(chat: &Conversation) -> bool {
    chat.kind == ConversationKind::Group
        && chat.channel_id.is_none()
        && chat.parent_id.is_none()
        && chat.origin != "history_import"
}

fn root(chat: &Conversation) -> Result<()> {
    if !is_root(chat) {
        return Err(Error::invalid("Choose a team chat to start a discussion."));
    }
    Ok(())
}

pub(crate) fn writer(tx: &Tx, c: &Ctx, ws: &str) -> Result<()> {
    if let Actor::Person { role, device_id } = &c.actor
        && (*role != Role::Member || !tx.member_can_write(device_id, ws)?)
    {
        return Err(Error::conflict("The team or chat changed. Review it before posting."));
    }
    Ok(())
}

fn start(c: Ctx, i: StartDiscussion) -> Result<Conversation> {
    let ws = c.workspace()?;
    let title = i.title.trim();
    if title.is_empty() || title.chars().count() > 120 || title.chars().any(char::is_control) {
        return Err(Error::invalid("Use a chat title of up to 120 characters on one line."));
    }
    c.write(|tx| {
        writer(tx, &c, ws)?;
        let channel = in_workspace(tx, ws, &i.channel_id)?;
        root(&channel)?;
        if channel.state == ConversationState::Archived || channel.agent_ids.is_empty() {
            return Err(Error::conflict("The team or chat changed. Review it before posting."));
        }
        let id = insert(
            tx,
            ws,
            New {
                title: title.into(),
                kind: ConversationKind::Group,
                agent_ids: &[],
                about: None,
                parent: None,
                origin: tx.actor().into(),
            },
        )?;
        tx.execute("UPDATE conversations SET channel_id=? WHERE id=?", [&channel.id, &id])?;
        get_for(tx, &id, reader(&c, tx)?.as_ref())
    })
}

pub(crate) fn children(db: &Connection, ws: &str, id: &str) -> Result<Vec<String>> {
    Ok(db
        .prepare_cached(
            "SELECT id FROM conversations WHERE workspace_id=? AND channel_id=? AND kind='group'",
        )?
        .query_map([ws, id], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

pub(super) fn archive(tx: &Tx, channel: &Conversation) -> Result<()> {
    for id in children(tx, &channel.workspace_id, &channel.id)? {
        if tx.execute(
            "UPDATE conversations SET before_channel_archive=state WHERE id=? AND state<>'archived'",
            [&id],
        )? == 0
        {
            continue;
        }
        tx.advance::<ConversationMachine>(&id, ConversationEvent::Archive, None)?;
        run::stop_conversation(tx, &id, "The conversation was archived.")?;
    }
    Ok(())
}

pub(super) fn restore(tx: &Tx, channel: &Conversation) -> Result<()> {
    for id in children(tx, &channel.workspace_id, &channel.id)? {
        let previous: Option<String> =
            tx.query_row("SELECT before_channel_archive FROM conversations WHERE id=?", [&id], |r| r.get(0))?;
        let Some(previous) = previous else { continue };
        tx.advance::<ConversationMachine>(&id, ConversationEvent::Restore, None)?;
        tx.execute("UPDATE conversations SET before_channel_archive=NULL WHERE id=?", [&id])?;
        if previous == "paused" {
            tx.advance::<ConversationMachine>(&id, ConversationEvent::Pause, None)?;
        } else {
            run::next(tx, &id)?;
        }
    }
    Ok(())
}

/// Check all ways into a team chat, including agents.ask and retrying a failed run.
pub(crate) fn check_destination(db: &Connection, ws: &str, chat: &str, agent: &str) -> Result<()> {
    chausar_kernel::hold::require_running(db, ws)?;
    if db
        .prepare_cached(
            "SELECT 1 FROM conversations c WHERE c.id=?1 AND c.workspace_id=?2 AND c.kind='group'
         AND (c.state='archived' OR NOT EXISTS(
           SELECT 1 FROM conversations p JOIN conversation_agents a ON a.conversation_id=p.id
           WHERE p.id=coalesce(c.channel_id,c.id) AND p.workspace_id=c.workspace_id AND p.kind='group'
            AND p.state<>'archived' AND a.agent_id=?3))",
        )?
        .exists([chat, ws, agent])?
    {
        return Err(Error::conflict("The agent for this message changed. Check the chat again."));
    }
    Ok(())
}

/// Remove permission to finish a reply or a linked assignment in the same
/// transaction that removes its recipient. Keep completed work as history.
pub(super) fn roster_changed(tx: &Tx, channel: &Conversation, ids: &[String]) -> Result<()> {
    let ws = &channel.workspace_id;
    tx.execute(
        "UPDATE conversations SET channel_revision=? WHERE id=?",
        params![uuid::Uuid::new_v4().simple().to_string(), channel.id],
    )?;
    let mut rooms = children(tx, ws, &channel.id)?;
    rooms.push(channel.id.clone());
    for id in rooms {
        if id != channel.id {
            message::forget_sessions(tx, &id, 0)?;
            tx.emit(NewEvent::new(ws, "conversations", "updated", &id, json!({"audience_changed":true})))?;
        }
        let removed = run::many(
            tx,
            &format!(
                "workspace_id=?1 AND state IN {} AND agent_id NOT IN (SELECT value FROM json_each(?3))
              AND (conversation_id=?2 OR task_id IN (SELECT t.id FROM tasks t WHERE t.workspace_id=?1
                AND t.about->>'$.type'='conversation' AND t.about->>'$.id'=?2 AND t.run_id=runs.id))",
                run::OPEN
            ),
            params![ws, id, serde_json::to_string(ids)?],
        )?;
        for r in removed {
            run::flow::stop(tx, &r.id, "The agent for this message changed. Check the chat again.", false)?;
        }
    }
    Ok(())
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ChannelSettings {
    id: String,
    revision: String,
    purpose: String,
    folder: String,
    picture: Option<String>,
    quiet: bool,
    #[serde(default)]
    active_limit: Option<u32>,
    #[serde(default)]
    handoff_limit: Option<u32>,
    #[serde(default)]
    automatic_routing: Option<bool>,
}

fn settings(db: &Connection, ws: &str, id: &str) -> Result<ChannelSettings> {
    root(&in_workspace(db, ws, id)?)?;
    Ok(db.query_row(
        "SELECT channel_revision, channel_purpose, channel_folder, channel_picture, channel_quiet,
                channel_active_limit, channel_handoff_limit,
                EXISTS (SELECT 1 FROM channel_automatic_routing r WHERE r.conversation_id=conversations.id)
         FROM conversations WHERE id=?",
        [id],
        |r| {
            Ok(ChannelSettings {
                id: id.into(),
                revision: r.get(0)?,
                purpose: r.get(1)?,
                folder: r.get(2)?,
                picture: r.get(3)?,
                quiet: r.get(4)?,
                active_limit: Some(r.get(5)?),
                handoff_limit: Some(r.get(6)?),
                automatic_routing: Some(r.get(7)?),
            })
        },
    )?)
}

pub(super) fn settings_owner(c: &Ctx) -> Result<()> {
    if c.actor != Actor::Owner || c.approval().is_some() || c.model_request().is_some() {
        return Err(chausar_kernel::people::nothing_here());
    }
    Ok(())
}

fn valid_purpose(purpose: &str) -> bool {
    purpose.chars().count() <= 280 && !purpose.chars().any(char::is_control)
}

pub(super) fn initialize(tx: &Tx, chat: &Conversation, purpose: &str, picture: Option<&str>) -> Result<()> {
    if !is_root(chat) {
        return Err(Error::invalid("Only a main team chat can have a purpose or picture."));
    }
    if !valid_purpose(purpose) {
        return Err(Error::invalid("Use a purpose of up to 280 characters on one line."));
    }
    if let Some(rgba) = picture {
        crate::agent::portrait::validate(rgba)?;
    }
    tx.execute(
        "UPDATE conversations SET channel_purpose=?, channel_picture=? WHERE id=?",
        params![purpose.trim(), picture, chat.id],
    )?;
    Ok(())
}

fn save(c: Ctx, i: ChannelSettings) -> Result<ChannelSettings> {
    let ws = c.workspace()?;
    settings_owner(&c)?;
    if !valid_purpose(&i.purpose)
        || i.folder.len() > 1024
        || i.folder.contains(['\\', ':'])
        || i.folder.chars().any(char::is_control)
        || (!i.folder.is_empty() && i.folder.split('/').any(|s| matches!(s, "" | "." | "..")))
    {
        return Err(Error::invalid("Use a short purpose and a folder in this workspace."));
    }
    if let Some(rgba) = &i.picture {
        crate::agent::portrait::validate(rgba)?;
    }
    if i.active_limit.is_some_and(|n| !(1..=16).contains(&n)) || i.handoff_limit.is_some_and(|n| n > 32) {
        return Err(Error::invalid("Choose 1 to 16 active assignments and 0 to 32 automatic handoffs."));
    }
    c.write(|tx| {
        let previous = settings(tx, ws, &i.id)?;
        let revision = uuid::Uuid::new_v4().simple().to_string();
        let changed = tx.execute(
            "UPDATE conversations SET channel_revision=?, channel_purpose=?, channel_folder=?,
                channel_picture=?, channel_quiet=?, channel_active_limit=coalesce(?,channel_active_limit),
                channel_handoff_limit=coalesce(?,channel_handoff_limit), updated_at=?
             WHERE id=? AND channel_revision=? AND state<>'archived'",
            params![
                revision,
                i.purpose.trim(),
                i.folder,
                i.picture,
                i.quiet,
                i.active_limit,
                i.handoff_limit,
                tx.now,
                i.id,
                i.revision
            ],
        )?;
        if changed == 0 {
            return Err(Error::conflict("The team or chat changed. Review it before posting."));
        }
        if i.automatic_routing != previous.automatic_routing {
            match i.automatic_routing {
                Some(true) => {
                    let chat = in_workspace(tx, ws, &i.id)?;
                    let lead = chat.agent_ids.first().and_then(|id| crate::agent::get(tx, id).ok());
                    if lead.is_none_or(|a| a.hidden || a.state != crate::agent::AgentState::Active) {
                        return Err(Error::invalid("Choose an available lead for this team chat."));
                    }
                    tx.execute("INSERT INTO channel_automatic_routing VALUES(?)", [&i.id])?;
                }
                Some(false) => {
                    tx.execute("DELETE FROM channel_automatic_routing WHERE conversation_id=?", [&i.id])?;
                }
                None => {}
            }
        }
        tx.emit(NewEvent::new(ws, "conversations", "updated", &i.id, json!({})))?;
        if i.active_limit.is_some_and(|n| Some(n) > previous.active_limit) {
            super::limits::schedule(tx, ws, &i.id)?;
        }
        settings(tx, ws, &i.id)
    })
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::write("conversations.discuss", "Start a team discussion").ui_only().for_team(),
        |c: Ctx, i: StartDiscussion| async move { start(c, i) },
    );
    s.ops.add(
        Op::read("conversations.channel", "See team chat settings").ui_only(),
        |c: Ctx, i: ById| async move { c.read(|db| settings(db, c.workspace()?, &i.id)) },
    );
    s.ops.add(
        Op::write("conversations.set_channel", "Change team chat settings").ui_only().owner_only(),
        |c: Ctx, i: ChannelSettings| async move { save(c, i) },
    );
}
