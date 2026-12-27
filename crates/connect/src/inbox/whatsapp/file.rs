//! One current workspace file. The preview carries metadata, never the bytes.
use super::*;
use chausar_files::{Store, model::File};

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct WhatsAppFileRevision {
    id: String,
    version: u32,
    sha256: String,
    name: String,
    path: String,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct WhatsAppAttachment {
    revision: WhatsAppFileRevision,
    mime: String,
    size: u64,
}

fn changed() -> Error {
    outgoing::pinned::changed()
}

impl WhatsAppAttachment {
    pub(super) fn review(ctx: &Ctx, db: &Db, ws: &str, revision: WhatsAppFileRevision) -> Result<Self> {
        let f = revision.current(ctx, db, ws)?;
        if f.size == 0 || f.size > 16 * 1024 * 1024 {
            return Err(Error::invalid("Choose a WhatsApp attachment between 1 byte and 16 MB."));
        }
        if f.name.chars().any(|c| c.is_control() || matches!(c, '\u{061c}' | '\u{200e}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')) {
            return Err(Error::invalid("Rename this file before attaching it."));
        }
        Ok(Self { revision, mime: f.mime, size: f.size })
    }

    pub(super) fn check(&self, ctx: &Ctx, db: &Db, ws: &str) -> Result<()> {
        let f = self.revision.current(ctx, db, ws)?;
        if f.mime != self.mime || f.size != self.size {
            return Err(changed());
        }
        Ok(())
    }

    pub(super) async fn load(&self, ctx: &Ctx) -> Result<send::OutFile> {
        let r = &self.revision;
        // A numbered files.read verifies the blob's digest. Use these exact bytes
        // for dispatch, then verify that this revision is still current and shareable.
        let v = ctx
            .call("files.read", json!({"id":r.id,"version":r.version,"encoding":"base64"}))
            .await
            .map_err(|_| changed())?;
        let f = &v["file"];
        if f["id"] != r.id
            || f["workspace_id"] != ctx.workspace()?
            || f["version"] != r.version
            || f["sha256"] != r.sha256
            || f["name"] != r.name
            || f["path"] != r.path
            || f["mime"] != self.mime
            || f["size"] != self.size
        {
            return Err(changed());
        }
        Ok(send::OutFile {
            name: r.name.clone(),
            mime: self.mime.clone(),
            base64: v["base64"].as_str().filter(|s| !s.is_empty()).ok_or_else(changed)?.to_owned(),
        })
    }

    pub(super) fn listed(&self) -> Attachment {
        Attachment {
            name: self.revision.name.clone(),
            mime: self.mime.clone(),
            size: self.size,
            reference: None,
        }
    }
}

impl WhatsAppFileRevision {
    fn current(&self, ctx: &Ctx, db: &Db, ws: &str) -> Result<File> {
        if ctx.k.ops().get("files.read").is_none() {
            return Err(changed());
        }
        Store::new(ctx.k.clone())
            .forwardable_revision(db, ws, &self.id, self.version, &self.sha256)
            .ok()
            .flatten()
            .filter(|f| f.name == self.name && f.path == self.path)
            .ok_or_else(changed)
    }
}
