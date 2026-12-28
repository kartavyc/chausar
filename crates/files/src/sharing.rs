//! Links to a file. A link is made by someone and is only as good as that someone: at every opening
//! the engine asks again whether they could read the file now (`http::may_still_read`). It shows the
//! version that was there when it was made. A link for somebody outside is sharing, so it waits for a
//! yes, and the owner can see every link that is open and end each.

use crate::blocking;
use crate::http::{self, Issued};
use crate::model::{File, FileState};
use crate::store::Store;
use chausar_kernel::{Actor, Code, Ctx, Dispatch, Effect, Error, Facts, MINUTE, Op, Result, Setup};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// How long somebody who is not the owner may have a link: for the app's own preview, not for passing on.
const THEIRS_MINUTES: u32 = 10;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct LinkIn {
    pub id: String,
    /// The version to show. The one that is current now unless this says otherwise.
    #[serde(default)]
    pub version: Option<u32>,
    /// How long the link works. Default 15. Somebody who is not the owner gets at most 10.
    #[serde(default)]
    pub minutes: Option<u32>,
    #[serde(default)]
    pub download: bool,
    /// Follow the newest version instead of the one that is here now. Only the owner may.
    #[serde(default)]
    pub latest: bool,
    /// For somebody outside Chausar, who will open it without signing in. This is sharing and waits
    /// for the owner's yes.
    #[serde(default)]
    pub outside: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct LinkOut {
    /// Relative to the engine's address.
    pub url: String,
    pub expires_at: i64,
    pub id: String,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct OpenLinks {}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct OpenLink {
    pub id: String,
    pub file_id: String,
    pub file: String,
    /// The version it shows; empty when it follows the newest.
    pub version: Option<u32>,
    pub by: String,
    pub made_at: i64,
    pub expires_at: i64,
    pub download: bool,
    pub outside: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct EndLink {
    pub id: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Ended {
    pub ended: bool,
}

fn store(c: &Ctx) -> Store {
    Store::new(c.k.clone())
}
fn only_owner() -> Error {
    Error::new(Code::Denied, "Only the owner can do this.")
}

fn open_file(s: &Store, ws: &str, id: &str) -> Result<File> {
    let f = s.find(ws, Some(id), None)?;
    if f.state != FileState::Live {
        return Err(Error::new(Code::NotFound, "That file is in the trash."));
    }
    Ok(f)
}

pub fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("files.link", "Make a short-lived link")
            .ui_only()
            .describe("A link to one file for whoever holds it, for a few minutes. It shows the version that is here now. It works only while the one who made it could still read the file.")
            .facts_in(|c: Ctx, v: Value| async move {
                let i: LinkIn = serde_json::from_value(v).unwrap_or(LinkIn {
                    id: String::new(),
                    version: None,
                    minutes: None,
                    download: false,
                    latest: false,
                    outside: false,
                });
                if !i.outside {
                    return Facts::default();
                }
                let (s, ws, id) = (store(&c), c.workspace().map(str::to_string).unwrap_or_default(), i.id.clone());
                let f = blocking(move || s.find(&ws, Some(&id), None)).await.ok();
                Facts {
                    effect: Some(Effect::Publish),
                    object_id: Some(i.id),
                    content: f.map(|f| f.sha256),
                    summary: Some("Let anyone who has the link read this file, without signing in.".into()),
                    ..Default::default()
                }
            }),
        |c: Ctx, i: LinkIn| async move {
            let owner = c.actor == Actor::Owner;
            if i.latest && !owner {
                return Err(Error::new(Code::Denied, "Only the owner can make a link that follows the newest version.")
                    .recovery("Make a link to the version that is here now."));
            }
            if i.latest && i.version.is_some() {
                return Err(Error::invalid("Choose a version, or follow the newest, not both."));
            }
            // Sharing outside is the owner's own yes. Nobody else has one to give.
            if i.outside && !owner {
                return Err(Error::new(Code::Denied, "Only the owner can share a file with somebody outside.")
                    .recovery("Ask the owner."));
            }
            let ws = c.workspace()?.to_string();
            let s = store(&c);
            let f = {
                let (s, ws, id) = (s.clone(), ws.clone(), i.id.clone());
                blocking(move || open_file(&s, &ws, &id)).await?
            };
            let version = if i.latest { None } else { Some(i.version.unwrap_or(f.version)) };
            {
                // The version must exist, or the link would open to nothing.
                let (s, ws, f) = (s.clone(), ws.clone(), f.clone());
                blocking(move || s.content_path(&ws, &f, version).map(|_| ())).await?;
            }
            let cap = if owner { 24 * 60 } else { THEIRS_MINUTES };
            let minutes = i64::from(i.minutes.unwrap_or(15).clamp(1, cap));
            let now = c.k.now();
            let expires = now + minutes * MINUTE;
            let links = http::links(&c.k)?;
            if !i.outside {
                let (made, url) = links.issue_for(&ws, &f.id, version, &c, http::LinkOptions { made_at: now, expires_at: expires, download: i.download, outside: false })?;
                return Ok(LinkOut { url, expires_at: expires, id: made.id });
            }
            let key = format!("link:{ws}:{}:{}", f.id, uuid::Uuid::new_v4().simple());
            let summary = format!("Let anyone who has the link read {}, for {minutes} minutes", f.name);
            let (issuer, file, download) = (c.clone(), f.id.clone(), i.download);
            let l = links.clone();
            let receipt = c
                .external("files.link", &key, &summary, json!({"file": f.id, "version": version, "minutes": minutes}), || async move {
                    match l.issue_for(&ws, &file, version, &issuer, http::LinkOptions { made_at: now, expires_at: expires, download, outside: true }) {
                        Ok((made, url)) => Dispatch::Confirmed(json!({"url": url, "expires_at": expires, "id": made.id})),
                        Err(error) => Dispatch::Rejected(error),
                    }
                })
                .await?;
            let out: LinkOut = serde_json::from_value(receipt.response.unwrap_or(Value::Null))
                .map_err(|_| Error::internal("The link was not made."))?;
            Ok(out)
        },
    );
    s.ops.add(
        Op::read("files.links", "See the links that are open")
            .ui_only()
            .describe("Every link to a file that is open now, who made it, and how long it works."),
        |c: Ctx, _: OpenLinks| async move {
            if c.actor != Actor::Owner {
                return Err(only_owner());
            }
            let ws = c.workspace()?.to_string();
            let s = store(&c);
            let open = http::links(&c.k)?.list(&ws, c.k.now());
            let out: Vec<OpenLink> = blocking(move || {
                Ok(open
                    .into_iter()
                    .map(|l: Issued| OpenLink {
                        file: s.get(&ws, &l.file_id).map(|f| f.path).unwrap_or_default(),
                        id: l.id,
                        file_id: l.file_id,
                        version: l.version,
                        by: l.by,
                        made_at: l.made_at,
                        expires_at: l.expires_at,
                        download: l.download,
                        outside: l.outside,
                    })
                    .collect())
            })
            .await?;
            Ok(out)
        },
    );
    s.ops.add(
        Op::write("files.link_end", "End a link")
            .ui_only()
            .describe("Stop one open link from working. Nothing else changes."),
        |c: Ctx, i: EndLink| async move {
            if c.actor != Actor::Owner {
                return Err(only_owner());
            }
            let ended = http::links(&c.k)?.end(c.workspace()?, &i.id);
            Ok(Ended { ended })
        },
    );
}
