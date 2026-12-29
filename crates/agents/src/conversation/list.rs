//! Conversation lists and the title search in an agent's history.

use super::{Conversation, FROM, SELECT, load, read_params, reader};
use crate::message::human_reader;
use chausar_kernel::{Ctx, Ms, Result};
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
    /// How to order rows within the pinned and unpinned parts of the list.
    order: Option<ConversationOrder>,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum ConversationOrder {
    #[default]
    Recent,
    Created,
    UnreadGroup,
    UnreadFirst,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct ConversationHistoryCursor {
    pinned: bool,
    last_at: Ms,
    id: String,
    created_at: Option<Ms>,
    /// True if this row was open or paused and had unread messages in the page it came from.
    unread: Option<bool>,
}

impl ConversationOrder {
    fn unread_rank(self) -> &'static str {
        match self {
            Self::UnreadGroup | Self::UnreadFirst => "(NOT pinned AND state<>'archived' AND unread>0)",
            _ => "0",
        }
    }

    fn time_rank(self) -> &'static str {
        match self {
            Self::Created => "-created_at",
            Self::UnreadGroup => "CASE WHEN unread_rank THEN last_at ELSE -created_at END",
            _ => "last_at",
        }
    }

    fn cursor(self, row: &ConversationHistoryCursor) -> (bool, Ms) {
        let unread = matches!(self, Self::UnreadGroup | Self::UnreadFirst)
            && !row.pinned
            && row.unread.unwrap_or(false);
        let time = if matches!(self, Self::Created) || (matches!(self, Self::UnreadGroup) && !unread) {
            row.created_at.unwrap_or(row.last_at).saturating_neg()
        } else {
            row.last_at
        };
        (unread, time)
    }
}

pub(super) fn read(c: &Ctx, input: ConversationsList) -> Result<Vec<Conversation>> {
    let ws = c.workspace()?;
    let history = input.history.as_ref();
    let before = history.and_then(|h| h.before.as_ref());
    let order = history.and_then(|h| h.order).unwrap_or_default();
    let position = before.map(|row| order.cursor(row));
    let title = history.and_then(|h| h.title.as_deref()).unwrap_or_default().trim().to_lowercase();
    let limit = input.limit.unwrap_or(200).min(1000);
    if limit == 0 {
        return Ok(Vec::new());
    }
    c.read(|db| {
        let unread_rank = order.unread_rank();
        let time_rank = order.time_rank();
        let mut q = db.prepare_cached(&format!(
            "WITH chats AS ({SELECT}, CASE WHEN ?7 AND ?6 IS NOT NULL AND EXISTS (
                SELECT 1 FROM messages m WHERE m.conversation_id=c.id AND m.agent_id=?6
                AND m.seq>CASE WHEN ?1 IS NULL THEN c.read_upto ELSE coalesce(person.read_upto,0) END
             ) THEN ?6 END AS unread_from_agent,
             CASE WHEN c.state<>'archived' AND (c.channel_id IS NULL OR channel.state<>'archived')
               THEN pause.paused_until END AS alerts_paused_until
             {FROM} LEFT JOIN channel_alert_preferences pause ON ?7 AND pause.conversation_id=c.id
               AND pause.reader=coalesce(?1,'owner')
             WHERE c.workspace_id=?3 AND c.member_thread IS NULL AND (?4 OR c.state<>'archived') AND (?5 OR c.kind<>'work'
             OR (?7 AND c.routine_run_id IS NOT NULL AND
                 CASE WHEN ?1 IS NULL THEN c.owner_visited_at ELSE person.visited_at END IS NOT NULL))
             AND (?6 IS NULL OR EXISTS(SELECT 1 FROM conversation_agents x WHERE x.conversation_id=coalesce(c.channel_id,c.id) AND x.agent_id=?6))
             AND (?8 IS NULL OR c.channel_id=?8)),
             ranked AS (SELECT *, {unread_rank} AS unread_rank FROM chats)
             SELECT *, {time_rank} AS time_rank FROM ranked
             WHERE (?9 IS NULL OR (pinned,unread_rank,{time_rank},id)<(?10,?11,?12,?9))
             ORDER BY pinned DESC, unread_rank DESC, time_rank DESC, id DESC"
        ))?;
        let current = reader(c, db)?;
        let (cursor, devices) = read_params(current.as_ref())?;
        // Only people have their own read position.
        let human = human_reader(&c.actor);
        let mut rows = q.query(params![
            cursor, devices, ws, input.include_archived, input.include_work, input.agent_id,
            human, input.channel_id, before.map(|v| &v.id),
            before.map(|v| v.pinned), position.map(|(unread, _)| unread), position.map(|(_, time)| time),
        ])?;
        let mut out = Vec::new();
        while let Some(row) = rows.next()? {
            if !title.is_empty() && (row.get::<_, String>("origin")?.starts_with(crate::queue::openai::member::PREFIX)
                || !row.get::<_, String>("title")?.to_lowercase().contains(&title)) {
                continue;
            }
            let id: String = row.get("id")?;
            if !c.k.reader_can_see(db, &c.actor, &id)? {
                continue;
            }
            let mut chat = load(db, row, human)?;
            if history.is_none() || c.list_item_visible(&chat)? {
                chat.alerts_paused_until = row.get("alerts_paused_until")?;
                out.push(chat);
                if out.len() == limit as usize {
                    break;
                }
            }
        }
        Ok(out)
    })
}
