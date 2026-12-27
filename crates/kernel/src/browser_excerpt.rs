//! A browser review can start one answer in a direct conversation. Nothing here
//! grants access to a tab, and only the browser module can release the excerpt.
use crate::{Ctx, Result, Tx};
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::Serialize;

#[derive(Clone, PartialEq, Eq, Serialize, JsonSchema)]
#[schemars(rename = "BrowserExcerptRecipient")]
pub struct Recipient {
    pub conversation_id: String,
    pub conversation_title: String,
    pub agent_id: String,
    pub agent_name: String,
    #[serde(skip)]
    #[schemars(skip)]
    pub revision: (i64, i64, i64),
}

pub struct Conversations {
    pub agent: fn(&Connection, &str, &str) -> Result<String>,
    pub recipient: fn(&Connection, &str, &str, &str, Option<&str>) -> Result<Recipient>,
    pub start: fn(&Tx, &str, &Recipient, &str, &str) -> Result<String>,
}

/// Refuse a shared workspace and return its current device-access revision.
pub struct Audience(pub fn(&Connection, &str, crate::Ms) -> Result<i64>);

#[async_trait::async_trait]
pub trait Source: Send + Sync {
    async fn take(&self, c: &Ctx, run: &str, review: &str) -> Result<String>;
}

pub struct Delivery(pub std::sync::Arc<dyn Source>);
