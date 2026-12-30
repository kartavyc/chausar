//! Agents resolves a linked room and its human posts inside the Inbox
//! transaction. Only the selected answer may cross back into a draft.
use crate::{Ctx, Result, Role, Tx, kernel::MessagingScope};
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::Serialize;

#[derive(Serialize, JsonSchema)]
pub struct HelpReader {
    pub device_id: String,
    pub name: String,
    pub role: Role,
}

#[derive(Serialize, JsonSchema)]
pub struct HelpRoom {
    pub id: String,
    pub title: String,
    pub readers: Vec<HelpReader>,
    pub pending_invite: bool,
    pub revision: String,
}

pub struct HelpPost<'a> {
    pub workspace: &'a str,
    pub room: &'a str,
    pub id: &'a str,
    pub text: &'a str,
    pub revision: &'a str,
}

pub struct HelpAnswer {
    pub source: String,
    pub room: String,
    pub post_revision: String,
    pub text: String,
    pub revision: String,
}

pub struct TeamHelp {
    pub rooms: fn(&Ctx, &Connection, &MessagingScope) -> Result<Vec<HelpRoom>>,
    pub post: fn(&Tx, HelpPost<'_>) -> Result<()>,
    pub answer: fn(&Ctx, &Connection, &str) -> Result<HelpAnswer>,
}
