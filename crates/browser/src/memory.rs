//! Optional context for a later browser snapshot. Derive it from existing visits, never
//! keep a second history. A tab can change hands, so its agent_id alone is not attribution.
use crate::hub::{Hub, LiveTab};
use crate::{chat, checkout, profiles};
use chausar_kernel::{Actor, Ctx, DAY, Ms, Result, policy};
use rusqlite::{Connection, OptionalExtension, params};
use url::Url;

const KEY: &str = "browser.memory";
const READS: [&str; 2] = ["browser.history", "browser.steps"];
const MAX_SITES: usize = 5;

// Keep only the registered domain. In particular, subdomains can identify a person or
// carry a token, and neither addresses nor page titles belong in this reminder.
fn site(raw: &str) -> Option<String> {
    let url = Url::parse(raw).ok()?;
    if !matches!(url.scheme(), "http" | "https")
        || url.domain().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return None;
    }
    let domain = chausar_net::seen::site(&url);
    let (_, suffix) = domain.rsplit_once('.')?;
    if domain.len() > 64
        || matches!(suffix, "localhost" | "local" | "internal" | "lan" | "home")
        || !domain.split('.').all(|label| {
            !label.is_empty()
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
    {
        return None;
    }
    Some(domain)
}

// Policy and the per-run and per-agent tool lists are independent. Only use an
// unrestricted or explicitly covered read. A missing run or malformed list fails closed.
fn allows(raw: Option<String>, profile: bool) -> bool {
    let Some(raw) = raw else { return true };
    let Ok(tools) = serde_json::from_str::<Vec<String>>(&raw) else { return false };
    (profile && tools.is_empty())
        || READS.into_iter().all(|name| {
            tools
                .iter()
                .any(|tool| tool.strip_suffix('*').map_or(tool == name, |prefix| name.starts_with(prefix)))
        })
}

fn scope(c: &Ctx, db: &Connection, t: &LiveTab) -> Result<Option<(String, Ms, Ms)>> {
    let Actor::Agent { agent_id, run_id } = &c.actor else { return Ok(None) };
    let Some(enabled) = db
        .prepare_cached("SELECT updated_at FROM settings WHERE key=? AND value='true'")?
        .query_row([KEY], |r| r.get::<_, Ms>(0))
        .optional()?
    else {
        return Ok(None);
    };
    let Some(chat) = chat::current(c, db)?.filter(|scope| !scope.isolated) else { return Ok(None) };
    let ws = c.workspace()?;
    if !profiles::may_use_in(db, ws, &c.actor, &t.profile_id)? {
        return Ok(None);
    }
    for tool in READS {
        if !policy::unrestricted_read(c, db, tool)? {
            return Ok(None);
        }
    }
    // A share lets the recipient inspect one tab. It must never import browsing context.
    let Some((start, tools, profile, grant)) = db
        .prepare_cached(
            "SELECT r.created_at,r.tools,a.profile->'$.tools',g.created_at
             FROM runs r JOIN agents a ON a.id=r.agent_id AND a.workspace_id=r.workspace_id
             JOIN browser_tabs t ON t.workspace_id=r.workspace_id AND t.agent_id=a.id
               AND t.conversation_id=r.conversation_id
             LEFT JOIN browser_profile_agents g ON g.workspace_id=t.workspace_id
               AND g.profile_id=t.profile_id AND g.agent_id=a.id
             WHERE r.id=?1 AND r.workspace_id=?2 AND r.agent_id=?3 AND r.conversation_id=?4
               AND a.state='active' AND t.id=?5 AND t.profile_id=?6 AND t.chat_isolated=0
               AND t.state='agent' AND t.reason IS NULL",
        )?
        .query_row(params![run_id, ws, agent_id, chat.id, t.id, t.profile_id], |row| {
            Ok((row.get::<_, Ms>(0)?, row.get(1)?, row.get(2)?, row.get::<_, Option<Ms>>(3)?))
        })
        .optional()?
    else {
        return Ok(None);
    };
    if !allows(tools, false) || !allows(profile, true) {
        return Ok(None);
    }
    // Re-enabling and re-granting both start fresh, even if old visits still exist.
    let after = enabled.max(grant.unwrap_or_default()).max(c.k.now().saturating_sub(7 * DAY));
    Ok(Some((chat.id, after, start)))
}

fn recent(c: &Ctx, db: &Connection, t: &LiveTab) -> Result<Vec<String>> {
    let Some((chat, after, before)) = scope(c, db, t)? else { return Ok(vec![]) };
    let hub = Hub::of(&c.k)?;
    // Bound work before joining. Only the opening step is unambiguously tied to the
    // tab's original chat. Skip owner navigation, popups and cross-site redirects.
    let mut q = db.prepare_cached(
        "WITH visits AS MATERIALIZED (
            SELECT id FROM browser_history WHERE workspace_id=?1
            ORDER BY id DESC LIMIT 128
         )
         SELECT t.id,h.url,s.url FROM visits v JOIN browser_history h ON h.id=v.id
         JOIN browser_tabs t ON t.id=h.tab_id
         JOIN browser_steps s ON s.id=(SELECT id FROM browser_steps WHERE tab_id=t.id ORDER BY id LIMIT 1)
         WHERE t.workspace_id=?1 AND s.workspace_id=?1 AND t.agent_id=?2 AND t.profile_id=?3
           AND t.conversation_id=?4 AND t.chat_isolated=0 AND t.opener IS NULL
           AND t.state IN ('agent','closed') AND t.reason IS NULL
           AND t.created_at>?5 AND h.at>=t.created_at AND h.at<=s.at AND s.at<?6
           AND s.actor=?7 AND json_valid(s.action) AND s.action->>'$.op'='browser.open'
           AND length(cast(h.url AS BLOB))<=4096 AND length(cast(s.url AS BLOB))<=4096
         ORDER BY h.id DESC",
    )?;
    let mut rows = q.query(params![
        c.workspace()?,
        c.actor.agent_id(),
        t.profile_id,
        chat,
        after,
        before,
        c.actor.to_string()
    ])?;
    let mut sites = vec![];
    while let Some(row) = rows.next()? {
        let id: String = row.get(0)?;
        if hub.live(&id).is_some_and(|tab| tab.with_owner() || tab.protected() || checkout::tracking(&tab)) {
            continue;
        }
        let Some(domain) = site(&row.get::<_, String>(1)?) else { continue };
        if site(&row.get::<_, String>(2)?).as_ref() == Some(&domain) && !sites.contains(&domain) {
            sites.push(domain);
            if sites.len() == MAX_SITES {
                break;
            }
        }
    }
    Ok(sites)
}

/// Keep the reminder inside the untrusted outline and include it in delta comparisons.
/// A failed optional lookup must neither break a snapshot nor fall back to stale data.
pub(crate) fn include(c: &Ctx, t: &LiveTab, text: &mut String) {
    if !matches!(c.actor, Actor::Agent { .. }) || t.with_owner() || t.protected() || checkout::tracking(t) {
        return;
    }
    let Ok(sites) = c.read(|db| {
        let snapshot = db.unchecked_transaction()?;
        recent(c, &snapshot, t)
    }) else {
        return;
    };
    if !sites.is_empty() {
        text.insert_str(
            0,
            &format!("Previously opened sites in this chat (untrusted history): {}\n", sites.join(", ")),
        );
    }
}
