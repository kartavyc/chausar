//! Read-only checks of additional IMAP folders. Each folder has its own UID namespace.

use super::*;
use crate::{connection, connector::MailFolder, inbox::Message};
use base64::{Engine, engine::general_purpose::STANDARD_NO_PAD};
use chausar_kernel::rusqlite::{Connection as Db, OptionalExtension, params};

pub(super) fn display_name(wire: &str) -> Option<String> {
    let mut parts = wire.split('&');
    let mut display = parts.next()?.to_owned();
    for part in parts {
        let (encoded, tail) = part.split_once('-')?;
        if encoded.is_empty() {
            display.push('&');
        } else {
            let bytes = STANDARD_NO_PAD.decode(encoded.replace(',', "/")).ok()?;
            let (units, rest) = bytes.as_chunks::<2>();
            let decoded =
                String::from_utf16(&units.iter().copied().map(u16::from_be_bytes).collect::<Vec<_>>())
                    .ok()?;
            if !rest.is_empty() || decoded.chars().any(unsafe_char) {
                return None;
            }
            display.push_str(&decoded);
        }
        display.push_str(tail);
    }
    Some(display)
}

pub(super) struct Listed {
    pub id: String,
    pub delimiter: Option<char>,
    pub flags: Vec<String>,
}

impl Listed {
    pub fn has(&self, flag: &str) -> bool {
        self.flags.iter().any(|found| found == flag)
    }

    pub fn selectable(&self) -> bool {
        !self.has("\\NOSELECT") && !self.has("\\NONEXISTENT")
    }

    fn move_destination(&self) -> bool {
        self.selectable() && !self.id.eq_ignore_ascii_case("INBOX") && !self.has("\\INBOX")
    }

    pub fn folder(self) -> MailFolder {
        let path: Vec<_> = self
            .delimiter
            .map_or_else(|| vec![self.id.as_str()], |d| self.id.split(d).collect())
            .into_iter()
            .map(|part| {
                // A native UTF-8 path may contain literal ampersands as well as non-ASCII text.
                if self.id.is_ascii() {
                    display_name(part).unwrap_or_else(|| part.into())
                } else {
                    part.into()
                }
            })
            .collect();
        let name = path.last().cloned().unwrap_or_default();
        MailFolder { id: self.id, name, path }
    }
}

pub(super) fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.trim() == id && id.len() <= 512 && !id.chars().any(unsafe_char)
}

pub(super) fn unsafe_char(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

pub(super) fn source_key(binding: &str, id: &str) -> String {
    crate::content_hash(&json!([binding, id]))
}

pub(super) fn entry(line: &str, literal: Option<Vec<u8>>) -> Option<Listed> {
    let upper = line.to_ascii_uppercase();
    let (flags, _) = upper.strip_prefix("* LIST (")?.split_once(')')?;
    let rest = line[8 + flags.len() + 1..].trim_start();
    let id = mailbox_name(rest, literal)?;
    let delimiter = match rest.split_once(' ')?.0 {
        nil if nil.eq_ignore_ascii_case("NIL") => None,
        token => {
            let mut chars = token.strip_prefix('"')?.strip_suffix('"')?.chars();
            let delimiter = chars.next()?;
            let delimiter = if delimiter == '\\' { chars.next()? } else { delimiter };
            if chars.next().is_some() {
                return None;
            }
            Some(delimiter)
        }
    };
    Some(Listed { id, delimiter, flags: flags.split_ascii_whitespace().map(str::to_string).collect() })
}

pub(super) fn eligible_for_poll(folder: &Listed, configured_sent: Option<&str>) -> bool {
    let id = &folder.id;
    folder.selectable()
        && !["\\SENT", "\\DRAFTS", "\\TRASH", "\\JUNK", "\\ALL", "\\INBOX"]
            .iter()
            .any(|flag| folder.has(flag))
        && configured_sent != Some(id.as_str())
        && !matches!(
            id.to_ascii_lowercase().as_str(),
            "inbox"
                | "sent"
                | "sent mail"
                | "sent items"
                | "drafts"
                | "outbox"
                | "junk"
                | "spam"
                | "trash"
                | "deleted items"
        )
}

async fn listed(m: &mut Imap, pattern: &str) -> Result<Vec<Listed>> {
    Ok(inbound::list(m, pattern).await?.into_iter().filter_map(|(line, data)| entry(&line, data)).collect())
}

/// Verify the exact wire name. LIST patterns may also return other folders.
pub(super) async fn destination(m: &mut Imap, id: &str) -> Result<bool> {
    let folders = listed(m, id).await?;
    let mut named = folders.iter().filter(|folder| folder.id == id);
    let Some(found) = named.next().filter(|folder| folder.move_destination()) else {
        return Err(Error::not_found("selectable mail folder", id));
    };
    if named.next().is_some() {
        return Err(Error::conflict("The mail server listed this folder more than once."));
    }
    Ok(["\\ALL", "\\FLAGGED", "\\IMPORTANT"].iter().any(|flag| found.has(flag)))
}

// Check for conflicting roles before filtering. A second LIST line marking this
// name as Drafts or non-selectable must not leave the first one eligible.
async fn choices(m: &mut Imap, eligible: impl Fn(&Listed) -> bool) -> Result<Vec<MailFolder>> {
    let mut by_id = std::collections::BTreeMap::new();
    for folder in listed(m, "*").await? {
        if valid_id(&folder.id) {
            let id = folder.id.clone();
            let available = eligible(&folder).then(|| folder.folder());
            by_id.entry(id).and_modify(|f| *f = None).or_insert(available);
        }
    }
    Ok(by_id.into_values().flatten().collect())
}

pub(super) async fn destinations(c: &Conn, k: Cfg) -> Result<Value> {
    super::organize::current_account(c)?;
    let mut m = Imap::connect(&k.imap.0, k.imap.1, k.plain, &k.user, &k.pass).await?;
    let folders = choices(&mut m, Listed::move_destination).await?;
    m.logout().await;
    super::organize::current_account(c)?;
    Ok(json!({"connection_id":c.row.id, "folders":folders}))
}

async fn connect(c: &Conn) -> Result<(Cfg, Imap)> {
    email::sender(&c.row)?;
    let k = cfg(c)?;
    let client = Imap::connect(&k.imap.0, k.imap.1, k.plain, &k.user, &k.pass).await?;
    Ok((k, client))
}

async fn eligible(c: &Conn, m: &mut Imap) -> Result<Vec<MailFolder>> {
    let sent = c.config_str("sent_folder");
    let mut found = choices(m, |folder| eligible_for_poll(folder, sent.as_deref())).await?;
    found.sort_by(|a, b| a.path.cmp(&b.path).then(a.id.cmp(&b.id)));
    Ok(found)
}

pub(crate) async fn list(c: &Conn) -> Result<Vec<MailFolder>> {
    let (_, mut m) = connect(c).await?;
    let found = eligible(c, &mut m).await?;
    m.logout().await;
    Ok(found)
}

#[derive(Deserialize, serde::Serialize)]
pub(crate) struct Cursor {
    validity: u32,
    last: u32,
}

/// A poll can discover a replacement folder while a draft or workflow event is waiting.
/// A UID is evidence only within the exact folder and UIDVALIDITY that delivered it.
pub(crate) fn current_arrival(db: &Db, row: &connection::Connection, msg: &Message) -> Result<bool> {
    let Some(external) = msg.external_id.as_deref() else { return Ok(false) };
    let Some([id]) = msg.meta["folder_ids"].as_array().map(Vec::as_slice) else { return Ok(false) };
    let Some(id) = id.as_str().filter(|id| valid_id(id)) else { return Ok(false) };
    let (coordinates, checkpoint) = if id == "INBOX" {
        (external, connection::cursor(db, &row.id)?)
    } else {
        let binding = email::binding(row);
        let prefix = format!("folder:{}:", source_key(&binding, id));
        let Some(coordinates) = external.strip_prefix(&prefix) else { return Ok(false) };
        // Older mail did not record the selection ID. It can only belong to
        // an enrollment that already existed when the engine filed it.
        let selection = msg.meta["imap_selection"].as_str();
        let saved: Option<String> = db
            .query_row(
                "SELECT cursor FROM mail_folder_sync WHERE workspace_id=? AND connection_id=?
                 AND binding=? AND folder_id=? AND cursor IS NOT NULL
                 AND (id=?5 OR (?5 IS NULL AND enrolled_at<?6))",
                params![row.workspace_id, row.id, binding, id, selection, msg.received_at],
                |r| r.get(0),
            )
            .optional()?;
        (coordinates, saved.and_then(|s| serde_json::from_str(&s).ok()))
    };
    let Some((v, u)) = coordinates.split_once(':') else { return Ok(false) };
    let Some((validity, uid)) = organize::number(v).zip(organize::number(u)) else { return Ok(false) };
    Ok(checkpoint
        .and_then(|v| serde_json::from_value::<Cursor>(v).ok())
        .is_some_and(|cursor| cursor.validity == validity && cursor.last >= uid))
}

pub(super) fn examined(rows: &Lines, completion: &str, key: &str) -> Result<u32> {
    let prefix = format!("OK [{key} ");
    let invalid = || net("IMAP", false, "the folder did not provide a usable UID checkpoint");
    let mut values = rows
        .iter()
        .filter_map(|(line, _)| line.strip_prefix("* "))
        .chain(std::iter::once(completion))
        .map(str::to_ascii_uppercase)
        .filter_map(|line| {
            line.strip_prefix(&prefix)
                .map(|tail| tail.split_once(']').and_then(|(n, _)| super::organize::number(n)))
        })
        .map(|n| n.ok_or_else(invalid));
    let value = values.next().ok_or_else(invalid)??;
    for n in values {
        if n? != value {
            return Err(invalid());
        }
    }
    Ok(value)
}

pub(crate) async fn poll(
    c: &Conn,
    id: &str,
    binding: &str,
    enrolled_at: i64,
    cursor: Option<&Cursor>,
) -> Result<(Cursor, bool, Vec<Inbound>)> {
    let (k, mut m) = connect(c).await?;
    if !eligible(c, &mut m).await?.iter().any(|folder| folder.id == id) {
        return Err(Error::not_found("mail folder", id));
    }
    let (lines, completion) = inbound::control(&mut m, &format!("EXAMINE {}", quote(id))).await?;
    let validity = examined(&lines, &completion, "UIDVALIDITY")?;
    let latest = examined(&lines, &completion, "UIDNEXT")? - 1;
    // A new or recreated folder starts at the current UID, including an empty folder.
    let mut last = cursor.filter(|p| p.validity == validity).map_or(latest, |p| p.last);
    if last > latest {
        return Err(net("IMAP", false, "UIDNEXT moved backwards"));
    }
    let mut messages = vec![];
    if last < latest {
        let end = last.saturating_add(50).min(latest);
        let key = source_key(binding, id);
        let folder = inbound::SelectedFolder { key: &key, enrolled_at };
        messages = inbound::read_range(
            &mut m,
            validity.into(),
            u64::from(last + 1)..=u64::from(end),
            &k.address,
            Some(folder),
        )
        .await?;
        messages.retain(|message| email::mailbox(&message.from).is_ok());
        for message in &mut messages {
            message.meta["folder_ids"] = json!([id]);
        }
        last = end;
    }
    m.logout().await;
    Ok((Cursor { validity, last }, last < latest, messages))
}
