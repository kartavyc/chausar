//! What deleting an agent or a conversation takes away, as the owner reads it before saying yes
//! (docs/design/what-a-yes-covers.md, safety finding 56): its name, when it was last used, what
//! stops with it, what is gone for good and what stays. The delete transaction rechecks the review.

use crate::{agent::Agent, memory::service::cleanup_targets};
use chausar_kernel::rusqlite::{Connection, OptionalExtension};
use chausar_kernel::shown::{self, Item, Shown};
use chausar_kernel::{Ctx, Error, Ms, Result, rusqlite::params};
use sha2::{Digest, Sha256};

mod bindings;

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
    let mut destinations = std::collections::BTreeMap::new();
    for (provider, _, _) in &sessions {
        if !destinations.contains_key(provider) {
            destinations.insert(provider.clone(), crate::session::destination(c, provider)?);
        }
    }
    let copies = cleanup_targets(c, id, false)?;
    let keys = if copies.is_empty() {
        serde_json::to_vec(&sessions)?
    } else {
        serde_json::to_vec(&(sessions, copies))?
    };
    let history = hex::encode(
        Sha256::new().chain_update(keys).chain_update(serde_json::to_vec(&destinations)?).finalize(),
    );
    let mut version = format!("{n}:{}:{}:{settings}:{history}", last.unwrap_or(0), upd.unwrap_or(0));
    version.push(':');
    version.push_str(&bindings::transcript(c, id)?);
    let mut detail = format!("{n} messages, everything said in it");
    let mut q =
        c.prepare_cached("SELECT revision FROM channel_memories WHERE conversation_id=? ORDER BY id")?;
    let memories = q.query_map([id], |r| r.get::<_, String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
    if !memories.is_empty() {
        version.push(':');
        version.push_str(&hex::encode(Sha256::digest(serde_json::to_vec(&memories)?)));
        detail.push_str(&format!(", {} memories", memories.len()));
    }
    if let Some(sides) = crate::conversation::message_sides::removal_revision(c, id)? {
        version.push(':');
        version.push_str(&sides);
    }
    Ok(Item {
        id: id.into(),
        version,
        name: if title.trim().is_empty() { "A conversation without a title".into() } else { title },
        detail,
        ..Default::default()
    })
}

struct AgentChat {
    id: String,
    title: String,
    delete: bool,
}

fn agent_chats(c: &Connection, a: &Agent) -> Result<Vec<AgentChat>> {
    let mut q = c.prepare_cached(
        "SELECT c.id,c.title,
            c.kind='direct' AND c.channel_id IS NULL AND c.parent_id IS NULL AND c.about IS NULL
            AND c.origin NOT GLOB 'person:*' AND c.origin NOT GLOB 'model-client:*'
            AND NOT EXISTS(SELECT 1 FROM conversations child
                           WHERE child.parent_id=c.id OR child.channel_id=c.id)
            AND NOT EXISTS(SELECT 1 FROM conversation_agents a WHERE a.conversation_id=c.id AND a.agent_id<>?1)
            AND NOT EXISTS(SELECT 1 FROM json_each(c.agent_access_history) a WHERE a.value<>?1)
            AND NOT EXISTS(SELECT 1 FROM messages m WHERE m.conversation_id=c.id
                           AND (m.agent_id<>?1 OR m.device_id IS NOT NULL))
            AND NOT EXISTS(SELECT 1 FROM agent_session_history s WHERE s.conversation_id=c.id AND s.agent_id<>?1)
            AND NOT EXISTS(SELECT 1 FROM tasks t WHERE t.conversation_id=c.id)
            AND NOT EXISTS(
               SELECT 1 FROM tasks t, json_each(t.evidence) e WHERE t.workspace_id=c.workspace_id
                 AND (e.value->>'$.ref'=c.id
                      OR e.value->>'$.ref' IN (SELECT id FROM messages WHERE conversation_id=c.id)
                      OR e.value->>'$.ref' IN (SELECT id FROM runs WHERE conversation_id=c.id)))
            AND NOT EXISTS(
               SELECT 1 FROM runs r WHERE r.conversation_id=c.id
                 AND (r.agent_id<>?1 OR r.task_id IS NOT NULL OR r.parent_run_id IS NOT NULL OR r.turn_open=1
                      OR EXISTS(SELECT 1 FROM runs child WHERE child.parent_run_id=r.id)
                      OR EXISTS(SELECT 1 FROM tasks t WHERE t.run_id=r.id OR t.parent_run_id=r.id)
                      OR EXISTS(SELECT 1 FROM agent_calls a WHERE a.run_id=r.id)
                      OR EXISTS(SELECT 1 FROM run_calls l WHERE l.run_id=r.id)
                      OR EXISTS(SELECT 1 FROM receipts e WHERE e.run_id=r.id)
                      OR r.id IN (SELECT e.run_id FROM receipt_calls e WHERE e.workspace_id=?2)))
         FROM conversations c
         WHERE c.workspace_id=?2 AND (
             EXISTS(SELECT 1 FROM conversation_agents x WHERE x.conversation_id=c.id AND x.agent_id=?1)
             OR EXISTS(SELECT 1 FROM json_each(c.agent_access_history) a WHERE a.value=?1)
             OR EXISTS(SELECT 1 FROM runs r WHERE r.conversation_id=c.id AND r.agent_id=?1))
         ORDER BY c.created_at,c.id",
    )?;
    let rows = q.query_map(params![a.id, a.workspace_id], |r| {
        Ok(AgentChat { id: r.get(0)?, title: r.get(1)?, delete: r.get(2)? })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// What deleting a conversation takes away.
pub fn conversation_gone(c: &Connection, id: &str) -> Result<Vec<Item>> {
    Ok(vec![conversation(c, id)?])
}

/// What deleting an agent takes away: its own conversations, and what only it remembered.
fn agent_gone(c: &Connection, id: &str, chats: &[String]) -> Result<Vec<Item>> {
    let mut out = chats.iter().map(|id| conversation(c, id)).collect::<Result<Vec<_>>>()?;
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
    let (n, ver) = bindings::memories(c, id)?;
    if n > 0 {
        out.push(Item {
            id: format!("memories:{id}"),
            version: ver,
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
        "SELECT title FROM routines WHERE workspace_id=? AND state NOT IN ('removed','finished')
         AND instr(body, ?) > 0 ORDER BY title,id",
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
        out.push(Shown::new("Private side chats", "Deleting this conversation also deletes private side chats started from its messages."));
        let copies = cleanup_targets(db, id, false)?;
        if !copies.is_empty() {
            out.push(Shown::new("Memory service copies", copy_destinations(copies)));
        }
        out.push(Shown::new("Provider history", PROVIDER_HISTORY));
        Ok(out)
    })
}

pub(crate) struct AgentRemoval {
    #[cfg(unix)]
    pub scratch: crate::brain::Rechecks,
    pub previous: Option<i64>,
    pub has_dependents: bool,
    pub kept_chats: usize,
    pub chats: Vec<String>,
    pub runs: Vec<String>,
    pub shown: Vec<Shown>,
    pub revision: String,
}

fn affected(db: &Connection, sql: &str, a: &Agent) -> Result<Vec<(String, String)>> {
    let mut q = db.prepare_cached(sql)?;
    let rows = q.query_map(params![a.id, a.workspace_id], |r| Ok((r.get(0)?, r.get(1)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub(crate) fn agent_removal(db: &Connection, a: &Agent) -> Result<AgentRemoval> {
    let id = &a.id;
    let chats = agent_chats(db, a)?;
    let (gone, kept): (Vec<_>, Vec<_>) = chats.into_iter().partition(|chat| chat.delete);
    let chats: Vec<_> = gone.into_iter().map(|chat| chat.id).collect();
    let items = agent_gone(db, id, &chats)?;
    let last: Option<i64> =
        db.query_row("SELECT MAX(created_at) FROM runs WHERE agent_id=?", [id], |r| r.get(0))?;
    let mut out = vec![
        Shown::new("Agent", &a.name),
        Shown::new("Last worked", last.map_or_else(|| "Never".to_string(), day)),
        Shown::new("Removed", "The agent’s profile and settings, including its instructions."),
    ];
    let versions: Option<String> = db.query_row(
        "SELECT group_concat(id, ',') FROM
         (SELECT id FROM agent_instruction_versions WHERE agent_id=? ORDER BY seq)",
        [id],
        |r| r.get(0),
    )?;
    let prior_instructions = versions.is_some();
    if let Some(ids) = versions {
        let mut history = Shown::new("Removed", "Earlier agent instructions");
        history.digest = Some(hex::encode(Sha256::digest(ids)));
        out.push(history);
    }
    let runs = crate::access::contributor_work(db, &a.workspace_id, id, None)?;
    // An owner can stop a contributor without being a reader of the conversation.
    // Keep binding the review to the run IDs, but never show a private prompt as a title.
    let mut private_runs = 0;
    let mut run_chat = db.prepare_cached("SELECT conversation_id FROM runs WHERE id=?")?;
    for (run, title) in &runs {
        let chat: String = run_chat.query_row([run], |row| row.get(0))?;
        if crate::queue::openai::private_chat(db, &chat)? {
            private_runs += 1;
        } else {
            out.push(Shown::new("Work stopped", title));
        }
    }
    // The command line itself. Its title is whatever the agent called it.
    let commands = chausar_files::terminals::removal::running(db, &a.workspace_id, id)?;
    for (_, command) in &commands {
        out.push(Shown::new("Work stopped", command));
    }
    if private_runs > 0 {
        out.push(Shown::new("Private replies stopped", private_runs.to_string()));
    }
    let routines = routines(db, &a.workspace_id, id);
    for r in &routines {
        out.push(Shown::new(
            "Stops with it",
            format!("The routine \"{r}\" asks it to work and will fail from now on"),
        ));
    }
    let tasks =
        affected(db, "SELECT id,title FROM tasks WHERE agent_id=? AND workspace_id=? ORDER BY id", a)?;
    for (_, title) in &tasks {
        out.push(Shown::new("Task left unassigned", title));
    }
    out.extend(shown::all_of(GONE, &items, None)?);
    out.push(Shown::new(
        "Provider history",
        "Chausar may ask providers to delete copies of removed chats and sessions it stops. Shared copies stay. Some providers archive or keep copies.",
    ));
    out.push(Shown::new(
        "Stays",
        "Its folder of files, linked folders, shared memories, tasks, receipts and activity records.",
    ));
    let has_sessions = bindings::history(db, a, &mut out)?;
    if !a.profile.dir.is_empty() {
        out.push(Shown::new("Folder kept", &a.profile.dir));
    }
    if !a.profile.extra_dirs.is_empty() {
        out.push(Shown::new("Linked folders kept", a.profile.extra_dirs.len().to_string()));
    }
    // Bind the identities as well as the reviewed titles, which can be identical.
    let kept_ids: Vec<_> = kept.iter().map(|chat| &chat.id).collect();
    let mut private_chats = 0;
    for chat in &kept {
        if crate::queue::openai::private_chat(db, &chat.id)? {
            private_chats += 1;
            continue;
        }
        let title = if chat.title.trim().is_empty() { "A conversation without a title" } else { &chat.title };
        out.push(Shown::new("Chat kept", title));
    }
    if private_chats > 0 {
        out.push(Shown::new("Private chats kept", private_chats.to_string()));
    }
    #[cfg(unix)]
    out.push(Shown::new(
        "Temporary folders",
        "Only verified empty command folders can be removed. Files, links and saved output stay. Detached programs may keep running.",
    ));
    #[cfg(unix)]
    let scratch = crate::brain::Rechecks::review(db, &a.workspace_id, id)?;
    #[cfg(unix)]
    scratch.show(&mut out)?;
    let mut seal = Shown::new("Review", "Chausar checks this list again before deleting the agent.");
    let previous: Option<i64> = db.query_row(
        "SELECT max(seq) FROM events WHERE topic='agents' AND kind='deleted' AND workspace_id=? AND entity_id=?",
        params![a.workspace_id,id],|r| r.get(0))?;
    let revision = hex::encode(Sha256::digest(serde_json::to_vec(&(
        a, previous, kept_ids, &runs, &commands, &tasks, &out,
    ))?));
    seal.digest = Some(revision.clone());
    out.push(seal);
    Ok(AgentRemoval {
        #[cfg(unix)]
        scratch,
        previous,
        has_dependents: prior_instructions
            || !items.is_empty()
            || !kept.is_empty()
            || !runs.is_empty()
            || !commands.is_empty()
            || !tasks.is_empty()
            || !routines.is_empty()
            || has_sessions,
        kept_chats: kept.len(),
        chats,
        runs: runs.into_iter().map(|(id, _)| id).collect(),
        shown: out,
        revision,
    })
}
