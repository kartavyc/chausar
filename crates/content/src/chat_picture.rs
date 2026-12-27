//! A chat picture is a specific version. Copying it to the workspace library is
//! deliberate, local and independent of later editing, generation or publication.
use crate::assets::{self, AssetKind, AssetMeta, AssetState, Imported, NewAsset};
use crate::{media, pin, store};
use chausar_files::Store;
use chausar_kernel::{
    Actor, Code, Ctx, Error, Facts, Op, Result, Setup, kernel::SharedWorkspace, rusqlite::Connection,
};
use schemars::JsonSchema;
use serde::Deserialize;

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct PictureCopy {
    file_id: String,
    version: u32,
    sha256: String,
    /// The workspace and audience displayed in the library confirmation.
    library_workspace_id: String,
    shared: bool,
}

fn unavailable() -> Error {
    Error::conflict("This picture version cannot be copied. Check the file and its sharing restrictions.")
}

impl PictureCopy {
    fn check(&self, c: &Ctx, db: &Connection) -> Result<String> {
        let ws = c.workspace()?;
        let shared = c.k.ext::<SharedWorkspace>().map_or(Ok(false), |f| (f.0)(db, ws, c.k.now()))?;
        if self.library_workspace_id != ws || self.shared != shared {
            return Err(Error::conflict(
                "Workspace access changed. Open the picture again to review who can see it.",
            ));
        }
        chausar_files::store::copyable_revision(db, ws, &self.file_id, self.version, &self.sha256)?
            .ok_or_else(unavailable)
    }
}

fn copy(c: Ctx, i: PictureCopy) -> Result<Imported> {
    if c.actor != Actor::Owner {
        return Err(Error::new(Code::Denied, "Only the owner can copy a chat picture to Content."));
    }
    let ws = c.workspace()?;
    let files = Store::new(c.k.clone());
    let f = files.find(ws, Some(&i.file_id), None)?;
    let path = c.read(|db| i.check(&c, db))?;
    let bytes = files.read_bytes(ws, &f, Some(i.version), 32 * 1024 * 1024)?;
    if store::sha256(&bytes) != i.sha256 {
        return Err(unavailable());
    }
    let bad = || Error::invalid("Choose a PNG, JPEG or WebP picture up to 40 megapixels.");
    let mime = assets::guess_mime("", &bytes);
    if !matches!(mime.as_str(), "image/jpeg" | "image/png" | "image/webp") {
        return Err(bad());
    }
    let (w, h) = image::ImageReader::new(std::io::Cursor::new(&bytes))
        .with_guessed_format()
        .map_err(|_| bad())?
        .into_dimensions()
        .map_err(|_| bad())?;
    if u64::from(w) * u64::from(h) > 40_000_000 {
        return Err(bad());
    }
    let facts = media::image_facts(&c.k, &bytes)?;
    if c.cancel.is_cancelled() {
        return Err(unavailable());
    }
    let hash = store::put(&c.k, &bytes)?;
    if store::sha256(&store::get(&c.k, &hash)?) != i.sha256 {
        return Err(unavailable());
    }
    let picture = NewAsset {
        name: path.rsplit('/').next().unwrap_or(&path).to_string(),
        file_id: Some(i.file_id.clone()),
        mime,
        width: Some(facts.width.into()),
        height: Some(facts.height.into()),
        meta: AssetMeta {
            analysed: true,
            thumb: Some(facts.thumb),
            phash: Some(facts.phash),
            ..Default::default()
        },
        ..Default::default()
    };
    c.write(|tx| {
        // A file can be withheld, trashed, or shared with more people during decoding.
        i.check(&c, tx)?;
        let (asset, duplicate) = assets::record(tx, ws, &hash, bytes.len() as i64, picture)?;
        // Identical bytes already in the library retain their rights and history.
        if asset.state != AssetState::Active || asset.kind != AssetKind::Image {
            return Err(Error::conflict(
                "This file already exists in Content. Check the original asset and restore it if archived.",
            ));
        }
        Ok(Imported { asset, duplicate })
    })
}

pub fn register(s: &mut Setup) {
    s.ops.add(
        Op::write("content.picture_copy", "Copy an exact picture version to Content")
            .ui_only()
            .facts(|v| Facts { content: Some(pin::digest(&[v.to_string()])), ..Facts::default() }),
        |c: Ctx, i: PictureCopy| async move { chausar_files::blocking(move || copy(c, i)).await },
    );
}
