//! An owner selects one MIME section from the original mailbox. The thread itself stays local.

use super::{
    organize::Source,
    structure::{Item, Leaf, Part, Row},
    *,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use chausar_kernel::{Actor, Ctx, Op, Setup};
use serde::Serialize;
use std::{future::Future, time::Duration};

mod formatted;

const DECODED_LIMIT: usize = 4 * 1024 * 1024;
const WIRE_LIMIT: usize = 6 * 1024 * 1024;
const METADATA_LIMIT: usize = 512 * 1024;
const MAX_FILES: usize = 200;
const MESSAGE_ID: &str = "HEADER.FIELDS (MESSAGE-ID)";

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct AttachmentMessage {
    thread_id: String,
    message_id: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct AttachmentDownload {
    thread_id: String,
    message_id: String,
    section: String,
    reference: String,
    /// Also render this one-based PDF page in the sandbox. Never open a PDF URL.
    #[serde(default)]
    pdf_page: Option<u32>,
}

#[derive(Serialize, JsonSchema)]
struct MailAttachment {
    section: String,
    reference: String,
    name: String,
    available: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pdf_preview: Option<bool>,
    wire_bytes: Option<u64>,
}

#[derive(Serialize, JsonSchema)]
struct DownloadedMailAttachment {
    section: String,
    reference: String,
    name: String,
    base64: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pdf_preview: Option<MailPdfPage>,
}

#[derive(Serialize, JsonSchema)]
struct MailPdfPage {
    page: u32,
    pages: u32,
    png: String,
}

pub(crate) fn register(s: &mut Setup) {
    s.ops.add(
        Op::new(Effect::Fetch, "inbox.formatted_mail", "Read formatted email from the original mailbox")
            .ui_only()
            .owner_only(),
        |ctx: Ctx, i: AttachmentMessage| async move { bounded(&ctx, formatted::read(&ctx, i)).await },
    );
    s.ops.add(
        Op::new(Effect::Fetch, "inbox.mail_attachments", "Find attachments in the original email")
            .ui_only()
            .owner_only(),
        |ctx: Ctx, i: AttachmentMessage| async move { bounded(&ctx, list(&ctx, i)).await },
    );
    s.ops.add(
        Op::new(Effect::Fetch, "inbox.download_mail_attachment", "Download one mail attachment")
            .ui_only()
            .owner_only(),
        |ctx: Ctx, i: AttachmentDownload| async move { bounded(&ctx, download(&ctx, i)).await },
    );
}

fn stale() -> Error {
    Error::conflict("The original email or attachment could not be verified.")
        .recovery("Check the original mailbox and look up the attachments again.")
}

async fn bounded<T>(ctx: &Ctx, task: impl Future<Output = Result<T>>) -> Result<T> {
    let stopping = ctx.k.stopping();
    tokio::select! {
        biased;
        _ = ctx.cancel.cancelled() => Err(Error::new(Code::Cancelled, "Stopped.")),
        _ = stopping.cancelled() => Err(Error::new(Code::Cancelled, "Stopped.")),
        result = tokio::time::timeout(Duration::from_secs(45), task) => {
            result.map_err(|_| Error::new(Code::Timeout, "The mail attachment request took too long."))?
        }
    }
}

struct Target<'a> {
    conn: Conn,
    source: Source,
    request: &'a AttachmentMessage,
    require_attachment: bool,
    cfg: Cfg,
    credential_revision: String,
}

impl<'a> Target<'a> {
    fn load(ctx: &Ctx, request: &'a AttachmentMessage) -> Result<Self> {
        Self::for_message(ctx, request, true)
    }

    fn for_message(ctx: &Ctx, request: &'a AttachmentMessage, require_attachment: bool) -> Result<Self> {
        if !matches!(ctx.actor, Actor::Owner) {
            return Err(Error::new(Code::Denied, "Only the owner can download mail attachments."));
        }
        let (row, source, revision) = ctx.read(|db| {
            let (row, source) = original(db, ctx.workspace()?, request, require_attachment)?;
            let revision = credential_revision(ctx, db, &row.id)?;
            Ok((row, source, revision))
        })?;
        let conn = crate::poll::hub(ctx)?.conn(ctx, row)?;
        let cfg = cfg(&conn)?;
        Ok(Self { conn, source, request, require_attachment, cfg, credential_revision: revision })
    }

    fn recheck(&self) -> Result<()> {
        let ctx = &self.conn.ctx;
        ctx.read(|db| {
            let (now, source) = original(db, ctx.workspace()?, self.request, self.require_attachment)?;
            if now.state != self.conn.row.state
                || now.updated_at != self.conn.row.updated_at
                || now.config != self.conn.row.config
                || references::reference(&now, &source) != references::reference(&self.conn.row, &self.source)
                || credential_revision(ctx, db, &now.id)? != self.credential_revision
            {
                return Err(stale());
            }
            Ok(())
        })
    }

    async fn inspect(&self) -> Result<(Imap, Part)> {
        self.recheck()?;
        let k = &self.cfg;
        let mut m = Imap::connect(&k.imap.0, k.imap.1, k.plain, &k.user, &k.pass).await?;
        self.recheck()?;
        let tree = inspect(&mut m, &self.source).await?;
        self.recheck()?;
        Ok((m, tree))
    }

    fn offer(&self, part: &Leaf) -> MailAttachment {
        let metadata = part.metadata();
        let name = file_name(&metadata.name);
        let reference = crate::content_hash(&json!([
            self.conn.row.workspace_id,
            self.request.thread_id,
            references::reference(&self.conn.row, &self.source),
            self.conn.row.updated_at,
            self.credential_revision,
            part.path,
            part.mime,
            part.encoding,
            part.size,
            name,
        ]));
        let available = part_limit(part).is_some();
        let preview =
            available && part.mime == "application/pdf" && chausar_files::preview::mail_pdf_available();
        MailAttachment {
            section: part.path.clone(),
            reference,
            name,
            available,
            wire_bytes: part.size,
            pdf_preview: preview.then_some(true),
        }
    }
}

pub(super) fn credential_revision(
    ctx: &Ctx,
    db: &chausar_kernel::rusqlite::Connection,
    id: &str,
) -> Result<String> {
    let key = crate::connection::secret_name(id, "password");
    ctx.k.vault().versioned_in(db, &key)?.map(|(_, revision)| revision).ok_or_else(|| {
        Error::new(Code::AuthRequired, "The mail account is missing its app password.")
            .recovery("Open Connections and repair this connection.")
    })
}

fn original(
    db: &chausar_kernel::rusqlite::Connection,
    ws: &str,
    request: &AttachmentMessage,
    require_attachment: bool,
) -> Result<(crate::connection::Connection, Source)> {
    let thread = crate::inbox::thread(db, ws, &request.thread_id).map_err(|_| stale())?;
    let msg = crate::inbox::message(db, ws, &request.message_id).map_err(|_| stale())?;
    let id = thread.connection_id.as_deref().ok_or_else(stale)?;
    let row = crate::connection::get(db, ws, id).map_err(|_| stale())?;
    // Only a polled message has an original login witness. Never use a replacement account
    // or resolve through a MOVE receipt: the chosen part belongs to these original coordinates.
    if msg.thread_id != thread.id
        || (require_attachment && msg.attachments.is_empty())
        || msg.meta["approval_mailbox"].as_str().is_none()
        || msg.meta["approval_mailbox"].as_str() != crate::inbox::direct_email::mailbox_hash(&row).as_deref()
    {
        return Err(stale());
    }
    let source = organize::source(db, ws, &row, &msg.id).map_err(|_| stale())?;
    Ok((row, source))
}

async fn inspect(m: &mut Imap, source: &Source) -> Result<Part> {
    let mailbox = source.folder.as_deref().unwrap_or("INBOX");
    let (lines, completion) = inbound::control(m, &format!("EXAMINE {}", quote(mailbox))).await?;
    if folders::examined(&lines, &completion, "UIDVALIDITY").ok() != Some(source.validity) {
        return Err(stale());
    }
    let want = format!("UID FLAGS BODY.PEEK[{MESSAGE_ID}]<0.8193> BODYSTRUCTURE");
    let row = inbound::fetch_one(m, source.uid, &want, METADATA_LIMIT).await?;
    verified_tree(&row, source)
}

fn verified_tree(row: &Row, source: &Source) -> Result<Part> {
    readable(row)?;
    let Some(Item::Text(header)) = row.partial_from_start(&format!("BODY[{MESSAGE_ID}]")) else {
        return Err(stale());
    };
    let header = std::str::from_utf8(header).map_err(|_| stale())?;
    let (name, value) = header.trim_end_matches(['\r', '\n']).split_once(':').ok_or_else(stale)?;
    if header.len() > 8192 || !name.eq_ignore_ascii_case("Message-ID") || value.trim() != source.item.rfc {
        return Err(stale());
    }
    let tree = Part::read(row.exact("BODYSTRUCTURE").ok_or_else(stale)?);
    if tree.doubtful() {
        return Err(stale());
    }
    Ok(tree)
}

fn readable(row: &Row) -> Result<()> {
    let Some(Item::List(flags)) = row.exact("FLAGS") else { return Err(stale()) };
    if !flags.iter().all(|f| {
        matches!(f, Item::Atom(flag)
        if !flag.eq_ignore_ascii_case("\\Deleted") && !flag.eq_ignore_ascii_case("\\Draft"))
    }) {
        return Err(stale());
    }
    Ok(())
}

async fn list(ctx: &Ctx, request: AttachmentMessage) -> Result<Vec<MailAttachment>> {
    let target = Target::load(ctx, &request)?;
    let (_m, tree) = target.inspect().await?;
    Ok(tree.attachment_leaves().into_iter().take(MAX_FILES).map(|part| target.offer(part)).collect())
}

async fn download(ctx: &Ctx, pick: AttachmentDownload) -> Result<DownloadedMailAttachment> {
    if pick.reference.len() != 64 || !pick.reference.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(stale());
    }
    let request = AttachmentMessage { thread_id: pick.thread_id, message_id: pick.message_id };
    let target = Target::load(ctx, &request)?;
    let (mut m, tree) = target.inspect().await?;
    let part = tree
        .attachment_leaves()
        .into_iter()
        .take(MAX_FILES)
        .find(|p| p.path == pick.section)
        .ok_or_else(stale)?;
    let offered = target.offer(part);
    if offered.reference != pick.reference {
        return Err(stale());
    }
    if pick.pdf_page.is_some_and(|page| page == 0 || offered.pdf_preview != Some(true)) {
        return Err(stale());
    }
    let bytes = read_part(&mut m, target.source.uid, part).await?;
    drop(m);
    target.recheck()?;
    let pdf_preview = if let Some(page) = pick.pdf_page {
        let (pages, png) = chausar_files::preview::mail_page(&bytes, page).await.ok_or_else(|| {
            Error::unavailable("This PDF page could not be previewed. Try downloading the attachment.")
        })?;
        target.recheck()?;
        Some(MailPdfPage { page, pages, png })
    } else {
        None
    };
    Ok(DownloadedMailAttachment {
        section: offered.section,
        reference: offered.reference,
        name: offered.name,
        base64: STANDARD.encode(bytes),
        pdf_preview,
    })
}

fn part_limit(part: &Leaf) -> Option<(usize, mail_parser::Encoding)> {
    use mail_parser::Encoding;
    let (cap, encoding) = match part.encoding.as_str() {
        "7bit" | "8bit" | "binary" => (DECODED_LIMIT, Encoding::None),
        "base64" => (WIRE_LIMIT, Encoding::Base64),
        "quoted-printable" => (WIRE_LIMIT, Encoding::QuotedPrintable),
        _ => return None,
    };
    let size = usize::try_from(part.size?).ok()?;
    (size <= cap).then_some((size, encoding))
}

async fn read_part(m: &mut Imap, uid: u32, part: &Leaf) -> Result<Vec<u8>> {
    fetch_part(m, uid, part, None).await
}

// A formatted view combines multiple sections. Bind each response to the same MIME tree and
// original Message-ID, including the Content-ID mapping, before using its bytes.
async fn fetch_part(
    m: &mut Imap,
    uid: u32,
    part: &Leaf,
    expected: Option<(&Source, &Part)>,
) -> Result<Vec<u8>> {
    let unavailable =
        || Error::invalid("This mail attachment exceeds the download limit or cannot be decoded.");
    let (size, encoding) = part_limit(part).ok_or_else(unavailable)?;
    let mut want = format!("UID FLAGS BODY.PEEK[{}]<0.{}>", part.path, size + 1);
    let overhead = if expected.is_some() {
        want.push_str(&format!(" BODY.PEEK[{MESSAGE_ID}]<0.8193> BODYSTRUCTURE"));
        METADATA_LIMIT
    } else {
        4096
    };
    let row = inbound::fetch_one(m, uid, &want, size + 1 + overhead).await?;
    if let Some((source, tree)) = expected {
        if &verified_tree(&row, source)? != tree {
            return Err(stale());
        }
    } else {
        readable(&row)?;
    }
    let Some(Item::Text(bytes)) = row.partial_from_start(&format!("BODY[{}]", part.path)) else {
        return Err(stale());
    };
    if bytes.len() != size {
        return Err(stale());
    }
    let (decoded, broken) = encoding.decode_checked(bytes);
    if broken || decoded.len() > DECODED_LIMIT {
        return Err(unavailable());
    }
    Ok(decoded.into_owned())
}

fn file_name(name: &str) -> String {
    let sanitized: String = name
        .chars()
        .take(180)
        .map(|c| {
            if c.is_control()
                || matches!(c, '/' | '\\' | ':' | '"' | '<' | '>' | '|' | '*' | '?'
            | '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
            {
                '_'
            } else {
                c
            }
        })
        .collect();
    let name = sanitized.trim_matches(|c: char| c.is_whitespace() || c == '.');
    let base = name.split('.').next().unwrap_or_default().trim_end().to_ascii_uppercase();
    if name.is_empty() {
        "attachment".into()
    } else if matches!(base.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || ["COM", "LPT"].iter().any(|prefix| {
            base.strip_prefix(prefix).is_some_and(|n| {
                matches!(n, "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³")
            })
        })
    {
        format!("_{name}")
    } else {
        name.into()
    }
}

#[cfg(test)]
mod tests;
