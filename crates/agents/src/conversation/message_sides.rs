//! A saved private chat attached to one message. The existing branch sequence
//! identifies the message, and the reader binding keeps it off shared surfaces.

use super::{ConversationKind, ConversationState, New, channel, in_workspace, insert, remove};
use crate::{
    access,
    mark::untrusted,
    message,
    types::{Part, brief},
};
use chausar_kernel::{
    Actor, ById, Ctx, Error, Ms, Op, Result, Role, Setup, Tx, forget::Who, people::nothing_here,
};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

// The reader-bound prefix also keeps these chats tool-free and out of workspace transfers.
pub(crate) const PREFIX: &str = "model-client:side:";

pub(crate) fn binding(ws: &str, reader: &str) -> String {
    let key = Sha256::digest(format!("{ws}\0{reader}"));
    format!("{PREFIX}{}", hex::encode(key))
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct OpenMessageSide {
    id: String,
    message_id: String,
    expected_updated_at: Ms,
    agent_id: String,
    title: String,
}

#[derive(Serialize, JsonSchema)]
struct MessageSide {
    id: String,
    message_id: String,
    title: String,
}

fn open(c: &Ctx, i: OpenMessageSide) -> Result<MessageSide> {
    if !matches!(&c.actor, Actor::Owner | Actor::Person { role: Role::Member, .. })
        || c.approval().is_some()
        || c.model_request().is_some()
    {
        return Err(nothing_here());
    }
    let ws = c.workspace()?;
    c.write(|tx| {
        channel::writer(tx, c, ws)?;
        let chat = in_workspace(tx, ws, &i.id)?;
        if chat.kind != ConversationKind::Direct
            || chat.parent_id.is_some()
            || chat.channel_id.is_some()
            || chat.about.is_some()
            || chat.origin == "history_import"
            || crate::queue::openai::private_chat(tx, &chat.id)?
        {
            return Err(nothing_here());
        }
        let source = message::in_workspace(tx, ws, &i.message_id)?;
        if source.conversation_id != chat.id {
            return Err(nothing_here());
        }
        if chat.state != ConversationState::Open
            || chat.agent_ids.as_slice() != std::slice::from_ref(&i.agent_id)
            || !message::shareable(tx, ws, &chat.id, &source.id, i.expected_updated_at)?
        {
            return Err(Error::conflict(
                "The chat or message changed. Review it before opening a side chat.",
            ));
        }
        access::check_caller(tx, ws, &chat.agent_ids)?;
        let reader = super::read_key(c, tx)?.unwrap_or_else(|| "owner".into());
        let title = brief(i.title.trim(), 120);
        if title.is_empty() {
            return Err(Error::invalid("Give the side chat a name."));
        }
        let id = insert(
            tx,
            ws,
            New {
                title: title.clone(),
                kind: ConversationKind::Side,
                agent_ids: &chat.agent_ids,
                about: None,
                parent: Some((chat.id, source.seq)),
                origin: binding(ws, &reader),
            },
        )?;
        Ok(MessageSide { id, message_id: source.id, title })
    })
}

fn list(c: &Ctx, id: &str) -> Result<Vec<MessageSide>> {
    let ws = c.workspace()?;
    c.read(|db| {
        let snapshot = db.unchecked_transaction()?;
        in_workspace(&snapshot, ws, id)?;
        let reader = match &c.actor {
            Actor::Owner => "owner".into(),
            Actor::Person { role: Role::Member, .. } => {
                super::read_key(c, &snapshot)?.ok_or_else(nothing_here)?
            }
            _ => return Ok(vec![]),
        };
        let mut q = snapshot.prepare_cached(
            "SELECT s.id AS side_id,m.id AS message_id,s.title FROM conversations s
                JOIN messages m ON m.workspace_id=s.workspace_id AND m.conversation_id=s.parent_id
                    AND m.seq=s.branched_at
             WHERE s.workspace_id=?1 AND s.parent_id=?2 AND s.kind='side' AND s.origin=?3
             ORDER BY s.created_at,s.id",
        )?;
        let rows = q.query_map(params![ws, id, binding(ws, &reader)], |row| {
            Ok(MessageSide { id: row.get(0)?, message_id: row.get(1)?, title: row.get(2)? })
        })?;
        let mut sides = vec![];
        for side in rows {
            let side = side?;
            if c.list_item_visible(&side)? {
                sides.push(side);
            }
        }
        Ok(sides)
    })
}

pub(crate) fn anchor(db: &Connection, ws: &str, id: &str) -> Result<Option<String>> {
    Ok(db
        .prepare_cached(
            "SELECT m.id FROM conversations s JOIN messages m ON m.workspace_id=s.workspace_id
             AND m.conversation_id=s.parent_id AND m.seq=s.branched_at
         WHERE s.workspace_id=?1 AND s.id=?2 AND s.kind='side' AND s.origin GLOB ?3",
        )?
        .query_row(params![ws, id, format!("{PREFIX}*")], |row| row.get(0))
        .optional()?)
}

pub(crate) fn source_context(db: &Connection, ws: &str, id: &str) -> Result<Option<String>> {
    let Some(anchor) = anchor(db, ws, id)? else { return Ok(None) };
    let source = message::get(db, &anchor)?;
    let text = source
        .parts
        .iter()
        .filter_map(|part| match part {
            Part::Text { text } => Some(text.as_str()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n\n");
    Ok((!text.trim().is_empty()).then(|| {
        let excerpt = text.chars().take(6000).collect::<String>();
        untrusted("the message this side chat started from", &excerpt)
    }))
}

pub(crate) fn source_edited_since(db: &Connection, id: &str, mark: i64) -> Result<bool> {
    Ok(db
        .prepare_cached(
            "SELECT 1 FROM conversations s
             JOIN messages m ON m.workspace_id=s.workspace_id AND m.conversation_id=s.parent_id
                 AND m.seq=s.branched_at
             JOIN events e ON e.entity_id=m.id AND e.workspace_id=s.workspace_id
             WHERE s.id=?1 AND s.kind='side' AND s.origin GLOB ?2 AND e.seq>?3
             AND e.topic='messages' AND e.kind='updated' AND e.data->>'$.text_edited'=1",
        )?
        .exists(params![id, format!("{PREFIX}*"), mark])?)
}

/// Bind removals to the private chats present during review without showing
/// their names or any other information about their readers or contents.
pub(crate) fn removal_revision(db: &Connection, parent: &str) -> Result<Option<String>> {
    let mut q = db.prepare_cached(
        "SELECT s.id,s.updated_at,s.state,s.title,json_group_array(json_array(m.id,m.updated_at) ORDER BY m.seq)
         FROM conversations s LEFT JOIN messages m ON m.conversation_id=s.id
         WHERE s.parent_id=?1 AND s.kind='side' AND s.origin GLOB ?2
         GROUP BY s.id ORDER BY s.id",
    )?;
    let revisions = q
        .query_map(params![parent, format!("{PREFIX}*")], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, Ms>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    if revisions.is_empty() {
        return Ok(None);
    }
    Ok(Some(hex::encode(Sha256::digest(serde_json::to_vec(&revisions)?))))
}

fn linked_sides(tx: &Tx, ws: &str, parent: &str, seq: Option<i64>) -> Result<Vec<String>> {
    Ok(tx
        .prepare_cached(
            "SELECT id FROM conversations WHERE workspace_id=?1 AND parent_id=?2 AND kind='side'
           AND origin GLOB ?3 AND (?4 IS NULL OR branched_at=?4) ORDER BY id",
        )?
        .query_map(params![ws, parent, format!("{PREFIX}*"), seq], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?)
}

pub(crate) fn invalidate_source(tx: &Tx, ws: &str, parent: &str, seq: i64) -> Result<()> {
    for id in linked_sides(tx, ws, parent, Some(seq))? {
        // Release the old history while the provider turns that used it are still recorded as open.
        message::forget_sessions(tx, &id, 0)?;
        crate::run::flow::stop_for_side_source_edit(tx, &id)?;
    }
    Ok(())
}

pub(crate) fn remove_for(tx: &Tx, ws: &str, parent: &str, seq: Option<i64>) -> Result<()> {
    for id in linked_sides(tx, ws, parent, seq)? {
        remove(tx, &id)?;
    }
    Ok(())
}

pub(crate) fn forget_edited_sources(tx: &Tx, ws: &str, who: &Who) -> Result<()> {
    // A previous version could have been sent to the side chat's provider.
    let mut q = tx.prepare_cached(
        "SELECT m.conversation_id,m.seq,e.text FROM conversations s
         JOIN messages m ON m.workspace_id=s.workspace_id AND m.conversation_id=s.parent_id
             AND m.seq=s.branched_at
         JOIN message_edits e ON e.message_id=m.id
         WHERE s.workspace_id=?1 AND s.kind='side' AND s.origin GLOB ?2",
    )?;
    let mut rows = q.query(params![ws, format!("{PREFIX}*")])?;
    let mut sources = std::collections::BTreeSet::new();
    while let Some(row) = rows.next()? {
        if who.is_in(&row.get::<_, String>(2)?) {
            sources.insert((row.get::<_, String>(0)?, row.get::<_, i64>(1)?));
        }
    }
    for (parent, seq) in sources {
        remove_for(tx, ws, &parent, Some(seq))?;
    }
    Ok(())
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::write("conversations.open_message_side", "Start a private side chat from a message")
            .ui_only()
            .for_team(),
        |c: Ctx, i: OpenMessageSide| async move { open(&c, i) },
    );
    s.ops.add(
        Op::read("conversations.message_sides", "Find private side chats for a conversation").ui_only(),
        |c: Ctx, i: ById| async move { list(&c, &i.id) },
    );
}
