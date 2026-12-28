use super::*;
use base64::{Engine, engine::general_purpose::STANDARD_NO_PAD};
use std::collections::{BTreeMap, BTreeSet};

pub(super) struct Catalog {
    pub entries: BTreeMap<String, folders::Listed>,
    special: BTreeSet<String>,
    configured_sent: Option<String>,
    special_use: bool,
    acl: bool,
    object_id: bool,
    utf8: bool,
}

#[derive(PartialEq, Eq, Serialize)]
pub(super) struct Identity {
    pub validity: u32,
    mailbox_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    empty_uid_next: Option<u32>,
}

fn unavailable() -> Error {
    Error::new(Code::NotAllowedNow, "This server did not identify the mail folder safely.")
}

fn require_empty(rows: &Lines) -> Result<()> {
    let mut counts = rows.iter().filter_map(|(line, literal)| {
        let mut parts = line.split_ascii_whitespace();
        let (Some("*"), Some(count), Some(kind)) = (parts.next(), parts.next(), parts.next()) else {
            return None;
        };
        kind.eq_ignore_ascii_case("EXISTS").then(|| {
            if literal.is_some() || parts.next().is_some() || !count.bytes().all(|b| b.is_ascii_digit()) {
                return Err(unavailable());
            }
            count.parse::<u32>().map_err(|_| unavailable())
        })
    });
    match (counts.next(), counts.next()) {
        (Some(Ok(0)), None) => Ok(()),
        (Some(Ok(_)), None) => Err(Error::conflict("Empty this mail folder before deleting it.")),
        _ => Err(unavailable()),
    }
}

async fn entries(m: &mut Imap, cmd: &str) -> Result<BTreeMap<String, folders::Listed>> {
    let mut result = BTreeMap::new();
    for (line, literal) in inbound::list_command(m, cmd).await? {
        if line.to_ascii_uppercase().starts_with("* LIST ") {
            let folder = folders::entry(&line, literal).ok_or_else(unavailable)?;
            if result.insert(folder.id.clone(), folder).is_some() {
                return Err(unavailable());
            }
        }
    }
    Ok(result)
}

fn conventional(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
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
            | "deleted messages"
            | "archive"
            | "all mail"
            | "starred"
            | "flagged"
            | "important"
    )
}

fn restricted_char(c: char) -> bool {
    c.is_control()
        || matches!(c, '*' | '%' | '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

fn encode_name(name: &str, delimiter: Option<char>, utf8: bool) -> Result<String> {
    let invalid =
        || Error::invalid("Use a folder name without wildcards, control characters or the folder separator.");
    if name.is_empty()
        || name.trim() != name
        || name.len() > 512
        || name.chars().any(|c| restricted_char(c) || delimiter == Some(c))
    {
        return Err(invalid());
    }
    // Chausar's wire IDs use printable ASCII. For rev1 encode a single modified UTF-7 component.
    if utf8 {
        return folders::valid_id(name)
            .then(|| name.to_owned())
            .ok_or_else(|| Error::invalid("Use an ASCII folder name for this mail server."));
    }
    let mut wire = String::new();
    let mut units = Vec::new();
    let flush = |wire: &mut String, units: &mut Vec<u8>| {
        if !units.is_empty() {
            wire.push('&');
            wire.push_str(&STANDARD_NO_PAD.encode(&*units).replace('/', ","));
            wire.push('-');
            units.clear();
        }
    };
    for c in name.chars() {
        if c.is_ascii() {
            flush(&mut wire, &mut units);
            if c == '&' {
                wire.push_str("&-");
            } else {
                wire.push(c);
            }
        } else {
            for unit in c.encode_utf16(&mut [0; 2]) {
                units.extend(unit.to_be_bytes());
            }
        }
    }
    flush(&mut wire, &mut units);
    if !folders::valid_id(&wire) || delimiter.is_some_and(|d| wire.contains(d)) {
        return Err(invalid());
    }
    Ok(wire)
}

impl Catalog {
    pub(super) async fn load(c: &Conn, m: &mut Imap) -> Result<Self> {
        let caps = m.cmd("CAPABILITY").await?;
        let caps: BTreeSet<_> = caps
            .iter()
            .filter_map(|(line, _)| {
                line.get(13..).filter(|_| {
                    line.get(..13).is_some_and(|start| start.eq_ignore_ascii_case("* CAPABILITY "))
                })
            })
            .flat_map(str::split_ascii_whitespace)
            .map(str::to_ascii_uppercase)
            .collect();
        if !caps.contains("IMAP4REV1") && !caps.contains("IMAP4REV2") {
            return Err(unavailable());
        }
        let special = if caps.contains("SPECIAL-USE") {
            entries(m, "LIST (SPECIAL-USE) \"\" \"*\"").await?.into_keys().collect()
        } else {
            BTreeSet::new()
        };
        Ok(Self {
            entries: entries(m, "LIST \"\" \"*\"").await?,
            special,
            configured_sent: c.config_str("sent_folder"),
            special_use: caps.contains("SPECIAL-USE"),
            acl: caps.contains("ACL"),
            object_id: caps.contains("OBJECTID"),
            utf8: !caps.contains("IMAP4REV1"),
        })
    }

    pub(super) fn delete_checks(&self) -> [bool; 4] {
        [self.special_use, self.acl, self.object_id, self.utf8]
    }

    pub(super) fn path(&self, f: &folders::Listed) -> Vec<String> {
        if self.utf8 {
            f.delimiter.map_or_else(|| vec![f.id.clone()], |d| f.id.split(d).map(str::to_owned).collect())
        } else {
            // Reuse the display decoding for selectable mail folders.
            f.delimiter
                .map_or_else(|| vec![f.id.as_str()], |d| f.id.split(d).collect())
                .into_iter()
                .map(|part| folders::display_name(part).unwrap_or_else(|| part.into()))
                .collect()
        }
    }

    pub(super) fn protected(&self, f: &folders::Listed) -> bool {
        let name = self.path(f);
        name.last().is_some_and(|name| conventional(name))
            || self.configured_sent.as_ref().is_some_and(|sent| sent.eq_ignore_ascii_case(&f.id))
            || self.special.iter().any(|id| id.eq_ignore_ascii_case(&f.id))
            || [
                "\\INBOX",
                "\\SENT",
                "\\DRAFTS",
                "\\TRASH",
                "\\JUNK",
                "\\ARCHIVE",
                "\\ALL",
                "\\ALLMAIL",
                "\\FLAGGED",
                "\\IMPORTANT",
                "\\SPAM",
                "\\SNOOZED",
            ]
            .iter()
            .any(|flag| f.has(flag))
    }

    fn has_children(&self, id: &str, delimiter: char) -> bool {
        self.entries.keys().chain(&self.special).any(|other| {
            other.get(..id.len()).is_some_and(|stem| stem.eq_ignore_ascii_case(id))
                && other.get(id.len()..).is_some_and(|suffix| suffix.starts_with(delimiter))
        })
    }

    pub(super) fn renameable(&self, f: &folders::Listed) -> bool {
        f.selectable()
            && !f.id.chars().any(restricted_char)
            && !self.protected(f)
            && !f.has("\\HASCHILDREN")
            && f.delimiter.is_none_or(|d| !self.has_children(&f.id, d))
    }

    pub(super) fn deletable(&self, f: &folders::Listed) -> bool {
        let valid_part =
            |part: &str| !part.is_empty() && (self.utf8 || folders::display_name(part).is_some());
        self.renameable(f)
            && f.delimiter
                .map_or_else(|| valid_part(&f.id), |delimiter| f.id.split(delimiter).all(valid_part))
            && self.entries.keys().filter(|id| id.eq_ignore_ascii_case(&f.id)).count() == 1
    }

    pub(super) fn absent(&self, id: &str, delimiter: Option<char>) -> bool {
        !self.entries.keys().chain(&self.special).any(|other| other.eq_ignore_ascii_case(id))
            && delimiter.is_none_or(|d| !self.has_children(id, d))
    }

    fn exact(&self, id: &str) -> Result<&folders::Listed> {
        if !folders::valid_id(id) || id.chars().any(restricted_char) {
            return Err(stale());
        }
        self.entries.get(id).ok_or_else(stale)
    }

    async fn rights(&self, m: &mut Imap, id: &str, right: char) -> Result<()> {
        if !self.acl {
            return Ok(());
        }
        let rows = m.cmd(&format!("MYRIGHTS {}", quote(id))).await?;
        let mut rights = rows.iter().filter_map(|(line, literal)| {
            if literal.is_some() {
                return None;
            }
            let (mailbox, rights) = line.strip_prefix("* MYRIGHTS ")?.rsplit_once(' ')?;
            let name = mailbox_name(&format!("NIL {mailbox}"), None)?;
            (name == id).then_some(rights)
        });
        if rights.next().is_none_or(|value| !value.contains(right)) || rights.next().is_some() {
            return Err(Error::new(
                Code::Denied,
                "The mail server did not grant permission to change this folder.",
            ));
        }
        Ok(())
    }

    pub(super) async fn identity(&self, m: &mut Imap, id: &str) -> Result<Identity> {
        self.examine(m, id, false).await
    }

    async fn examine(&self, m: &mut Imap, id: &str, empty: bool) -> Result<Identity> {
        let command = format!("EXAMINE {}", quote(id));
        let (rows, completion) =
            if empty { inbound::control(m, &command).await? } else { m.command(&command).await? };
        let empty_uid_next = if empty {
            require_empty(&rows)?;
            Some(folders::examined(&rows, &completion, "UIDNEXT")?)
        } else {
            None
        };
        let validity = folders::examined(&rows, &completion, "UIDVALIDITY")?;
        let mailbox_id = if self.object_id {
            let mut ids = rows
                .iter()
                .filter_map(|(line, _)| line.strip_prefix("* "))
                .chain([completion.as_str()])
                .filter_map(|line| {
                    let (start, rest) = line.split_once(" (")?;
                    if !start.eq_ignore_ascii_case("OK [MAILBOXID") {
                        return None;
                    }
                    let (id, _) = rest.split_once(")]")?;
                    (id.len() <= 255
                        && !id.is_empty()
                        && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-'))
                    .then_some(id)
                });
            let id = ids.next().ok_or_else(unavailable)?;
            if ids.any(|other| other != id) {
                return Err(unavailable());
            }
            Some(id.to_owned())
        } else {
            None
        };
        Ok(Identity { validity, mailbox_id, empty_uid_next })
    }

    pub(super) async fn prepare(
        &self,
        m: &mut Imap,
        change: &Edit,
    ) -> Result<(Option<String>, Option<String>, Option<char>, Option<Identity>)> {
        let (source, name, parent, delimiter) = match change {
            Edit::Create { parent: Some(parent), name } => {
                let row = self.exact(parent)?;
                let Some(d) = row
                    .delimiter
                    .filter(|_| row.selectable() && !self.protected(row) && !row.has("\\NOINFERIORS"))
                else {
                    return Err(unavailable());
                };
                (None, name, Some(parent.as_str()), Some(d))
            }
            Edit::Create { parent: None, name } => {
                let root = entries(m, "LIST \"\" \"\"").await?;
                let delimiter = root.get("").filter(|_| root.len() == 1).ok_or_else(unavailable)?.delimiter;
                (None, name, None, delimiter)
            }
            Edit::Rename { folder, name } => {
                let row = self.exact(folder)?;
                if !self.renameable(row) {
                    return Err(Error::invalid("Choose a regular mail folder with no subfolders to rename."));
                }
                let parent = row.delimiter.and_then(|d| row.id.rsplit_once(d).map(|(p, _)| p));
                (Some(folder.as_str()), name, parent, row.delimiter)
            }
            Edit::Delete { folder } => {
                let row = self.exact(folder)?;
                if !self.deletable(row) {
                    return Err(Error::invalid("Choose a regular mail folder with no subfolders to delete."));
                }
                self.rights(m, folder, 'x').await?;
                let identity = self.examine(m, folder, true).await?;
                return Ok((Some(folder.clone()), None, row.delimiter, Some(identity)));
            }
        };
        let leaf = encode_name(name, delimiter, self.utf8)?;
        let destination = match (parent, delimiter) {
            (Some(parent), Some(d)) => format!("{parent}{d}{leaf}"),
            _ => leaf,
        };
        if !folders::valid_id(&destination)
            || conventional(name)
            || self.configured_sent.as_ref().is_some_and(|sent| sent.eq_ignore_ascii_case(&destination))
            || self.entries.keys().chain(&self.special).any(|id| id.eq_ignore_ascii_case(&destination))
            || delimiter.is_some_and(|d| self.has_children(&destination, d))
        {
            return Err(Error::conflict("That folder name is reserved or already exists."));
        }
        if let Some(from) = source {
            self.rights(m, from, 'x').await?;
        }
        if let Some(parent) = parent {
            self.rights(m, parent, 'k').await?;
        }
        let identity = match source.or(parent) {
            Some(id) => Some(self.identity(m, id).await?),
            None => None,
        };
        Ok((source.map(str::to_owned), Some(destination), delimiter, identity))
    }
}
