//! Operate only on the UID returned by our own APPEND, in the same mailbox,
//! and only while the server still has the exact bytes we put there.
use super::{structure::Item, *};
use crate::content_hash;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

pub(crate) fn changed() -> Error {
    Error::conflict("The mailbox or draft changed. Check Drafts in your email app.")
}

fn unsupported() -> Error {
    Error::invalid(
        "This server did not identify one Drafts folder with safe draft updates. Use your email app.",
    )
}

// 20 MiB of files after MIME base64 and line wrapping, plus the letter and headers.
pub(crate) const MAX_DRAFT: usize = 30 * 1024 * 1024;

#[derive(Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct Copy {
    folder: String,
    validity: u32,
    uid: u32,
    digest: String,
    // Older receipts covered plain letters under 900 KiB.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    size: Option<usize>,
}

pub(crate) struct Mailbox {
    m: Imap,
    name: String,
    validity: u32,
    next: u32,
}

async fn discover(c: &Conn, m: &mut Imap) -> Result<String> {
    let (lines, _) = inbound::control(m, "CAPABILITY").await?;
    let caps: BTreeSet<_> = lines
        .iter()
        .filter_map(|(line, _)| line.get(13..).filter(|_| line[..13].eq_ignore_ascii_case("* CAPABILITY ")))
        .flat_map(str::split_ascii_whitespace)
        .map(str::to_ascii_uppercase)
        .collect();
    if !caps.contains("UIDPLUS") && !caps.contains("IMAP4REV2") {
        return Err(unsupported());
    }
    let command =
        if caps.contains("SPECIAL-USE") { r#"LIST "" "*" RETURN (SPECIAL-USE)"# } else { r#"LIST "" "*""# };
    let mut names = BTreeSet::new();
    let mut special = Vec::new();
    let mut fallback = Vec::new();
    for (line, data) in inbound::list_command(m, command).await? {
        if !line.to_ascii_uppercase().starts_with("* LIST ") {
            continue;
        }
        let f = folders::entry(&line, data).ok_or_else(unsupported)?;
        if !names.insert(f.id.clone()) {
            return Err(unsupported());
        }
        if f.has("\\DRAFTS") {
            special.push(f);
        } else if f.id.eq_ignore_ascii_case("Drafts") {
            fallback.push(f);
        }
    }
    let chosen = if special.is_empty() { fallback } else { special };
    let [f] = chosen.as_slice() else { return Err(unsupported()) };
    if !f.selectable()
        || !folders::valid_id(&f.id)
        || f.id.eq_ignore_ascii_case("INBOX")
        || c.config_str("sent_folder").is_some_and(|s| s.eq_ignore_ascii_case(&f.id))
        || [
            "\\INBOX",
            "\\SENT",
            "\\TRASH",
            "\\JUNK",
            "\\ALL",
            "\\ALLMAIL",
            "\\ARCHIVE",
            "\\FLAGGED",
            "\\IMPORTANT",
            "\\SPAM",
        ]
        .iter()
        .any(|role| f.has(role))
    {
        return Err(unsupported());
    }
    Ok(f.id.clone())
}

fn appended(status: &str, validity: u32, next: u32) -> Option<u32> {
    let status = status.to_ascii_uppercase();
    let (code, _) = status.strip_prefix("OK [APPENDUID ")?.split_once(']')?;
    let (epoch, id) = code.split_once(' ')?;
    let uid = organize::number(id)?;
    (organize::number(epoch)? == validity && uid >= next).then_some(uid)
}

pub(crate) enum AppendFailure {
    Refused(Error),
    Unconfirmed,
}

type Verify<'a> = &'a (dyn Fn() -> Result<()> + Sync);

impl Mailbox {
    pub(crate) async fn open(c: &Conn, verify: Verify<'_>) -> Result<Self> {
        let k = cfg(c)?;
        verify()?;
        let mut m = Imap::connect(&k.imap.0, k.imap.1, k.plain, &k.user, &k.pass).await?;
        let name = discover(c, &mut m).await?;
        c.ctx.read(|db| folder_management::check_folder_change(db, c, &name))?;
        let (rows, status) = inbound::control(&mut m, &format!("EXAMINE {}", quote(&name))).await?;
        let validity = folders::examined(&rows, &status, "UIDVALIDITY")?;
        let next = folders::examined(&rows, &status, "UIDNEXT")?;
        verify()?;
        Ok(Self { m, name, validity, next })
    }

    pub(crate) fn identity(&self) -> String {
        content_hash(&json!([self.name, self.validity]))
    }

    pub(crate) fn label(&self) -> String {
        folders::display_name(&self.name).unwrap_or_else(|| self.name.clone())
    }

    async fn select(&mut self, write: bool) -> Result<()> {
        let op = if write { "SELECT" } else { "EXAMINE" };
        let (rows, status) = inbound::control(&mut self.m, &format!("{op} {}", quote(&self.name))).await?;
        if folders::examined(&rows, &status, "UIDVALIDITY")? != self.validity
            || (write && !status.to_ascii_uppercase().starts_with("OK [READ-WRITE]"))
        {
            return Err(changed());
        }
        Ok(())
    }

    // Mail clients commonly APPEND a replacement before flagging the old UID.
    // Search can veto a change, never identify a message to read or remove.
    // Even a substring match outside the expected set means we cannot be sure.
    async fn check_copies(&mut self, id: &str, old: &Copy, next: Option<&Copy>) -> Result<()> {
        let query = format!("UID SEARCH HEADER Message-ID {}", quote(&email::search_id(id)?));
        let (rows, _) = inbound::control(&mut self.m, &query).await?;
        let mut expected = BTreeSet::from([old.uid]);
        if let Some(copy) = next {
            expected.insert(copy.uid);
        }
        let mut searched = false;
        for (line, _) in rows {
            let upper = line.to_ascii_uppercase();
            if upper.starts_with("* ESEARCH") || upper.starts_with("* OK [UIDVALIDITY ") {
                return Err(changed());
            }
            if let Some(ids) = upper.strip_prefix("* SEARCH") {
                if searched || !ids.starts_with(' ') {
                    return Err(changed());
                }
                searched = true;
                for id in ids.split_ascii_whitespace() {
                    if !expected.remove(&organize::number(id).ok_or_else(changed)?) {
                        return Err(changed());
                    }
                }
            }
        }
        if !searched || !expected.is_empty() {
            return Err(changed());
        }
        Ok(())
    }

    pub(crate) async fn previous(&mut self, copy: &Copy, id: &str) -> Result<Vec<u8>> {
        if copy.uid >= self.next {
            return Err(changed());
        }
        let raw = self.read(copy).await?;
        self.check_copies(id, copy, None).await?;
        Ok(raw)
    }

    async fn read(&mut self, copy: &Copy) -> Result<Vec<u8>> {
        if copy.validity != self.validity || copy.folder != self.identity() || copy.uid == 0 {
            return Err(changed());
        }
        // Do not let one large draft raise the read budget for other UIDs.
        let limit = copy.size.unwrap_or(900 * 1024).min(MAX_DRAFT);
        let row = inbound::fetch_one(&mut self.m, copy.uid, "UID FLAGS BODY.PEEK[]", limit + 16 * 1024)
            .await
            .map_err(|_| changed())?;
        let Some(Item::List(flags)) = row.exact("FLAGS") else { return Err(changed()) };
        let has = |flag: &str| {
            flags.iter().any(|f| matches!(f, Item::Atom(name) if name.eq_ignore_ascii_case(flag)))
        };
        let Some(Item::Text(bytes)) = row.exact("BODY[]") else { return Err(changed()) };
        if !has("\\Draft")
            || has("\\Deleted")
            || flags.iter().any(|f| !matches!(f, Item::Atom(_)))
            || bytes.len() > limit
            || hex::encode(Sha256::digest(bytes)) != copy.digest
        {
            return Err(changed());
        }
        Ok(bytes.clone())
    }

    pub(crate) async fn append(
        &mut self,
        raw: &[u8],
        verify: Verify<'_>,
    ) -> std::result::Result<Copy, AppendFailure> {
        use AppendFailure::{Refused, Unconfirmed};
        verify().map_err(Refused)?;
        // APPEND is synchronizing. A stale local file while waiting for "+"
        // stops the literal entirely. Once it starts, only a tagged NO/BAD
        // proves refusal. Even a failed verification read is then uncertain.
        let mut started = false;
        let status = inbound::append(&mut self.m, &self.name, raw, &mut || {
            verify()?;
            started = true;
            Ok(())
        })
        .await
        .map_err(|e| if !started || e.code == Code::InvalidInput { Refused(e) } else { Unconfirmed })?;
        let uid = appended(&status, self.validity, self.next).ok_or(Unconfirmed)?;
        let copy = Copy {
            folder: self.identity(),
            validity: self.validity,
            uid,
            digest: hex::encode(Sha256::digest(raw)),
            size: Some(raw.len()),
        };
        self.select(false).await.map_err(|_| Unconfirmed)?;
        self.read(&copy).await.map_err(|_| Unconfirmed)?;
        verify().map_err(|_| Unconfirmed)?;
        Ok(copy)
    }

    pub(crate) async fn check_retirement(
        &mut self,
        old: &Copy,
        id: &str,
        replacement: Option<&Copy>,
        verify: Verify<'_>,
    ) -> Result<()> {
        self.select(true).await?;
        self.read(old).await?;
        self.check_copies(id, old, replacement).await?;
        verify()
    }

    pub(crate) async fn retire(&mut self, old: &Copy, verify: Verify<'_>) -> Result<()> {
        let uid = old.uid;
        let (rows, _) =
            inbound::control(&mut self.m, &format!("UID STORE {uid} +FLAGS.SILENT (\\Deleted)")).await?;
        if rows.iter().any(|(l, _)| l.to_ascii_uppercase().starts_with("* OK [UIDVALIDITY ")) {
            return Err(changed());
        }
        verify()?;
        // Never CLOSE or issue a mailbox-wide EXPUNGE. A server can accept
        // STORE for an absent UID, so also require positive proof of absence.
        inbound::control(&mut self.m, &format!("UID EXPUNGE {uid}")).await?;
        let (rows, _) = inbound::control(&mut self.m, &format!("UID SEARCH UID {uid}")).await?;
        let mut results = rows
            .iter()
            .map(|(s, _)| s.to_ascii_uppercase())
            .filter(|s| s.starts_with("* SEARCH") || s.starts_with("* ESEARCH"));
        if results.next().as_deref() != Some("* SEARCH") || results.next().is_some() {
            return Err(changed());
        }
        verify()
    }
}
