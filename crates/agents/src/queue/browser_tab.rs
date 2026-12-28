//! A message can carry an explicit owner selection. Never parse a grant from its text.
use super::{Conversation, ConversationState, agent, conversation, owner_origin};
use chausar_kernel::kernel::{BrowserChat, ShareBrowserTab};
use chausar_kernel::{Ctx, Error, Result, Tx};
use rusqlite::{Connection, params};

pub(super) fn changed() -> Error {
    Error::conflict("The agent for this message changed. Check the chat again.")
}

// Only the owner's ordinary chats and their side conversations pool tabs. A side
// conversation cannot turn a discussion, inbox thread or private chat into a personal one.
fn chat(db: &Connection, ws: &str, id: &str, agent: &str) -> Result<BrowserChat> {
    let personal = db
        .prepare_cached(
            "WITH RECURSIVE line(id) AS (
           VALUES(?1) UNION SELECT c.parent_id FROM line JOIN conversations c ON c.id=line.id
             WHERE c.workspace_id=?2 AND c.parent_id IS NOT NULL
         )
         SELECT NOT EXISTS(
           SELECT 1 FROM line LEFT JOIN conversations c ON c.id=line.id AND c.workspace_id=?2
           WHERE c.id IS NULL OR c.origin!='owner' OR c.channel_id IS NOT NULL
             OR c.routine_run_id IS NOT NULL OR c.about IS NOT NULL OR c.kind NOT IN ('direct','side')
             OR NOT EXISTS(SELECT 1 FROM conversation_agents WHERE conversation_id=c.id AND agent_id=?3)
             OR EXISTS(SELECT 1 FROM conversation_agents WHERE conversation_id=c.id AND agent_id!=?3)
         )",
        )?
        .query_row(params![id, ws, agent], |r| r.get::<_, bool>(0))?;
    Ok(BrowserChat { id: id.to_owned(), isolated: !personal })
}

pub(crate) fn scope(db: &Connection, ws: &str, run: &str, agent: &str) -> Result<Option<BrowserChat>> {
    let Some(id) = conversation::browser_chat_origin(db, ws, run, agent)? else {
        return Ok(None);
    };
    // Discussions take their roster from the channel. A removed participant or a
    // stopped run cannot fall back to the unbound tabs of the same agent.
    let current = db
        .prepare_cached(
            "SELECT 1 FROM runs r JOIN conversations c ON c.id=r.conversation_id
         JOIN conversation_agents a ON a.conversation_id=coalesce(c.channel_id,c.id)
         WHERE r.id=? AND a.agent_id=? AND r.state IN ('queued','working','checking','waiting','blocked')",
        )?
        .exists(params![run, agent])?;
    if !current || super::openai::private_chat(db, &id)? {
        return Ok(None);
    }
    let mut scope = chat(db, ws, &id, agent)?;
    // A standalone owner question has no messaging audience. Keep it able to
    // inspect a personal tab, unlike work tied to an inbox item or delegated task.
    let (owner, question) = db
        .prepare_cached(
            "SELECT r.people='[]' AND r.parent_run_id IS NULL
            AND CASE WHEN json_valid(r.actor) THEN r.actor->>'$.kind'='owner' ELSE r.actor='owner' END,
            r.kind='ask' AND c.kind='work' AND c.origin='owner' AND c.about IS NULL
            AND c.channel_id IS NULL AND c.parent_id IS NULL AND c.routine_run_id IS NULL
         FROM runs r JOIN conversations c ON c.id=r.conversation_id WHERE r.id=?",
        )?
        .query_row([run], |r| Ok((r.get::<_, bool>(0)?, r.get::<_, bool>(1)?)))?;
    scope.isolated = !owner || (scope.isolated && !question);
    Ok(Some(scope))
}

pub(super) fn share(c: &Ctx, tx: &Tx, conv: &Conversation, to: &[String], tab: &str) -> Result<()> {
    let [id] = to else { return Err(changed()) };
    if owner_origin::authenticated(c).is_none()
        || c.approval().is_some()
        || c.model_request().is_some()
        || conv.state != ConversationState::Open
        || conv.channel_state.is_some_and(|s| s != ConversationState::Open)
        || !conv.agent_ids.contains(id)
    {
        return Err(changed());
    }
    let agent = agent::in_workspace(tx, &conv.workspace_id, id)?;
    if agent.hidden
        || agent.state != agent::AgentState::Active
        || !["browser.read", "browser.snapshot"]
            .iter()
            .any(|op| crate::toolbox::profile_allows(&agent.profile.tools, op))
    {
        return Err(changed());
    }
    let scope = chat(tx, &conv.workspace_id, &conv.id, id)?;
    let grant = c.k.ext::<ShareBrowserTab>().ok_or_else(changed)?;
    (grant.0)(c, tx, &scope, id, tab)
}
