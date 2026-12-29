//! Only the owner's most recent attachment can supply the picture. The model
//! names a selection; the digest and the pixels always come from Chausar.
use super::{OP, ProfileProposal, source, stale};
use crate::{agent, only, run::Run, toolbox};
use chausar_files::{Store, kept, model::File};
use chausar_kernel::{Actor, Ctx, Error, Result, approval, policy, shown::Shown};
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits, imageops::FilterType};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::io::{Cursor, Read};

const MAX: u64 = 512 * 1024;

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct ProfilePictureSelection {
    file_id: String,
    version: u32,
}

fn missing() -> Error {
    Error::conflict(
        "The selected picture is unavailable or has changed. Attach it again and ask for a new proposal.",
    )
}

fn invalid() -> Error {
    Error::invalid(
        "Attach a readable PNG, JPEG or WebP picture up to 512 KB, 24 megapixels and 8,192 pixels per side.",
    )
}

/// A delivered image may still be ineligible for a profile change. Check the
/// same owner, latest unedited message and pinned file as a real proposal.
/// Delivery remains independent and an actual proposal checks again.
pub(crate) fn can_offer(c: &Ctx, file: &File) -> bool {
    let selection = ProfilePictureSelection { file_id: file.id.clone(), version: file.version };
    c.read(|db| {
        let run = source(c, db, c.workspace()?, false)?;
        selection.current(c, db, &run)
    })
    .is_ok_and(|current| current.sha256 == file.sha256)
}

impl ProfilePictureSelection {
    pub(super) fn current(&self, c: &Ctx, db: &Connection, run: &Run) -> Result<File> {
        let ws = c.workspace()?;
        let agent = agent::in_workspace(db, ws, &run.agent_id)?;
        if !only::within(run.tools.as_deref(), "files.read")
            || !toolbox::profile_allows(&agent.profile.tools, "files.read")
            || !policy::unrestricted_read(c, db, "files.read")?
        {
            return Err(missing());
        }
        let digest: String = db
            .query_row(
                "SELECT p.body->>'$.sha256' FROM messages m JOIN message_parts p ON p.message_id=m.id
             WHERE m.id=(SELECT ref FROM run_inputs WHERE run_id=?1 AND kind='message' AND turn IS NOT NULL
                         ORDER BY id DESC LIMIT 1)
               AND m.conversation_id=?2 AND m.workspace_id=?3 AND m.sender='owner'
               AND m.state='complete' AND m.edited_at IS NULL AND m.device_id IS NULL
               AND p.body->>'$.type'='file' AND p.body->>'$.excluded_at' IS NULL
               AND p.body->>'$.file_id'=?4 AND p.body->>'$.version'=?5 AND p.body->>'$.sha256' IS NOT NULL",
                params![run.id, run.conversation_id, ws, self.file_id, self.version],
                |r| r.get(0),
            )
            .optional()?
            .ok_or_else(missing)?;
        let f = Store::new(c.k.clone())
            .forwardable_revision(db, ws, &self.file_id, self.version, &digest)
            .ok()
            .flatten()
            .ok_or_else(missing)?;
        kept::allow_extraction(db, &f).map_err(|_| missing())?;
        if f.size == 0
            || f.size > MAX
            || !matches!(f.mime.as_str(), "image/png" | "image/jpeg" | "image/webp")
            || !crate::redact::safe_to_share(&f.name)
        {
            return Err(invalid());
        }
        Ok(f)
    }
}

pub(super) struct Picture {
    pub(super) file: File,
    pub(super) rgba: String,
}

impl Picture {
    pub(super) fn shown(&self) -> Shown {
        let mut row = Shown::new("Profile picture", &self.file.name);
        row.digest = Some(hex::encode(Sha256::digest(&self.rgba)));
        row
    }

    pub(super) fn check(&self, a: &approval::Approval) -> Result<()> {
        let row = self.shown();
        if !a
            .facts
            .shown
            .iter()
            .any(|s| !s.written && s.label == row.label && s.text == row.text && s.digest == row.digest)
        {
            return Err(stale());
        }
        Ok(())
    }
}

// Decode outside the writer lock. Recheck access and the source stamp under
// that lock before committing the already reviewed, metadata-free square.
pub(super) async fn prepare(c: &Ctx, i: &ProfileProposal) -> Result<Option<Picture>> {
    let Some(selection) = &i.changes.portrait else { return Ok(None) };
    let file = c.read(|db| {
        let run = source(c, db, c.workspace()?, true)?;
        selection.current(c, db, &run)
    })?;
    let store = Store::new(c.k.clone());
    chausar_files::blocking(move || {
        let path = store.attachment_path(&file.workspace_id, &file).map_err(|_| missing())?;
        let mut bytes = Vec::with_capacity(file.size as usize);
        std::fs::File::open(path)
            .and_then(|f| f.take(MAX + 1).read_to_end(&mut bytes))
            .map_err(|_| missing())?;
        if bytes.len() as u64 != file.size || hex::encode(Sha256::digest(&bytes)) != file.sha256 {
            return Err(missing());
        }
        let rgba = square(&bytes, &file.mime)?;
        Ok(Some(Picture { file, rgba }))
    })
    .await
}

fn square(bytes: &[u8], mime: &str) -> Result<String> {
    let format = image::guess_format(bytes).map_err(|_| invalid())?;
    if !matches!(format, ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::WebP)
        || format.to_mime_type() != mime
    {
        return Err(invalid());
    }
    let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
    let mut limits = Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(192 * 1024 * 1024);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(|_| invalid())?;
    let (w, h) = decoder.dimensions();
    if w == 0 || h == 0 || u64::from(w) * u64::from(h) > 24_000_000 {
        return Err(invalid());
    }
    let orientation = decoder.orientation().map_err(|_| invalid())?;
    let mut image = DynamicImage::from_decoder(decoder).map_err(|_| invalid())?;
    image.apply_orientation(orientation);
    let side = image.width().min(image.height());
    let crop = image.crop_imm((image.width() - side) / 2, (image.height() - side) / 2, side, side);
    let mut pixels = crop.resize_exact(96, 96, FilterType::Triangle).into_rgba8();
    for pixel in pixels.pixels_mut() {
        if pixel[3] == 0 {
            pixel.0 = [0; 4];
        }
    }
    let rgba = hex::encode(pixels.as_raw());
    agent::portrait::validate(&rgba)?;
    Ok(rgba)
}

// A pending review is scoped to its owner and exact bound. No source image,
// machine path or pixels are kept on the approval or in the chat transcript.
pub(in crate::agent) async fn preview(c: &Ctx, id: &str, request: &str, bound: &str) -> Result<String> {
    if c.actor != Actor::Owner || c.approval().is_some() {
        return Err(missing());
    }
    let ws = c.workspace()?;
    let a = c.read(|db| approval::get(db, request))?;
    if a.tool != OP
        || a.workspace_id != ws
        || a.state != approval::ApprovalState::Pending
        || a.expires_at <= c.k.now()
        || a.facts.bound.as_deref() != Some(bound)
        || a.facts.object_id.as_deref() != Some(id)
    {
        return Err(stale());
    }
    let i: ProfileProposal = chausar_kernel::op::parse(a.input.clone())?;
    if i.id != id {
        return Err(stale());
    }
    let author = c.k.ctx(a.actor.clone(), Some(ws));
    let picture = prepare(&author, &i).await?.ok_or_else(missing)?;
    picture.check(&a)?;
    // A slow image can finish decoding after a withdrawal or a file edit.
    c.read(|db| {
        let pending = approval::get(db, request)?;
        if pending.state != approval::ApprovalState::Pending
            || pending.facts.bound != a.facts.bound
            || pending.expires_at <= c.k.now()
        {
            return Err(stale());
        }
        let run = source(&author, db, ws, true)?;
        let file = i.changes.portrait.as_ref().ok_or_else(missing)?.current(&author, db, &run)?;
        let old = super::target(db, ws, id)?;
        let route = super::ai::Route::read(&author, db, &old, &i.patch(&old)).map_err(|_| stale())?;
        if a.facts.content.as_deref() != Some(super::revision(&old, &route, Some(&file)).as_str()) {
            return Err(stale());
        }
        Ok(picture.rgba)
    })
}
