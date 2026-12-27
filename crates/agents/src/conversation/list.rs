//! Conversation lists and the title search in an agent's history.

use super::{Conversation, FROM, SELECT, load, read_params, reader};
use chausar_kernel::{Actor, Ctx, Ms, Result};
use rusqlite::params;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct ConversationsList {
    /// Only the discussions in this team chat.
    pub channel_id: Option<String>,
    pub agent_id: Option<String>,
    /// Include archived ones.
    pub include_archived: bool,
    /// Include the working threads behind tasks and background questions.
    pub include_work: bool,
    pub limit: Option<u32>,
    /// Search and page through the conversation history.
    pub history: Option<ConversationHistoryQuery>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct ConversationHistoryQuery {
    /// A case-insensitive substring of the conversation title.
    title: Option<String>,
    /// Continue after this row's position in the pinned-first list.
    before: Option<ConversationHistoryCursor>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct ConversationHistoryCursor {
    pinned: bool,
    last_at: Ms,
    id: String,
}

pub(super) fn read(c: &Ctx, input: ConversationsList) -> Result<Vec<Conversation>> {
    let ws = c.workspace()?;
    let history = input.history.as_ref();
    let before = history.and_then(|h| h.before.as_ref());
    let title = history.and_then(|h| h.title.as_deref()).unwrap_or_default().trim().to_lowercase();
    let limit = input.limit.unwrap_or(200).min(1000);
    if limit == 0 {
        return Ok(Vec::new());
    }
    c.read(|db| {
        let mut q = db.prepare_cached(&format!(
            "{SELECT}, CASE WHEN ?8 AND ?6 IS NOT NULL AND EXISTS (
                SELECT 1 FROM messages m WHERE m.conversation_id=c.id AND m.agent_id=?6
                AND m.seq>CASE WHEN ?1 IS NULL THEN c.read_upto ELSE coalesce(person.read_upto,0) END
             ) THEN ?6 END AS unread_from_agent
             {FROM} WHERE c.workspace_id=?3 AND (?4 OR c.state<>'archived') AND (?5 OR c.kind<>'work'
             OR (?8 AND c.routine_run_id IS NOT NULL AND
                 CASE WHEN ?1 IS NULL THEN c.owner_visited_at ELSE person.visited_at END IS NOT NULL))
             AND (?6 IS NULL OR EXISTS(SELECT 1 FROM conversation_agents x WHERE x.conversation_id=coalesce(c.channel_id,c.id) AND x.agent_id=?6))
             AND (?9 IS NULL OR c.channel_id=?9)
             AND (?10 IS NULL OR (c.pinned,c.last_at,c.id)<(?11,?12,?10))
             ORDER BY c.pinned DESC, c.last_at DESC, c.id DESC LIMIT ?7"
        ))?;
        let current = reader(c, db)?;
        let (cursor, devices) = read_params(current.as_ref())?;
        // Only people have their own read position.
        let human = matches!(c.actor, Actor::Owner | Actor::Person { .. });
        // In history the page fills after matching titles and filtering access.
        let sql_limit = if history.is_some() { -1 } else { i64::from(limit) };
        let mut rows = q.query(params![
            cursor, devices, ws, input.include_archived, input.include_work, input.agent_id,
            sql_limit, human, input.channel_id, before.map(|v| &v.id),
            before.map(|v| v.pinned), before.map(|v| v.last_at),
        ])?;
        let mut out = Vec::new();
        while let Some(row) = rows.next()? {
            if !title.is_empty() && !row.get::<_, String>("title")?.to_lowercase().contains(&title) {
                continue;
            }
            let chat = load(db, row)?;
            if history.is_none() || c.list_item_visible(&chat)? {
                out.push(chat);
                if out.len() == limit as usize {
                    break;
                }
            }
        }
        Ok(out)
    })
}
