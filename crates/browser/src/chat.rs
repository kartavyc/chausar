//! Tab ownership is independent of profile permission. Both must hold for
//! every read, including recordings and notes that survive a browser restart.
use crate::{checkout, hub::Hub, profiles, reader::unavailable};
use chausar_kernel::kernel::{BrowserChat, BrowserChatScope};
use chausar_kernel::{Actor, Ctx, Result, Tx};
use rusqlite::{Connection, params};
use std::sync::atomic::Ordering;

pub(crate) fn current(c: &Ctx, db: &Connection) -> Result<Option<BrowserChat>> {
    let Actor::Agent { agent_id, run_id } = &c.actor else { return Ok(None) };
    let Some(scope) = c.k.ext::<BrowserChatScope>() else { return Ok(None) };
    // Owner-initiated playback uses a synthetic agent to preserve profile checks.
    // It has no chat and must never inherit the recorded chat's grants.
    if run_id.starts_with("replay_") {
        return Ok(None);
    }
    (scope.0)(db, c.workspace()?, run_id, agent_id)?.map(Some).ok_or_else(profiles::denied)
}

// A regular personal chat may use unbound tabs and its agent's other personal
// tabs. A discussion or message thread needs the exact chat or a named grant.
// A change of audience (e.g. converting a direct chat into a group) cannot
// carry a personal grant across the boundary.
const VISIBLE: &str = "
    SELECT t.id FROM browser_tabs t WHERE t.workspace_id=?1 AND (
        (t.conversation_id IS NULL AND NOT ?4 AND (t.agent_id IS NULL OR t.agent_id=?2))
        OR (?3 IS NOT NULL AND t.agent_id=?2 AND t.chat_isolated=?4
            AND (NOT ?4 OR t.conversation_id=?3))
        OR EXISTS(SELECT 1 FROM browser_tab_shares s
            WHERE t.state!='closed' AND s.workspace_id=t.workspace_id AND s.tab_id=t.id
              AND s.conversation_id=?3 AND s.agent_id=?2 AND s.chat_isolated=?4)
    )";

pub(crate) fn permits(c: &Ctx, db: &Connection, tab: &str) -> Result<bool> {
    if matches!(c.actor, Actor::Owner | Actor::System { .. }) {
        return Ok(true);
    }
    let scope = current(c, db)?;
    let chat = scope.as_ref().map(|s| s.id.as_str());
    let isolated = scope.as_ref().is_some_and(|s| s.isolated);
    Ok(db.prepare_cached(&format!("{VISIBLE} AND t.id=?5"))?.exists(params![
        c.workspace()?,
        c.actor.agent_id(),
        chat,
        isolated,
        tab
    ])?)
}

// Filter in SQL before applying any list limits, even for closed tabs with saved work.
pub(crate) fn visible_json(c: &Ctx, db: &Connection) -> Result<Option<String>> {
    let Some(profiles) = profiles::visible_json(c, db)? else { return Ok(None) };
    let scope = current(c, db)?;
    let chat = scope.as_ref().map(|s| s.id.as_str());
    let isolated = scope.as_ref().is_some_and(|s| s.isolated);
    let sql = format!(
        "{VISIBLE} AND t.state!='person' AND coalesce(t.reason,'')!=?6
                       AND t.profile_id IN (SELECT value FROM json_each(?5))"
    );
    let mut q = db.prepare_cached(&sql)?;
    let rows = q.query_map(
        params![c.workspace()?, c.actor.agent_id(), chat, isolated, profiles, checkout::REASON],
        |r| r.get::<_, String>(0),
    )?;
    let mut tabs = Vec::new();
    for row in rows {
        let id = row?;
        if crate::ops::visible_now(c, &id) {
            tabs.push(id);
        }
    }
    Ok(Some(serde_json::to_string(&tabs)?))
}

pub(crate) fn share(c: &Ctx, tx: &Tx, chat: &BrowserChat, agent: &str, tab: &str) -> Result<()> {
    let ws = c.workspace()?;
    let hub = Hub::of(&c.k)?;
    let live = hub.live(tab).ok_or_else(unavailable)?;
    // Never wait behind a takeover while holding the message transaction.
    let _control = live.control.try_lock().map_err(|_| unavailable())?;
    let recipient = Actor::Agent { agent_id: agent.into(), run_id: String::new() };
    if c.actor != Actor::Owner
        || live.workspace_id != ws
        || live.with_owner()
        || live.network_failed.load(Ordering::SeqCst)
        || checkout::tracking(&live)
        || live.dialog.lock().unwrap_or_else(|p| p.into_inner()).is_some()
        || !url::Url::parse(&live.address()).is_ok_and(|u| matches!(u.scheme(), "http" | "https"))
        || !profiles::may_use_in(tx, ws, &recipient, &live.profile_id)?
    {
        return Err(unavailable());
    }
    let saved = tx.execute(
        "INSERT INTO browser_tab_shares(workspace_id,tab_id,conversation_id,agent_id,chat_isolated)
         SELECT workspace_id,id,?3,?4,?5 FROM browser_tabs
         WHERE workspace_id=?1 AND id=?2 AND profile_id=?6 AND state='agent'
           AND coalesce(reason,'')!=?7
         ON CONFLICT(workspace_id,tab_id,conversation_id,agent_id)
         DO UPDATE SET chat_isolated=excluded.chat_isolated",
        params![ws, tab, chat.id, agent, chat.isolated, live.profile_id, checkout::REASON],
    )?;
    if saved != 1 || !hub.live(tab).is_some_and(|t| std::sync::Arc::ptr_eq(&live, &t)) {
        return Err(unavailable());
    }
    Ok(())
}
