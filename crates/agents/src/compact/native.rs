//! In-place shortening can continue at the provider after a cancellation,
//! disconnect or engine restart. Retain the deletion record, but take the
//! session out of circulation before dispatch. Only this attempt can rebind it.
use crate::{context, session};
use chausar_kernel::{Error, Result, Tx};
use chausar_providers::Resolved;
use rusqlite::params;

pub(super) struct Claim {
    chat: String,
    agent: String,
    provider: String,
    previous: String,
    owner: String,
    seen: i64,
    connection: Option<String>,
    origin: session::Origin,
}

impl Claim {
    pub(super) fn take(
        tx: &Tx,
        chat: &str,
        agent: &str,
        client: &Resolved,
        previous: &str,
        seen: i64,
        owner: &str,
    ) -> Result<Self> {
        let provider = &client.provider_id;
        let connection = session::destination(tx, provider)?;
        let current = context::session(tx, chat, agent, provider)?;
        if current.id.as_deref() != Some(previous)
            || current.connection.is_some() && current.connection != connection
            || current.reading_route.is_some_and(|route| route != super::reading_route(client))
            || tx.execute(
                "UPDATE agent_sessions SET session=NULL,compact_next=0,
                 usage=json_set(json_remove(usage,'$.context_tokens','$.prepared_replay'),'$.shortening_run',?)
                 WHERE conversation_id=? AND agent_id=? AND provider_id=? AND session=? AND seen_upto=?",
                params![owner, chat, agent, provider, previous, seen],
            )? != 1
        {
            return Err(Error::conflict(super::idle::CHANGED));
        }
        Ok(Self {
            chat: chat.into(),
            agent: agent.into(),
            provider: provider.clone(),
            previous: previous.into(),
            owner: owner.into(),
            seen,
            connection,
            origin: session::Origin::capture(tx, client, Some((chat, agent, previous)))?,
        })
    }

    // None means the adapter declined before dispatch, so the original
    // session is safe to return to. Errors must never call this method.
    pub(super) fn restore(&self, tx: &Tx, ws: &str, current: bool, updated: Option<&str>) -> Result<bool> {
        if current
            && self.connection == session::destination(tx, &self.provider)?
            && tx.execute(
                "UPDATE agent_sessions SET session=?, updated_at=?,
                 usage=json_set(json_remove(usage,'$.shortening_run'),'$.native_shortened',?)
                 WHERE conversation_id=? AND agent_id=? AND provider_id=? AND session IS NULL
                 AND seen_upto=? AND usage->>'$.shortening_run'=?",
                params![
                    updated.unwrap_or(&self.previous),
                    tx.now,
                    updated.is_some(),
                    self.chat,
                    self.agent,
                    self.provider,
                    self.seen,
                    self.owner
                ],
            )? == 1
        {
            return Ok(true);
        }
        if let Some(new) = updated.filter(|new| *new != self.previous) {
            self.origin.leave(tx, ws, new, Some(&self.chat))?;
        }
        Ok(false)
    }
}
