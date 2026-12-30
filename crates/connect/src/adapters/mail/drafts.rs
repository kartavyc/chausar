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

#[derive(Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct Copy {
    folder: String,
    validity: u32,
    uid: u32,
    digest: String,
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

    pub(crate) async fn previous(&mut self, copy: &Copy) -> Result<Vec<u8>> {
        if copy.uid >= self.next {
            return Err(changed());
        }
        self.read(copy).await
    }

    async fn read(&mut self, copy: &Copy) -> Result<Vec<u8>> {
        if copy.validity != self.validity || copy.folder != self.identity() || copy.uid == 0 {
            return Err(changed());
        }
        let row = inbound::fetch_one(&mut self.m, copy.uid, "UID FLAGS BODY.PEEK[]", 1024 * 1024)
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
            || hex::encode(Sha256::digest(bytes)) != copy.digest
        {
            return Err(changed());
        }
        Ok(bytes.clone())
    }

    pub(crate) async fn append(&mut self, raw: &[u8], verify: Verify<'_>) -> Result<Copy> {
        verify()?;
        let status = inbound::append(&mut self.m, &self.name, raw, verify).await?;
        let uid = appended(&status, self.validity, self.next).ok_or_else(changed)?;
        let copy = Copy {
            folder: self.identity(),
            validity: self.validity,
            uid,
            digest: hex::encode(Sha256::digest(raw)),
        };
        // A refusal on a subsequent read cannot prove APPEND was refused.
        self.select(false).await.map_err(|_| changed())?;
        self.read(&copy).await?;
        verify().map_err(|_| changed())?;
        Ok(copy)
    }

    pub(crate) async fn check_retirement(&mut self, old: &Copy, verify: Verify<'_>) -> Result<()> {
        self.select(true).await?;
        self.previous(old).await?;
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
