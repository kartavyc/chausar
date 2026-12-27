//! What deleting an agent or a conversation takes away, as the owner reads it before saying yes
//! (docs/design/what-a-yes-covers.md, safety finding 56): its name, when it was last used, what
//! stops with it, what is gone for good and what stays. The delete is held to exactly what was
//! named, in the transaction that deletes (`shown::hold_to_all`).

use crate::memory::service::cleanup_targets;
use chausar_kernel::rusqlite::{Connection, OptionalExtension};
use chausar_kernel::shown::{self, Item, Shown};
use chausar_kernel::{Ctx, Error, Ms, Result};
use sha2::{Digest, Sha256};

/// The label the question and the hold share.
pub const GONE: &str = "Gone for good";
const PROVIDER_HISTORY: &str =
    "Chausar asks the provider to delete its copy. Some providers archive it or keep a copy.";

/// A moment in words, in UTC.
fn day(ms: Ms) -> String {
    chrono::DateTime::from_timestamp_millis(ms)
        .map(|d| d.format("%-d %B %Y, %H:%M UTC").to_string())
        .unwrap_or_default()
}

fn all(c: &Connection, sql: &str, id: &str) -> Result<Vec<String>> {
    let mut q = c.prepare(sql)?;
    Ok(q.query_map([id], |r| r.get(0))?.collect::<chausar_kernel::rusqlite::Result<_>>()?)
}

/// One conversation and everything said in it, as one item: a message more, less or changed is a
/// different item.
fn conversation(c: &Connection, id: &str) -> Result<Item> {
    let (title, n, last, upd, settings): (String, i64, Option<i64>, Option<i64>, String) = c.query_row(
        "SELECT c.title, COUNT(m.seq), MAX(m.seq), MAX(m.updated_at), c.channel_revision FROM conversations c
         LEFT JOIN messages m ON m.conversation_id=c.id WHERE c.id=? GROUP BY c.id",
        [id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
    )?;
    let mut q = c.prepare_cached(
        "SELECT h.provider_id,h.session_key,EXISTS(
             SELECT 1 FROM agent_session_history other WHERE other.provider_id=h.provider_id
             AND other.session_key=h.session_key AND other.conversation_id<>h.conversation_id
         ) FROM agent_session_history h WHERE h.conversation_id=? ORDER BY h.provider_id,h.session_key",
    )?;
    let sessions = q
        .query_map([id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, bool>(2)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let copies = cleanup_targets(c, id, false)?;
    let keys = if copies.is_empty() {
        serde_json::to_vec(&sessions)?
    } else {
        serde_json::to_vec(&(sessions, copies))?
    };
    let history = hex::encode(Sha256::digest(keys));
    Ok(Item {
        id: id.into(),
        version: format!("{n}:{}:{}:{settings}:{history}", last.unwrap_or(0), upd.unwrap_or(0)),
        name: if title.trim().is_empty() { "A conversation without a title".into() } else { title },
        detail: format!("{n} messages, everything said in it"),
        ..Default::default()
    })
}

pub(super) fn agent_chats(c: &Connection, id: &str) -> Result<Vec<String>> {
    all(
        c,
        "SELECT c.id FROM conversations c JOIN conversation_agents x ON x.conversation_id=c.id
         WHERE x.agent_id=?1 AND c.kind IN ('direct','side','work') AND c.channel_id IS NULL
         AND NOT EXISTS(SELECT 1 FROM conversation_agents a WHERE a.conversation_id=c.id AND a.agent_id<>?1)
         AND NOT EXISTS(SELECT 1 FROM json_each(c.agent_access_history) a WHERE a.value<>?1)
         AND NOT EXISTS(SELECT 1 FROM messages m WHERE m.conversation_id=c.id AND m.agent_id<>?1)
         AND NOT EXISTS(SELECT 1 FROM runs r WHERE r.conversation_id=c.id AND r.agent_id<>?1)
         AND NOT EXISTS(SELECT 1 FROM agent_session_history s WHERE s.conversation_id=c.id AND s.agent_id<>?1)
         ORDER BY c.created_at, c.id",
        id,
    )
}

/// What deleting a conversation takes away.
pub fn conversation_gone(c: &Connection, id: &str) -> Result<Vec<Item>> {
    Ok(vec![conversation(c, id)?])
}

/// What deleting an agent takes away: its own conversations, and what only it remembered.
pub fn agent_gone(c: &Connection, id: &str) -> Result<Vec<Item>> {
    let mut out = vec![];
    for cid in agent_chats(c, id)? {
        out.push(conversation(c, &cid)?);
    }
    let copies = cleanup_targets(c, id, true)?;
    if !copies.is_empty() {
        out.push(Item {
            id: format!("memory-service:{id}"),
            version: hex::encode(Sha256::digest(serde_json::to_vec(&copies)?)),
            name: "Memory service copies".into(),
            detail: copy_destinations(copies),
            ..Default::default()
        });
    }
    if let Some(version) =
        c.query_row("SELECT revision FROM agent_portraits WHERE agent_id=?", [id], |r| r.get(0)).optional()?
    {
        out.push(Item {
            id: format!("portrait:{id}"),
            version,
            name: "Agent picture".into(),
            ..Default::default()
        });
    }
    let (n, ver): (i64, Option<String>) = c.query_row(
        "SELECT COUNT(*), group_concat(id || ':' || updated_at, ',') FROM (SELECT id, updated_at FROM memories WHERE agent_id=? ORDER BY id)",
        [id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    if n > 0 {
        out.push(Item {
            id: format!("memories:{id}"),
            version: ver.unwrap_or_default(),
            name: "What only it remembered".into(),
            detail: format!("{n} memories"),
            ..Default::default()
        });
    }
    Ok(out)
}

fn copy_destinations(copies: Vec<(String, String)>) -> String {
    copies
        .into_iter()
        .map(|(_, destination)| destination)
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect::<Vec<_>>()
        .join("\n")
}

/// Work going on now that stops.
fn working(c: &Connection, sql: &str, id: &str) -> Result<i64> {
    Ok(c.query_row(sql, [id], |r| r.get(0))?)
}

/// Routines that run it and fail once it is gone. The routines may be another module's: when it is
/// not there, there are none.
fn routines(c: &Connection, ws: &str, id: &str) -> Vec<String> {
    let Ok(mut q) = c.prepare(
        "SELECT title FROM routines WHERE workspace_id=? AND state NOT IN ('removed','finished') AND instr(body, ?) > 0",
    ) else {
        return vec![];
    };
    q.query_map([ws, id], |r| r.get(0))
        .map(|r| r.filter_map(std::result::Result::ok).collect())
        .unwrap_or_default()
}

/// `conversations.remove`.
pub fn conversation_shown(c: &Ctx, id: &str) -> Result<Vec<Shown>> {
    let ws = c.workspace()?.to_string();
    c.read(|db| {
        let found: Option<(String, Option<i64>)> = db
            .query_row(
                "SELECT title, last_at FROM conversations WHERE id=? AND workspace_id=?",
                [id, &ws],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let Some((title, last)) = found else { return Err(Error::not_found("conversation", id)) };
        let mut out = vec![
            Shown::new("Conversation", title),
            Shown::new("Last used", last.map_or_else(|| "Never".to_string(), day)),
        ];
        let runs = working(
            db,
            "SELECT COUNT(*) FROM runs WHERE conversation_id=? AND state IN ('queued','working','waiting','checking')",
            id,
        )?;
        if runs > 0 {
            out.push(Shown::new("Stops with it", format!("{runs} pieces of work going on in it")));
        }
        out.extend(shown::all_of(GONE, &conversation_gone(db, id)?, None)?);
        let copies = cleanup_targets(db, id, false)?;
        if !copies.is_empty() {
            out.push(Shown::new("Memory service copies", copy_destinations(copies)));
        }
        out.push(Shown::new("Provider history", PROVIDER_HISTORY));
        Ok(out)
    })
}

/// `agents.remove`.
pub fn agent_shown(c: &Ctx, id: &str) -> Result<Vec<Shown>> {
    let ws = c.workspace()?.to_string();
    c.read(|db| {
        let found: Option<String> = db
            .query_row("SELECT name FROM agents WHERE id=? AND workspace_id=?", [id, &ws], |r| r.get(0))
            .optional()?;
        let Some(name) = found else { return Err(Error::not_found("agent", id)) };
        let last: Option<i64> =
            db.query_row("SELECT MAX(created_at) FROM runs WHERE agent_id=?", [id], |r| r.get(0))?;
        let mut out =
            vec![Shown::new("Agent", name), Shown::new("Last worked", last.map_or_else(|| "Never".to_string(), day))];
        let runs = working(
            db,
            "SELECT COUNT(*) FROM runs WHERE agent_id=? AND state IN ('queued','working','waiting','checking')",
            id,
        )?;
        if runs > 0 {
            out.push(Shown::new("Stops with it", format!("{runs} pieces of work it is doing now")));
        }
        for r in routines(db, &ws, id) {
            out.push(Shown::new("Stops with it", format!("The routine \"{r}\" asks it to work and will fail from now on")));
        }
        let tasks = working(db, "SELECT COUNT(*) FROM tasks WHERE agent_id=?", id).unwrap_or(0);
        if tasks > 0 {
            out.push(Shown::new("Stops with it", format!("{tasks} tasks given to it are left without anyone")));
        }
        out.extend(shown::all_of(GONE, &agent_gone(db, id)?, None)?);
        out.push(Shown::new("Provider history", PROVIDER_HISTORY));
        out.push(Shown::new("Stays", "Its folder of files, and conversations it shares with people or other agents."));
        Ok(out)
    })
}
