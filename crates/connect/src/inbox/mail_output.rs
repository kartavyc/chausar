//! Bind an email reply to the filed arrival before review and again before delivery.

use super::{Direction, Message, Thread, assist, direct_email, message, routing, send};
use crate::{adapters::email, connection};
use chausar_kernel::rusqlite::{Connection as Db, params};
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
            || !connection::works(&account)
            || account.orphaned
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
        let Some(id) = &input.reply_to_message_id else { return Ok(None) };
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
        let Some(value) = draft.meta.get("mail_reply") else { return Ok(None) };
        let reply: Self = serde_json::from_value(value.clone())?;
        if Self::read(db, thread, &reply.message_id)? != reply {
            return Err(changed());
        }
        Ok(Some(reply))
    }
}
