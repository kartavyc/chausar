//! A private working copy has no message id, send permission, receipt or events.
//! Its version includes the outbox because the normal conversation revision
//! deliberately ignores saved and discarded drafts.
use super::*;
use crate::{adapters::email, connection, content_hash};
use chausar_kernel::{Ctx, Op, Secret, Tx, Vault, base, new_id, people::nothing_here};
use rusqlite::Connection as Db;
use serde_json::json;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MailRecoveryVersion {
    login: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    local_id: Option<String>,
    version: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct MailEditor {
    thread_id: String,
    mail_edit: String,
    reply_revision: String,
    login: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    local_id: Option<String>,
    /// On a fresh visit, open the most recently edited local reply.
    #[serde(default)]
    resume: bool,
    /// Check whether this exact edit reached the outbox before a lost or failed response.
    #[serde(default)]
    check_key: Option<String>,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct UnfinishedCc {
    value: String,
    added: Vec<String>,
    source: String,
    updated: Ms,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct UnfinishedReply {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    key: String,
    text: String,
    revision: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    cc: Option<UnfinishedCc>,
    #[serde(default)]
    files: Vec<send::ExpectFile>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    subject: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    parent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    source_draft: Option<String>,
}

#[derive(Serialize, JsonSchema)]
struct MailChoice {
    #[serde(skip_serializing_if = "Option::is_none")]
    local_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    version: String,
    updated_at: Ms,
    preview: String,
    files: usize,
    has_cc: bool,
}

#[derive(Serialize, JsonSchema)]
struct MailRecovery {
    #[serde(skip_serializing_if = "Option::is_none")]
    local_id: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    choices: Vec<MailChoice>,
    version: String,
    /// The edit is already in this thread's outbox. This does not confirm delivery.
    #[serde(skip_serializing_if = "Option::is_none")]
    submitted_key: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reply: Option<UnfinishedReply>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct KeepMailReply {
    editor: MailEditor,
    version: String,
    /// Absent to discard the exact version, including an edit cleared by typing.
    reply: Option<UnfinishedReply>,
}

pub(super) fn binding(c: &Ctx, db: &Db, t: &Thread) -> Result<String> {
    if !send::EMAIL.contains(&t.channel.as_str())
        || t.group_chat
        || t.person_id.is_none()
        || !c.is_host_owner()
        || c.is_local_script()
        || c.approval().is_some()
        || c.model_request().is_some()
        || c.agent_email_grant().is_some()
        || c.workspace()? != t.workspace_id
        || chausar_kernel::hold::is_held(db, &t.workspace_id)?
        || base::workspace(db, &t.workspace_id)?.state != base::WorkspaceState::Active
    {
        return Err(nothing_here());
    }
    let row = connection::get(db, &t.workspace_id, t.connection_id.as_deref().ok_or_else(nothing_here)?)?;
    if row.connector != t.channel || row.state != connection::ConnectionState::Ready || row.orphaned {
        return Err(nothing_here());
    }
    email::sender(&row)?;
    email::mailbox(&routing::recipient(db, t)?)?;
    let route = routing::check(db, t, None)?;
    let epoch: i64 = db.query_row(
        "SELECT coalesce(max(seq),0) FROM events WHERE workspace_id=? AND entity_id=?
         AND topic='connections' AND kind IN ('state','belongs','updated')",
        params![t.workspace_id, row.id],
        |r| r.get(0),
    )?;
    Ok(content_hash(&json!([route, t.external_thread, email::binding(&row), epoch])))
}

struct Slot {
    root: String,
    id: String,
    basis: String,
    generation: Option<String>,
}

impl Slot {
    fn version(&self) -> String {
        self.version_for(&self.id, self.generation.as_deref())
    }

    fn version_for(&self, id: &str, generation: Option<&str>) -> String {
        content_hash(&json!([id, self.basis, generation]))
    }

    fn name(&self) -> String {
        format!("{}{}", chausar_kernel::vault::MAIL_REPLY_PREFIX, self.id)
    }
}

fn digest(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn slot(c: &Ctx, db: &Db, t: &Thread, editor: &MailEditor) -> Result<Slot> {
    let account = binding(c, db, t)?;
    if !digest(&editor.login)
        || editor.thread_id != t.id
        || account != editor.mail_edit
        || t.state == ThreadState::Closed
    {
        return Err(assist::changed());
    }
    let (revision, block) = assist::review(db, t)?;
    if revision != editor.reply_revision
        || matches!(block, Some(assist::DraftBlock::NoContact | assist::DraftBlock::DeliveryPending))
    {
        return Err(assist::changed());
    }
    let person = person(db, &t.workspace_id, t.person_id.as_deref().ok_or_else(nothing_here)?)?;
    if person.asked_forgotten || person.opted_out_at.is_some() {
        return Err(nothing_here());
    }
    let root = content_hash(&json!([t.workspace_id, t.id, account, editor.login]));
    // Keep the original slot and its existing erasure triggers. A name is
    // private and editable, never a vault key or a route to another login.
    let id = match &editor.local_id {
        None => root.clone(),
        Some(local) if local.len() == 32 && local.bytes().all(|b| b.is_ascii_hexdigit()) => {
            format!("{root}:{local}")
        }
        _ => return Err(assist::changed()),
    };
    let generation = db
        .query_row(
            "SELECT version FROM inbox_mail_recovery WHERE id=? AND workspace_id=? AND thread_id=?",
            params![id, t.workspace_id, t.id],
            |r| r.get(0),
        )
        .optional()?;
    let mut q = db.prepare_cached(
        "SELECT id,state FROM inbox_outbox WHERE thread_id=? AND workspace_id=? ORDER BY id",
    )?;
    let outbox = q
        .query_map(params![t.id, t.workspace_id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let basis = content_hash(&json!([revision, outbox]));
    Ok(Slot { root, id, basis, generation })
}

fn read(c: &Ctx, editor: MailEditor) -> Result<MailRecovery> {
    c.read(|db| {
        let db = db.unchecked_transaction()?;
        let t = thread(&db, c.workspace()?, &editor.thread_id)?;
        let s = slot(c, &db, &t, &editor)?;
        let submitted_key = if let Some(key) = editor.check_key {
            if key.is_empty() || key.len() > 128 {
                return Err(assist::changed());
            }
            db.query_row(
                "SELECT key FROM inbox_outbox WHERE workspace_id=? AND thread_id=? AND key=?",
                params![t.workspace_id, t.id, key],
                |row| row.get(0),
            )
            .optional()?
        } else {
            None
        };
        let mut result = MailRecovery {
            local_id: editor.local_id,
            version: s.version(),
            submitted_key,
            reply: None,
            choices: vec![],
        };
        for LocalCopy { id, generation, updated_at, reply } in copies(c, &db, &t, &s)? {
            if submitted(&db, &t, &reply.key)? {
                continue;
            }
            let local_id = id.strip_prefix(&format!("{}:", s.root)).map(str::to_owned);
            let version = s.version_for(&id, Some(&generation));
            let preview = reply.text.chars().take(120).collect::<String>();
            result.choices.push(MailChoice {
                local_id: local_id.clone(),
                name: reply.name.clone(),
                version: version.clone(),
                updated_at,
                preview,
                files: reply.files.len(),
                has_cc: reply.cc.is_some(),
            });
            let selected = if editor.resume { result.reply.is_none() } else { id == s.id };
            if selected {
                result.local_id = local_id;
                result.version = version;
                result.reply = Some(reply);
            }
        }
        Ok(result)
    })
}

struct LocalCopy {
    id: String,
    generation: String,
    updated_at: Ms,
    reply: UnfinishedReply,
}

// Only the current login's live copies. Empty generations from discard
// participate in version checks, never in the list or the limit.
fn copies(c: &Ctx, db: &Db, t: &Thread, s: &Slot) -> Result<Vec<LocalCopy>> {
    let mut q = db.prepare_cached(
        "SELECT r.id,r.version,v.updated_at FROM inbox_mail_recovery r
         JOIN secrets v ON v.name=?1 || r.id
         WHERE r.workspace_id=?2 AND r.thread_id=?3 AND (r.id=?4 OR r.id GLOB ?5)
         ORDER BY v.updated_at DESC,r.version DESC",
    )?;
    let prefix = chausar_kernel::vault::MAIL_REPLY_PREFIX;
    let mut rows = q.query(params![prefix, t.workspace_id, t.id, s.root, format!("{}:*", s.root)])?;
    let mut items = vec![];
    while let Some(row) = rows.next()? {
        let id: String = row.get(0)?;
        let (secret, _) =
            c.k.vault().versioned_in(db, &format!("{prefix}{id}"))?.ok_or_else(assist::changed)?;
        let reply = serde_json::from_str(secret.expose()).map_err(|_| assist::changed())?;
        items.push(LocalCopy { id, generation: row.get(1)?, updated_at: row.get(2)?, reply });
    }
    Ok(items)
}

fn check_name(c: &Ctx, db: &Db, t: &Thread, s: &Slot, reply: &UnfinishedReply) -> Result<()> {
    if let Some(name) = &reply.name {
        let hidden = |ch: char| {
            ch.is_control()
                || matches!(ch, '\u{061c}'|'\u{200e}'|'\u{200f}'|'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
        };
        if name.is_empty() || name.trim() != name || name.chars().count() > 60 || name.chars().any(hidden) {
            return Err(Error::invalid("Choose a draft name of up to 60 characters."));
        }
        pairing::leave_out(name)?;
    } else if s.id != s.root {
        return Err(assist::changed());
    }
    // Body-only autosaves need not decrypt every sibling under the write lock.
    if let Some((previous, _)) = c.k.vault().versioned_in(db, &s.name())? {
        let before: UnfinishedReply =
            serde_json::from_str(previous.expose()).map_err(|_| assist::changed())?;
        if before.key == reply.key && serde_json::to_vec(&before)? != serde_json::to_vec(reply)? {
            return Err(assist::changed());
        }
        if before.name == reply.name {
            return Ok(());
        }
    }
    let items = copies(c, db, t, s)?;
    if s.id != s.root && items.iter().filter(|item| item.id != s.root && item.id != s.id).count() >= 20 {
        return Err(Error::invalid("Discard a local draft before creating another one."));
    }
    for LocalCopy { id, reply: other, .. } in items {
        if id != s.id {
            if other.key == reply.key {
                return Err(assist::changed());
            }
            if let (Some(a), Some(b)) = (&reply.name, other.name)
                && a.to_lowercase() == b.to_lowercase()
            {
                return Err(Error::conflict("Choose a different draft name for this conversation."));
            }
        }
    }
    Ok(())
}

fn submitted(db: &Db, t: &Thread, key: &str) -> Result<bool> {
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM inbox_outbox WHERE workspace_id=? AND key=?)",
        params![t.workspace_id, key],
        |r| r.get(0),
    )?)
}

fn validate(db: &Db, t: &Thread, editor: &MailEditor, reply: &UnfinishedReply) -> Result<()> {
    if reply.key.is_empty()
        || reply.key.len() > 128
        || reply.revision != editor.reply_revision
        || reply.files.len() > 10
        || reply.files.iter().any(|f| {
            f.id.is_empty()
                || f.name.is_empty()
                || f.version.unwrap_or_default() == 0
                || !digest(&f.sha256)
                || f.path.as_deref().is_none_or(str::is_empty)
        })
        || submitted(db, t, &reply.key)?
    {
        return Err(assist::changed());
    }
    pairing::leave_out(&reply.text)?;
    pairing::leave_out(reply.subject.as_deref().unwrap_or_default())?;
    if let Some(id) = &reply.source_draft {
        let m = message(db, &t.workspace_id, id)?;
        if m.thread_id != t.id || m.delivery != Some(OutboxState::Draft) {
            return Err(assist::changed());
        }
    }
    if let Some(parent) = &reply.parent {
        mail_output::Reply::read(db, t, parent)?;
    }
    if let Some(cc) = &reply.cc {
        let offer = send::cc::offer(db, t)?;
        if t.channel != "mail"
            || cc.source != offer.source
            || cc.updated != offer.mailbox_updated_at
            || cc.added.iter().any(|address| !offer.addresses.contains(address))
        {
            return Err(assist::changed());
        }
    }
    Ok(())
}

fn keep(c: &Ctx, i: KeepMailReply) -> Result<MailRecovery> {
    c.write(|tx| {
        let t = thread(tx, c.workspace()?, &i.editor.thread_id)?;
        let mut s = slot(c, tx, &t, &i.editor)?;
        if i.editor.resume || i.version != s.version() {
            return Err(assist::changed());
        }
        if let Some(reply) = &i.reply {
            let text = serde_json::to_string(reply)?;
            if text.len() > 256 * 1024 {
                return Err(Error::invalid(
                    "This reply is too long to save automatically. Save it as a draft.",
                ));
            }
            validate(tx, &t, &i.editor, reply)?;
            check_name(c, tx, &t, &s, reply)?;
            c.k.vault().put(tx, &s.name(), &Secret::new(text))?;
        } else {
            Vault::remove_named(tx, &s.name())?;
        }
        // Keep an empty generation on discard. A late first write from another
        // window must never become valid again after save followed by erase.
        s.generation = Some(new_id("edit"));
        let source = i.reply.as_ref().and_then(|r| r.source_draft.as_ref());
        tx.execute(
            "INSERT INTO inbox_mail_recovery(id,workspace_id,thread_id,connection_id,version,source_draft)
             VALUES(?,?,?,?,?,?) ON CONFLICT(id) DO UPDATE SET version=excluded.version,
             source_draft=excluded.source_draft",
            params![s.id, t.workspace_id, t.id, t.connection_id, s.generation, source],
        )?;
        Ok(MailRecovery {
            local_id: i.editor.local_id,
            choices: vec![],
            version: s.version(),
            submitted_key: None,
            reply: None,
        })
    })
}

// Called in the same transaction as inbox.draft (including inbox.send's draft).
// Nothing is consumed on a failed review or a rolled back message insert.
pub(super) fn consume(
    c: &Ctx,
    tx: &Tx,
    t: &Thread,
    input: &send::SendInput,
    expected: &MailRecoveryVersion,
) -> Result<()> {
    routing::check(tx, t, Some(input.route.as_deref().ok_or_else(assist::changed)?))?;
    if input.thread_id.as_deref() != Some(t.id.as_str()) {
        return Err(assist::changed());
    }
    let revision = input.reply_revision.as_deref().ok_or_else(assist::changed)?;
    let id = expected.check(c, tx, t, revision)?;
    tx.execute("DELETE FROM inbox_mail_recovery WHERE id=?", [id])?;
    Ok(())
}

// An attachment review is for this exact working copy. Never borrow files
// from the original slot, another named draft, or another login.
pub(super) fn check_mailbox_files(
    c: &Ctx,
    db: &Db,
    slot: &str,
    files: &[send::ExpectFile],
    letter: &mailbox_draft::MailboxLetter,
) -> Result<()> {
    let changed = outgoing::pinned::changed;
    let name = format!("{}{slot}", chausar_kernel::vault::MAIL_REPLY_PREFIX);
    let Some((secret, _)) = c.k.vault().versioned_in(db, &name)? else {
        return if files.is_empty() { Ok(()) } else { Err(changed()) };
    };
    let saved: UnfinishedReply = serde_json::from_str(secret.expose()).map_err(|_| changed())?;
    if saved.files != files {
        return Err(changed());
    }
    if !files.is_empty() {
        let copies = saved.cc.as_ref().map(|v| v.value.trim()).unwrap_or_default();
        let addresses = copies.split([',', ';']).map(str::trim).filter(|s| !s.is_empty());
        if saved.text != letter.text
            || addresses.ne(letter.cc.iter().map(String::as_str))
            || saved.parent.as_deref().is_some_and(|p| p != letter.parent)
            || saved.subject.as_deref().is_some_and(|s| s != letter.subject)
        {
            return Err(assist::changed());
        }
    }
    Ok(())
}

impl MailRecoveryVersion {
    // The mailbox may copy the reviewed words, but it never consumes a local draft.
    pub(super) fn check(&self, c: &Ctx, db: &Db, t: &Thread, revision: &str) -> Result<String> {
        let editor = MailEditor {
            thread_id: t.id.clone(),
            mail_edit: binding(c, db, t)?,
            reply_revision: revision.to_owned(),
            login: self.login.clone(),
            local_id: self.local_id.clone(),
            resume: false,
            check_key: None,
        };
        let s = slot(c, db, t, &editor)?;
        if s.version() != self.version {
            return Err(assist::changed());
        }
        Ok(s.id)
    }
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("inbox.mail_recovery", "Find an unfinished email reply").ui_only().owner_only(),
        |c: Ctx, i: MailEditor| async move { read(&c, i) },
    );
    s.ops.add(
        Op::write("inbox.keep_mail_reply", "Keep or discard an unfinished email reply")
            .ui_only()
            .owner_only(),
        |c: Ctx, i: KeepMailReply| async move { keep(&c, i) },
    );
}
