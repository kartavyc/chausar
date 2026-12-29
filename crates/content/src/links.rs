//! Library items open through the same short-lived links as workspace files (`/files/{id}`, safety
//! finding 45): no second route. This module only says which bytes an id is; who may still read
//! them, who made the link, its expiry and its version are checked by the files module, the same
//! for every source.

use crate::assets::{self, AssetState};
use crate::store;
use chausar_files::http::{self, Served, Source};
use chausar_kernel::{Actor, Code, Ctx, Error, Kernel, MINUTE, Op, Result, Setup};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Anyone but the owner gets links of at most this many minutes, as for files.
const THEIRS_MINUTES: u32 = 10;

/// A library item has one version: what it is never changes. Its links carry 1.
const VERSION: u32 = 1;

/// Shown in the window; everything else is given as a download, so nothing from the library runs
/// as a page of ours. The files route adds a sandbox and `nosniff` to both.
const SHOWN: &[&str] = &[
    "image/png",
    "image/jpeg",
    "image/webp",
    "image/gif",
    "video/mp4",
    "video/webm",
    "audio/mpeg",
    "audio/mp4",
    "audio/wav",
    "audio/webm",
    "application/pdf",
];

pub struct Assets;
impl Source for Assets {
    fn prefix(&self) -> &'static str {
        "ast_"
    }
    fn open(&self, k: &Kernel, ws: &str, id: &str, version: Option<u32>) -> Result<Served> {
        if version.is_some_and(|v| v != VERSION) {
            return Err(http::no_such_file());
        }
        let a = k.db().read(|c| assets::get(c, ws, id))?;
        let shown = SHOWN.contains(&a.mime.as_str());
        Ok(Served {
            workspace_id: ws.to_string(),
            live: a.state == AssetState::Active,
            path: store::blob_path(k, &a.sha256)?,
            mime: if shown { a.mime } else { "application/octet-stream".into() },
            name: a.name,
            attachment: !shown,
        })
    }
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct AssetLinkIn {
    pub id: String,
    /// How long it works; 15 by default. At most 10 for anyone but the owner.
    pub minutes: Option<u32>,
    /// Save it rather than show it.
    #[serde(default)]
    pub download: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct AssetLink {
    /// Relative to the engine's address.
    pub url: String,
    pub expires_at: i64,
    pub id: String,
}

pub fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("content.asset_link", "Open a library item")
            .ui_only()
            .describe("A link to one library item for a few minutes, to see it whole or play it. It works only while the one who made it could still read it, and only in this workspace."),
        |c: Ctx, i: AssetLinkIn| async move {
            let ws = c.workspace()?.to_string();
            // It must be there now; the link checks again at every opening.
            let a = c.read(|db| assets::get(db, &ws, &i.id))?;
            if a.state != AssetState::Active {
                return Err(Error::new(Code::NotFound, "That item is put away.")
                    .recovery("Bring it back to the library first."));
            }
            let cap = if c.actor == Actor::Owner { 24 * 60 } else { THEIRS_MINUTES };
            let minutes = i64::from(i.minutes.unwrap_or(15).clamp(1, cap));
            let now = c.k.now();
            let expires = now + minutes * MINUTE;
            let (made, url) = http::links(&c.k)?.issue_for(
                &ws,
                &a.id,
                Some(VERSION),
                &c,
                http::LinkOptions { made_at: now, expires_at: expires, download: i.download, outside: false },
            )?;
            Ok(AssetLink { url, expires_at: expires, id: made.id })
        },
    );
}

/// Offers library items to the files route. Called when the engine starts, after every module
/// has said what it provides.
pub fn offer(k: &Kernel) {
    if let Some(s) = k.ext::<http::Sources>() {
        s.add(std::sync::Arc::new(Assets));
    }
}
