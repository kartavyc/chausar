//! Only the reviewed bytes enter MIME. A receipt can find the original
//! selection again, but never stores a filename, path or attachment body.
use super::*;
use outgoing::pinned;
use send::ExpectFile;
use sha2::{Digest, Sha256};

#[derive(Serialize, Deserialize)]
pub(super) struct Proof {
    id: String,
    digest: String,
}

impl Proof {
    pub(super) fn new(pin: &ExpectFile) -> Self {
        Self { id: pin.id.clone(), digest: content_hash(&json!(pin)) }
    }

    async fn recover(&self, ctx: &Ctx, part: &MailboxAttachment) -> Option<ExpectFile> {
        let file = ctx.call("files.get", json!({"id":self.id})).await.ok()?;
        if file["workspace_id"] != ctx.workspace().ok()?
            || file["mime"] != part.mime
            || file["size"] != part.size
        {
            return None;
        }
        let pin: ExpectFile = serde_json::from_value(file).ok()?;
        if pin.id != self.id
            || pin.name != part.name
            || pin.sha256 != part.sha256
            || Self::new(&pin).digest != self.digest
        {
            return None;
        }
        ctx.read(|db| pinned::metadata(db, ctx.workspace()?, std::slice::from_ref(&pin))).ok()?;
        Some(pin)
    }
}

#[derive(Serialize, JsonSchema)]
pub(super) struct MailboxAttachment {
    name: String,
    mime: String,
    size: u64,
    #[serde(skip)]
    sha256: String,
    /// Missing if the original version is no longer available for sharing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pin: Option<ExpectFile>,
}

pub(super) fn decode(m: &mail_parser::Message<'_>) -> Result<Vec<MailboxAttachment>> {
    if m.attachments().len() > crate::attach::MOST_FILES {
        return Err(changed());
    }
    let mut total = 0;
    m.attachments()
        .map(|part| {
            let kind = part.content_type().ok_or_else(changed)?;
            let (bytes, problems) = part.decoded_checked();
            let size = bytes.len() as u64;
            total += size;
            if !problems.is_empty()
                || !part.content_disposition().is_some_and(|d| d.is_attachment())
                || size > 16 * 1024 * 1024
                || total > crate::attach::MOST
            {
                return Err(changed());
            }
            Ok(MailboxAttachment {
                name: part.attachment_name().ok_or_else(changed)?.into(),
                mime: format!("{}/{}", kind.ctype(), kind.subtype().ok_or_else(changed)?),
                size,
                sha256: hex::encode(Sha256::digest(&bytes)),
                pin: None,
            })
        })
        .collect()
}

pub(super) async fn recover(ctx: &Ctx, parts: &mut [MailboxAttachment], proofs: &[Proof]) -> Result<()> {
    if parts.len() != proofs.len() {
        return Err(changed());
    }
    for (part, proof) in parts.iter_mut().zip(proofs) {
        part.pin = proof.recover(ctx, part).await;
    }
    Ok(())
}

pub(super) fn same(parts: &[MailboxAttachment], pins: &[ExpectFile]) -> bool {
    parts.iter().map(|part| part.pin.as_ref()).eq(pins.iter().map(Some))
}

pub(super) struct Prepared {
    pub raw: Vec<u8>,
    pub id: String,
    pub hash: String,
}

impl MailboxDraftRequest {
    pub(super) fn check_files(&self, db: &chausar_kernel::rusqlite::Connection, ws: &str) -> Result<()> {
        if self.files.is_empty() {
            return Ok(());
        }
        let unsafe_name = |ch: char| matches!(ch, '/' | '\\' | '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
        if self.reply.is_none()
            || self.mail_recovery.is_none()
            || self.files.len() > crate::attach::MOST_FILES
            || self.files.iter().any(|pin| pin.version.is_none() || pin.name.chars().any(unsafe_name))
        {
            return Err(pinned::changed());
        }
        pinned::metadata(db, ws, &self.files)
    }

    pub(super) async fn prepare(&self, ctx: &Ctx, local: &Local, letter: &MailboxLetter) -> Result<Prepared> {
        let id = local
            .old
            .as_ref()
            .filter(|(_, old)| old.parent == local.original.message_id)
            .map(|(_, old)| old.message_id.clone())
            .unwrap_or_else(|| format!("<{}@chausar.local>", new_id("draft")));
        let parts = outgoing::Parts {
            text: letter.text.clone(),
            channel: "mail".into(),
            connection: Some(self.connection_id.clone()),
            subject: Some(letter.subject.clone()),
            reply: Some(local.original.clone()),
            template: None,
            attachments: vec![],
            files: self.files.iter().map(|pin| pin.id.clone()).collect(),
            expect: self.files.clone(),
        };
        let loaded = parts.load(ctx).await?;
        if loaded.listed.iter().any(|f| f.size > 16 * 1024 * 1024) {
            return Err(pinned::changed());
        }
        let mut mail = self.message(local, letter, &id)?;
        mail.attachments = loaded
            .files
            .into_iter()
            .map(|file| email::OutFile { name: file.name, mime: file.mime, base64: file.base64 })
            .collect();
        let raw = email::build(&self.from, None, &mail)?;
        drop(mail);
        let limit = if self.files.is_empty() { 900 * 1024 } else { crate::adapters::mail::drafts::MAX_DRAFT };
        if raw.len() > limit {
            return Err(changed());
        }
        let (back, decoded) = self.decode(&raw, &letter.parent, &id)?;
        if back != *letter
            || decoded.len() != self.files.len()
            || decoded.iter().zip(&self.files).zip(&loaded.listed).any(|((part, pin), file)| {
                part.name != pin.name
                    || part.sha256 != pin.sha256
                    || part.mime != file.mime
                    || part.size != file.size
            })
        {
            return Err(changed());
        }
        Ok(Prepared { raw, id, hash: loaded.hash })
    }
}
