//! A separate, explicitly requested summary must use the connection the owner saw.
use super::{
    brain, choice_for, current_window, deferred, prepare, reading_route, summary_budget, summary_text,
};
use crate::{
    agent,
    conversation::{self, Conversation},
};
use chausar_kernel::{Ctx, Error, NewEvent, Result, Tx, new_id};
use chausar_providers::{ProviderHub, Resolved};
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};

pub(super) const BUSY: &str = "Wait for replies and queued messages before shortening this chat.";
const CHANGED: &str = "The chat changed while it was being shortened. Try again.";

// Over-budget work can resume with its existing tool results. It is not in
// Conversation.active, but would prevent the summary being saved after billing.
pub(super) fn paused(db: &Connection, id: &str) -> Result<bool> {
    Ok(db
        .prepare_cached("SELECT 1 FROM runs WHERE conversation_id=? AND state='over_budget' AND turn>0")?
        .exists([id])?)
}

// Reconnecting the same program or restoring a workspace grant can leave
// the same client id. A previous review must not survive either change.
pub(super) fn revision(db: &Connection, chat: &Conversation, client: &Resolved) -> Result<String> {
    let changed: Option<i64> = db.query_row(
        "SELECT max(seq) FROM events WHERE topic='providers' AND entity_id=?1
         AND (kind='review_account_changed' OR (kind='access_revoked' AND workspace_id=?2))",
        [&client.provider_id, &chat.workspace_id],
        |row| row.get(0),
    )?;
    let identity = json!([chat.id, chat.agent_ids, reading_route(client), changed]);
    Ok(hex::encode(Sha256::digest(identity.to_string())))
}

pub(super) fn check(expected: Option<&str>, current: &str) -> Result<()> {
    if expected.is_some_and(|seen| seen != current) {
        return Err(Error::conflict(CHANGED));
    }
    Ok(())
}

#[derive(Deserialize, JsonSchema)]
pub(super) struct CompactNow {
    id: String,
    /// Connection shown in the context meter.
    idle_revision: Option<String>,
}

fn idle_direct_chat(c: &Ctx, tx: &Tx, id: &str) -> Result<conversation::Conversation> {
    let ws = c.workspace()?;
    let chat = conversation::in_workspace(tx, ws, id)?;
    crate::access::check_chat(tx, ws, &crate::access::caller(tx), id)?;
    if chat.state != conversation::ConversationState::Open || !conversation::direct_context(tx, &chat)? {
        return Err(Error::invalid("Choose a one-to-one conversation to shorten."));
    }
    if conversation::context_busy(tx, &chat)? || paused(tx, id)? || deferred::pending(tx, id)?.is_some() {
        return Err(Error::conflict(BUSY));
    }
    Ok(chat)
}

pub(super) async fn compact_now(c: &Ctx, input: CompactNow) -> Result<()> {
    let id = input.id.as_str();
    let ws = c.workspace()?;
    let hub =
        c.k.ext::<ProviderHub>().ok_or_else(|| Error::missing("provider", "No AI provider is set up."))?;
    let (a, choice, plan, last, client, reviewed) = c.write(|tx| {
        let chat = idle_direct_chat(c, tx, id)?;
        let [a] = chat.agent_ids.as_slice() else {
            return Err(Error::invalid("Choose a one-to-one conversation to shorten."));
        };
        let a = agent::in_workspace(tx, ws, a)?;
        if a.state != agent::AgentState::Active {
            return Err(Error::conflict(CHANGED));
        }
        let choice = choice_for(tx, &hub, &chat, &a)?;
        let client = hub.resolve_in(tx, ws, &choice)?;
        let reviewed = revision(tx, &chat, &client)?;
        check(input.idle_revision.as_deref(), &reviewed)?;
        let window = current_window(tx, id, &a.id, &client)?;
        let plan = prepare(tx, id, None, 0, summary_budget(window))?
            .ok_or_else(|| Error::conflict("There is no more history to shorten."))?;
        tx.emit(NewEvent::new(ws, "conversations", "context_compaction_requested", id, json!({})))?;
        Ok((a.id, choice, plan, conversation::last_seq(tx, id)?, client, reviewed))
    })?;
    // Use an isolated request. A message arriving meanwhile can keep working with its original session.
    let thought = brain::text_on(c, plan.request(&choice, Some(&a), &new_id("summary")), client).await?;
    let summary = summary_text(&thought.text)?;
    c.write(|tx| {
        let chat = idle_direct_chat(c, tx, id)?;
        let agent = agent::in_workspace(tx, ws, &a)?;
        let current = choice_for(tx, &hub, &chat, &agent)?;
        if c.cancel.is_cancelled() || chat.agent_ids != [a.as_str()]
            || agent.state != agent::AgentState::Active || current != choice
            || !hub.resolve_in(tx, ws, &current).and_then(|r| revision(tx, &chat, &r)).is_ok_and(|v| v == reviewed)
            || conversation::last_seq(tx, id)? != last
            || !plan.save(tx, ws, id, &summary)?
        {
            return Err(Error::conflict(CHANGED));
        }
        // The next turn uses the saved summary. Keep the earlier provider copy eligible for deletion.
        tx.execute(
            "UPDATE agent_sessions SET session=NULL,seen_upto=0,compact_next=0,usage=json_remove(usage,'$.context_tokens') WHERE conversation_id=?",
            [id],
        )?;
        tx.emit(NewEvent::new(ws, "conversations", "context_compacted", id, json!({})))?;
        Ok(())
    })
}
