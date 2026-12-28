//! Shared account, folder and message checks for mailbox organization.
use super::*;
use crate::{connection::Connection, inbox, who};
use chausar_kernel::{Ctx, Facts, rusqlite::Connection as Db, shown::Shown};

#[derive(Deserialize, JsonSchema)]
pub(crate) struct Folders {}

pub(crate) fn review(ctx: &Ctx, tool: &str, input: &Value) -> Option<Result<Facts>> {
    match tool {
        "mail.mark_read" => Some(super::mark::review(ctx, input)),
        "mail.move" => Some(super::move_inbox::review(ctx, input)),
        _ => None,
    }
}

pub(crate) fn needs_one_account(tool: &str) -> bool {
    matches!(tool, "mail.folders" | "mail.location" | "mail.mark_read" | "mail.move")
}

pub(super) fn account(ctx: &Ctx, input: &Value) -> Result<Connection> {
    match input.get("connection_id").and_then(Value::as_str) {
        Some(id) => who::account(ctx, id),
        None => who::only_account(ctx, "mail"),
    }
    .ok_or_else(changed)
}

pub(super) fn changed() -> Error {
    Error::conflict("The mail account or the selected email changed. Check them and try again.")
}

fn account_works(row: &Connection) -> Result<()> {
    if row.connector != "mail" || row.orphaned || !crate::connection::works(row) {
        return Err(changed());
    }
    email::sender(row)
}

pub(super) fn current_account(c: &Conn) -> Result<Connection> {
    let now = who::account(&c.ctx, &c.row.id).ok_or_else(changed)?;
    account_works(&now)?;
    if now.updated_at != c.row.updated_at || email::binding(&now) != email::binding(&c.row) {
        return Err(changed());
    }
    Ok(now)
}

pub(super) fn number(s: &str) -> Option<u32> {
    if s.starts_with('0') || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}

#[derive(serde::Serialize)]
pub(super) struct Item {
    pub id: String,
    pub rfc: String,
    pub subject: Option<String>,
}

impl Item {
    pub fn shown(&self, label: &str) -> Shown {
        Shown::new(label, [&self.id, &self.rfc, self.subject.as_deref().unwrap_or_default()].join("\n"))
    }
}

#[derive(serde::Serialize)]
pub(super) struct Source {
    pub folder: Option<String>,
    pub validity: u32,
    pub uid: u32,
    pub item: Item,
}

pub(super) fn source(db: &Db, ws: &str, row: &Connection, id: &str) -> Result<Source> {
    account_works(row)?;
    let msg = inbox::message(db, ws, id)?;
    let thread = inbox::thread(db, ws, &msg.thread_id)?;
    if thread.channel != "mail"
        || thread.connection_id.as_deref() != Some(&row.id)
        || msg.direction != inbox::Direction::In
    {
        return Err(changed());
    }
    let filed_mailbox = msg.meta["approval_mailbox"].as_str();
    if filed_mailbox.is_some() && filed_mailbox != inbox::direct_email::mailbox_hash(row).as_deref() {
        return Err(changed());
    }
    let external = msg.external_id.as_deref().ok_or_else(changed)?;
    let (folder, coordinates) = if let Some(named) = external.strip_prefix("folder:") {
        let (hash, coordinates) = named.split_once(':').ok_or_else(changed)?;
        let [folder] = msg.meta["folder_ids"].as_array().map(Vec::as_slice).ok_or_else(changed)? else {
            return Err(changed());
        };
        let folder = folder.as_str().filter(|id| folders::valid_id(id)).ok_or_else(changed)?;
        if filed_mailbox.is_none()
            || folder.eq_ignore_ascii_case("INBOX")
            || folders::source_key(&email::binding(row), folder) != hash
        {
            return Err(changed());
        }
        (Some(folder.to_owned()), coordinates)
    } else {
        (None, external)
    };
    let (v, u) = coordinates.split_once(':').ok_or_else(changed)?;
    let validity = number(v).ok_or_else(changed)?;
    let uid = number(u).ok_or_else(changed)?;
    let rfc = email::search_id(msg.meta["message_id"].as_str().ok_or_else(changed)?)?;
    Ok(Source { folder, validity, uid, item: Item { id: msg.id, rfc, subject: msg.subject } })
}

pub(super) async fn select(m: &mut Imap, mailbox: &str, validity: u32) -> Result<()> {
    let (rows, status) = m.command(&format!("SELECT {mailbox}")).await?;
    if folders::examined(&rows, &status, "UIDVALIDITY").ok() != Some(validity)
        || rows
            .iter()
            .filter_map(|(line, _)| line.strip_prefix("* "))
            .chain([status.as_str()])
            .any(|line| line.to_ascii_uppercase().starts_with("OK [READ-ONLY]"))
    {
        return Err(changed());
    }
    Ok(())
}
