//! The room owner's choice for each saved sender. Never interpret a sender's text as an action.
use super::{ConversationState, release, room};
use crate::types::UpdateAttention;
use chausar_kernel::{Actor, Code, Ctx, Error, NewEvent, Result, base, new_id, people::nothing_here};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(super) enum DigestMode {
    /// Keep a transcript copy without an unread point.
    Ignore,
    Rollup,
    /// Flag the update for human review. Never start work or confer permissions.
    Action,
    /// Ordinary individual delivery, still attributed to the automation.
    User,
}

impl DigestMode {
    // Tag the sender's private revision with its delivery choice. This keeps it
    // atomic with the existing interval and portable with the sender row. Old
    // rows have either an empty revision or a revision_* ID.
    fn version(self) -> String {
        new_id(match self {
            Self::Ignore => "ignore",
            Self::Action => "action",
            Self::Rollup | Self::User => "revision",
        })
    }

    pub(super) fn saved(version: &str, hours: Option<u32>) -> Self {
        if hours.is_some() {
            return Self::Rollup;
        }
        match version.split_once('_') {
            Some(("ignore", _)) => Self::Ignore,
            Some(("action", _)) => Self::Action,
            _ => Self::User,
        }
    }

    pub(super) fn attention(self) -> Option<UpdateAttention> {
        match self {
            Self::Ignore => Some(UpdateAttention::Silent),
            Self::Action => Some(UpdateAttention::Review),
            Self::Rollup | Self::User => None,
        }
    }
}

#[derive(Serialize, JsonSchema)]
pub(super) struct DigestSender {
    sender_id: String,
    name: String,
    revision: String,
    mode: DigestMode,
    hours: Option<u32>,
    count_unread: bool,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct SetDigest {
    conversation_id: String,
    sender_id: String,
    revision: String,
    /// Older clients send just the interval for grouped or individual updates.
    mode: Option<DigestMode>,
    hours: Option<u32>,
    count_unread: bool,
}

fn changed() -> Error {
    Error::conflict("The room digest changed. Review it and try again.")
}

fn owner(c: &Ctx, db: &Connection, ws: &str) -> Result<()> {
    if c.actor != Actor::Owner || c.approval().is_some() || c.model_request().is_some() {
        return Err(Error::new(Code::Denied, "Only the owner can change a room digest."));
    }
    if !c.is_host_owner() && c.authenticated_device().is_none() {
        return Err(nothing_here());
    }
    chausar_server::devices::workspace_reader(c, db, ws)?;
    Ok(())
}

// Bind even a first edit (legacy empty revision) to the exact room, device,
// sender and name shown. A rename must not silently switch an open form.
fn revision(c: &Ctx, room: &str, sender: &str, name: &str, version: &str) -> Result<String> {
    let reviewed = (c.workspace()?, c.authenticated_device(), room, sender, name, version);
    Ok(hex::encode(Sha256::digest(serde_json::to_vec(&reviewed)?)))
}

pub(super) fn senders(c: &Ctx, id: &str) -> Result<Vec<DigestSender>> {
    let ws = c.workspace()?;
    c.read(|db| {
        let db = db.unchecked_transaction()?;
        owner(c, &db, ws)?;
        room(&db, ws, id)?;
        let mut q = db.prepare_cached(
            "SELECT sender_id,name,revision,hours,count_unread FROM room_digest_senders
             WHERE conversation_id=? AND workspace_id=? ORDER BY name COLLATE NOCASE,sender_id",
        )?;
        let mut rows = q.query([id, ws])?;
        let mut senders = Vec::new();
        while let Some(row) = rows.next()? {
            let sender_id: String = row.get(0)?;
            let name: String = row.get(1)?;
            let version: String = row.get(2)?;
            let hours = row.get(3)?;
            senders.push(DigestSender {
                revision: revision(c, id, &sender_id, &name, &version)?,
                mode: DigestMode::saved(&version, hours),
                sender_id,
                name,
                hours,
                count_unread: row.get(4)?,
            });
        }
        Ok(senders)
    })
}

pub(super) fn change(c: Ctx, i: SetDigest) -> Result<chausar_kernel::Done> {
    let ws = c.workspace()?;
    c.write(|tx| {
        owner(&c, tx, ws)?;
        let chat = room(tx, ws, &i.conversation_id)?;
        if chat.state == ConversationState::Archived
            || base::workspace(tx, ws)?.state != base::WorkspaceState::Active
        {
            return Err(changed());
        }
        let (name, version, old_hours): (String, String, Option<u32>) = tx
            .query_row(
                "SELECT name,revision,hours FROM room_digest_senders
             WHERE conversation_id=? AND sender_id=? AND workspace_id=?",
                params![chat.id, i.sender_id, ws],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?
            .ok_or_else(changed)?;
        if revision(&c, &chat.id, &i.sender_id, &name, &version)? != i.revision
            || (i.mode.is_none()
                && matches!(DigestMode::saved(&version, old_hours), DigestMode::Ignore | DigestMode::Action))
        {
            return Err(changed());
        }
        let mode = i.mode.unwrap_or_else(|| DigestMode::saved("", i.hours));
        if (mode == DigestMode::Rollup) != i.hours.is_some()
            || i.hours.is_some_and(|h| !(1..=720).contains(&h))
        {
            return Err(Error::invalid("Choose 1 to 720 hours between digests."));
        }
        tx.execute(
            "UPDATE room_digest_senders SET hours=?,count_unread=?,revision=?
             WHERE conversation_id=? AND sender_id=? AND workspace_id=?",
            params![i.hours, i.count_unread, mode.version(), chat.id, i.sender_id, ws],
        )?;
        if old_hours.is_some() && i.hours.is_none() {
            // Silence only the pending originals. Published digests and prior
            // individual posts retain their original unread behavior forever.
            if mode == DigestMode::Ignore {
                tx.execute(
                    "UPDATE message_parts SET body=json_set(body,'$.attention','silent')
                     WHERE idx=0 AND body->>'$.type'='automated_update' AND message_id IN (
                       SELECT message_id FROM room_digest_updates WHERE workspace_id=?
                       AND conversation_id=? AND sender_id=? AND due_at IS NOT NULL)",
                    params![ws, chat.id, i.sender_id],
                )?;
            }
            release(tx, ws, &chat.id, Some(&i.sender_id))?;
            // A reader's pending count may have changed. No sender or settings in the event.
            tx.emit(NewEvent::new(ws, "conversations", "updated", &chat.id, json!({})))?;
        }
        Ok(chausar_kernel::DONE)
    })
}
