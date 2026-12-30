//! A receipt is an owner-only review. A chat gets just the labels of its own writers.
use super::latest;
use crate::transfer::{bytes, instance};
use chausar_kernel::people::agents::AgentLevel;
use chausar_kernel::rusqlite::Connection;
use chausar_kernel::{Actor, Ctx, Result, base};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct HistoricalAuthor {
    pub name: String,
    /// Order of first appearance among transferred writers in this chat only.
    pub number: usize,
}

/// Called only for shared transcripts. Never resolve the key against a device,
/// an assignment decision, another receipt or a name on the receiving host.
pub fn chat_authors(c: &Ctx, db: &Connection, chat: &str) -> Result<BTreeMap<String, HistoricalAuthor>> {
    let mut labels = BTreeMap::new();
    let ws = c.workspace()?;
    if !matches!(c.actor, Actor::Owner | Actor::Person { .. })
        || c.is_local_script()
        || c.model_request().is_some()
        || base::workspace(db, ws)?.kind != base::WorkspaceKind::Business
        || !c.k.reader_can_see(db, &c.actor, chat)?
    {
        return Ok(labels);
    }
    if let Actor::Person { device_id, .. } = &c.actor
        && !crate::teammates::theirs(db, device_id)?.is_some_and(|scope| scope.contains(ws))
    {
        return Ok(labels);
    }
    c.k.check_agent_access(db, &c.actor, ws, chat, AgentLevel::View)?;
    let Some(bridge) = c.k.ext::<instance::InstanceAgents>() else { return Ok(labels) };
    let Some((_, counts)) = latest(db, ws)? else { return Ok(labels) };
    let Some(authors) = counts["_team"]["authors"].as_array() else { return Ok(labels) };

    // Number by the whole chat, not the current page or the workspace roster.
    // This distinguishes namesakes without exposing even a device suffix.
    let mut q = db.prepare_cached(
        "SELECT m.device_id FROM messages m JOIN conversations c ON c.id=m.conversation_id
         WHERE m.workspace_id=?1 AND c.workspace_id=?1 AND c.id=?2
         AND c.kind IN ('direct','group') AND c.origin<>'history_import'
         AND m.sender='person' AND m.device_id GLOB 'author_*'
         GROUP BY m.device_id ORDER BY min(m.seq)",
    )?;
    let mut numbers = BTreeMap::new();
    for (i, key) in q.query_map([ws, chat], |r| r.get::<_, String>(0))?.enumerate() {
        numbers.insert(key?, i + 1);
    }
    let mut seen = BTreeSet::new();
    for author in authors {
        let Some(key) = author["key"].as_str() else { continue };
        let Some(&number) = numbers.get(key) else { continue };
        if !seen.insert(key) {
            labels.remove(key);
            continue;
        }
        if let Some(name) = author["name"].as_str()
            && bytes::is_id(key)
            && instance::archive::valid_business(name, &bridge)
            && chausar_kernel::people::ids_in(name).is_empty()
            && !name.split(|ch: char| !ch.is_ascii_alphanumeric() && ch != '_').any(|word| {
                ["dev_", "user_", "usr_", "author_"].into_iter().any(|prefix| word.starts_with(prefix))
            })
        {
            labels.insert(key.to_owned(), HistoricalAuthor { name: name.to_owned(), number });
        }
    }
    Ok(labels)
}
