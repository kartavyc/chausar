//! Bind an email reply to the filed arrival before review and again before delivery.

use super::{Direction, Message, OutboxState, Thread, assist, direct_email, message, routing, send};
use crate::{
    adapters::{email, mail::folders},
    connection,
};
use chausar_kernel::rusqlite::{Connection as Db, OptionalExtension, params};
use chausar_kernel::{Error, Result};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(super) struct Reply {
    pub message_id: String,
    pub provider_thread: String,
    pub parent: String,
    pub references: Vec<String>,
    pub subject: String,
}

fn changed() -> Error {
    Error::conflict("The original email, recipient or account is unavailable. Review the conversation again.")
}

/// A References header is a threading hint, not permission to reply to the first
/// person who used that thread. For an ordinary reply, check the last *arrival*,
/// including when the sender backdates it or the draft and arrival share a clock tick.
fn check_latest(db: &Db, t: &Thread, draft: Option<&Message>) -> Result<()> {
    if t.channel != "mail" {
        return Ok(());
    }
    let latest = db
        .query_row(
            "SELECT m.id, m.identity_id IS t.reply_identity AND t.reply_identity IS NOT NULL,
             m.rowid > (SELECT rowid FROM inbox_messages WHERE id=?3)
         FROM inbox_messages m JOIN inbox_threads t ON t.id=m.thread_id
         WHERE m.workspace_id=?1 AND m.thread_id=?2 AND m.direction='in'
         ORDER BY m.received_at DESC, m.rowid DESC LIMIT 1",
            params![t.workspace_id, t.id, draft.map(|m| &m.id)],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, bool>(1)?, r.get::<_, Option<bool>>(2)?)),
        )
        .optional()?;
    let Some((id, same_sender, newer)) = latest else { return Ok(()) };
    if newer == Some(true) {
        return Err(Error::conflict("Another email arrived after this draft was saved.")
            .recovery("Read the latest email and check the recipient before writing a new reply."));
    }
    if !same_sender {
        return Err(changed());
    }
    let incoming = message(db, &t.workspace_id, &id)?;
    if incoming.meta["ambiguous_sender"] == true {
        return Err(changed());
    }
    if incoming.meta["approval_mailbox"].is_string() {
        let row = connection::get(db, &t.workspace_id, t.connection_id.as_deref().ok_or_else(changed)?)?;
        if direct_email::mailbox_hash(&row).as_deref() != incoming.meta["approval_mailbox"].as_str()
            || !folders::current_arrival(db, &row, &incoming)?
        {
            return Err(changed());
        }
    }
    Ok(())
}

impl Reply {
    pub(super) fn read(db: &Db, thread: &Thread, id: &str) -> Result<Self> {
        if thread.group_chat || !send::EMAIL.contains(&thread.channel.as_str()) {
            return Err(changed());
        }
        let incoming = message(db, &thread.workspace_id, id)?;
        let recipient = routing::recipient(db, thread)?;
        let account =
            connection::get(db, &thread.workspace_id, thread.connection_id.as_deref().ok_or_else(changed)?)?;
        let mailbox = direct_email::mailbox_hash(&account).ok_or_else(changed)?;
        email::mailbox(&recipient)?;
        let same_sender: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM inbox_threads WHERE workspace_id=? AND id=? AND reply_identity=?)",
            params![thread.workspace_id, thread.id, incoming.identity_id],
            |row| row.get(0),
        )?;
        if incoming.thread_id != thread.id
            || incoming.direction != Direction::In
            || !same_sender
            || incoming.meta["approval_mailbox"] != mailbox
            || account.connector != thread.channel
            || (thread.channel == "mail" && !folders::current_arrival(db, &account, &incoming)?)
            || !connection::works(&account)
            || account.orphaned
            || incoming.meta["ambiguous_sender"] == true
            || incoming.meta["automatic"] == true
            || assist::automatic(&incoming.meta, &recipient)
        {
            return Err(changed());
        }
        let parent = email::search_id(incoming.meta["message_id"].as_str().ok_or_else(changed)?)?;
        let mut references: Vec<_> = incoming.meta["references"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| email::search_id(v.as_str()?).ok())
            .filter(|id| *id != parent)
            .collect();
        references.push(parent.clone());
        let subject = incoming.subject.filter(|s| !s.trim().is_empty()).map_or_else(String::new, |s| {
            if s.get(..3).is_some_and(|p| p.eq_ignore_ascii_case("re:")) { s } else { format!("Re: {s}") }
        });
        Ok(Self {
            message_id: id.into(),
            provider_thread: thread.external_thread.clone(),
            parent,
            references,
            subject,
        })
    }

    pub(super) fn input(db: &Db, thread: Option<&Thread>, input: &send::SendInput) -> Result<Option<Self>> {
        if let Some(t) = thread.filter(|t| t.channel == "mail")
            && let Some(to) = &input.to
            && !routing::recipient(db, t)?.eq_ignore_ascii_case(to)
        {
            return Err(changed());
        }
        let Some(id) = &input.reply_to_message_id else {
            if let Some(t) = thread {
                check_latest(db, t, None)?;
            }
            return Ok(None);
        };
        let t = thread.filter(|t| input.thread_id.as_ref() == Some(&t.id)).ok_or_else(changed)?;
        let route = input.route.as_deref().ok_or_else(changed)?;
        routing::check(db, t, Some(route))?;
        if input.draft_id.is_some()
            || input.channel.as_ref().is_some_and(|c| c != &t.channel)
            || input.to.as_deref().is_some_and(|to| {
                !routing::recipient(db, t).is_ok_and(|dest| send::same_address(&t.channel, &dest, to))
            })
        {
            return Err(changed());
        }
        Self::read(db, t, id).map(Some)
    }

    pub(super) fn saved(db: &Db, thread: &Thread, draft: &Message) -> Result<Option<Self>> {
        let Some(value) = draft.meta.get("mail_reply") else {
            // Replaying an already settled action still returns its original receipt.
            if matches!(
                draft.delivery,
                Some(OutboxState::Draft | OutboxState::Queued | OutboxState::Failed | OutboxState::Sending)
            ) {
                check_latest(db, thread, Some(draft))?;
            }
            return Ok(None);
        };
        let reply: Self = serde_json::from_value(value.clone())?;
        if Self::read(db, thread, &reply.message_id)? != reply {
            return Err(changed());
        }
        Ok(Some(reply))
    }
}
