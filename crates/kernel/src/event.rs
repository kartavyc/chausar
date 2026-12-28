//! Two kinds of news: durable events (the log, replayable by sequence) and live signals (token
//! streams, progress) that are worthless a second later and never stored.

pub mod audit;

use crate::clock::Ms;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Event {
    pub seq: i64,
    pub workspace_id: Option<String>,
    /// Plural entity name, such as `agents` or `invoices`.
    pub topic: String,
    /// `created`, `updated`, `deleted`, `state`, or a domain verb.
    pub kind: String,
    pub entity_id: String,
    pub data: Value,
    pub actor: String,
    pub at: Ms,
}
impl Event {
    pub(crate) fn from_row(r: &rusqlite::Row) -> rusqlite::Result<Event> {
        Ok(Event {
            seq: r.get("seq")?,
            workspace_id: r.get("workspace_id")?,
            topic: r.get("topic")?,
            kind: r.get("kind")?,
            entity_id: r.get("entity_id")?,
            data: crate::db::json_col(r, "data")?,
            actor: r.get("actor")?,
            at: r.get("at")?,
        })
    }
}

#[derive(Debug, Clone)]
pub struct NewEvent {
    pub workspace_id: Option<String>,
    pub topic: String,
    pub kind: String,
    pub entity_id: String,
    pub data: Value,
}
impl NewEvent {
    pub fn new(workspace_id: &str, topic: &str, kind: &str, entity_id: &str, data: Value) -> Self {
        Self {
            workspace_id: Some(workspace_id.into()),
            topic: topic.into(),
            kind: kind.into(),
            entity_id: entity_id.into(),
            data,
        }
    }
}

/// Live, unstored news for whoever is looking right now.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Signal {
    /// The workspace it belongs to. Someone who is not the owner hears only their workspaces', and
    /// of those without one only the kinds named harmless in `people::HARMLESS_SIGNALS`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace_id: Option<String>,
    /// What it is about: a conversation, run, terminal, browser tab or render id.
    pub channel: String,
    pub kind: String,
    pub data: Value,
}
