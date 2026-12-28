//! The agent, workflow and Inbox each check their own journal in the same
//! snapshot. No path, provider handle or arbitrary file ID is a read grant.
use crate::{Actor, Event, Result};
use rusqlite::Connection;
use serde_json::Value;

pub struct Selection {
    pub request: Value,
    pub event: Event,
    pub exact_sender: bool,
    pub revision: String,
}

pub struct WorkflowFiles(pub fn(&Connection, &str, &Actor, &str, &str) -> Result<Option<Selection>>);
pub struct InboxFiles(pub fn(&Connection, &str, &str, &Selection) -> Result<Option<Value>>);

/// Bind the exact ordered files, including any text already supplied by Slack.
/// The journal and approval carry only the digest and display metadata.
pub fn revision(event: &Event, message: &Value) -> String {
    use sha2::{Digest, Sha256};
    let mut data = serde_json::json!([
        event.workspace_id,
        event.seq,
        event.entity_id,
        event.data["reply_route"],
        message["id"],
        message["attachments"],
        message["meta"]["slack_file_previews"],
        message["meta"]["voice_note"],
        message["text"]
    ]);
    data.sort_all_objects();
    hex::encode(Sha256::digest(data.to_string()))
}
