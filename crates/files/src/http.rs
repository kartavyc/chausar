//! Upload and download over HTTP, with a bearer token or a short-lived signed link.
//!
//! - `GET /files/{id}?ws=&v=&download=1` with `Authorization: Bearer`, or with `exp` and `sig` from
//!   `files.link`. Byte ranges work, so videos seek.
//! - `POST /files?ws=&path=` with a bearer token and the raw bytes as the body, or a multipart form
//!   whose `file` fields land in the folder `path`. Team attachments supply `expected_access`,
//!   the workspace access revision from their review.

use crate::model::FileState;
use crate::store::{Store, WriteOpts};
use axum::Router;
use axum::body::Body;
use axum::extract::{Path, Query, Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use chausar_kernel::{Actor, Code, Ctx, Error, Kernel, Ms, Result};
use chausar_server::{ApiError, Gate, Routes, devices::DeviceGate};
use futures::StreamExt;
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::io::Write;
use std::sync::{Arc, Mutex};
use tower::ServiceExt;

mod download_access;
use download_access::DownloadAccess;
mod result_revision;
pub use result_revision::{ResultRevision, check_result_reader};

/// A link that was made and is still open. It remembers who made it: at every opening the person,
/// device, agent or workflow is asked again whether they could read this file now.
#[derive(Debug, Clone, Serialize)]
pub struct Issued {
    pub id: String,
    pub workspace_id: String,
    pub file_id: String,
    /// The version it shows. `None` only for a link the owner made to follow the newest one.
    pub version: Option<u32>,
    #[serde(skip)]
    pub who: Actor,
    #[serde(skip)]
    device: Option<String>,
    #[serde(skip)]
    result: Option<ResultRevision>,
    pub by: String,
    pub made_at: Ms,
    pub expires_at: Ms,
    pub download: bool,
    /// Made for somebody outside, which is sharing and went through a yes.
    pub outside: bool,
}

/// Signs links with a key that lives only in this process: links die with the engine. Every link
/// that is open is listed here, so the owner can see them all and end any.
pub struct Links {
    key: [u8; 32],
    open: Mutex<BTreeMap<String, Issued>>,
}
impl Default for Links {
    fn default() -> Self {
        let mut key = [0u8; 32];
        key[..16].copy_from_slice(uuid::Uuid::new_v4().as_bytes());
        key[16..].copy_from_slice(uuid::Uuid::new_v4().as_bytes());
        Links { key, open: Mutex::new(BTreeMap::new()) }
    }
}
/// Lifetime and visibility of one file link, captured when access is granted.
pub struct LinkOptions {
    pub made_at: Ms,
    pub expires_at: Ms,
    pub download: bool,
    pub outside: bool,
}

impl Links {
    fn sign(&self, i: &Issued) -> String {
        hex::encode(hmac(
            &self.key,
            format!(
                "{}\n{}\n{}\n{}\n{}",
                i.id,
                i.workspace_id,
                i.file_id,
                i.version.map_or(String::new(), |v| v.to_string()),
                i.expires_at
            )
            .as_bytes(),
        ))
    }
    /// Makes a link for `who`, to the version given (`None` follows the newest).
    pub fn issue(
        &self,
        ws: &str,
        file: &str,
        version: Option<u32>,
        who: &Actor,
        options: LinkOptions,
    ) -> (Issued, String) {
        self.issue_with_device(ws, file, version, (who, None), options, None)
    }

    pub(crate) fn issue_for(
        &self,
        ws: &str,
        file: &str,
        version: Option<u32>,
        issuer: &Ctx,
        options: LinkOptions,
    ) -> Result<(Issued, String)> {
        let device = issuer.authenticated_device();
        if issuer.actor == Actor::Owner && issuer.is_paired() && device.is_none() {
            return Err(no_such_file());
        }
        Ok(self.issue_with_device(ws, file, version, (&issuer.actor, device), options, None))
    }

    pub(crate) fn issue_result(&self, issuer: &Ctx, result: ResultRevision) -> Result<String> {
        let ws = issuer.workspace()?;
        let now = issuer.k.now();
        let options = LinkOptions {
            made_at: now,
            expires_at: now + 10 * chausar_kernel::MINUTE,
            download: false,
            outside: false,
        };
        let file = result.file.clone();
        let version = Some(result.version);
        let reader = (&issuer.actor, result_revision::device(issuer));
        Ok(self.issue_with_device(ws, &file, version, reader, options, Some(result)).1)
    }

    fn issue_with_device(
        &self,
        ws: &str,
        file: &str,
        version: Option<u32>,
        reader: (&Actor, Option<&str>),
        options: LinkOptions,
        result: Option<ResultRevision>,
    ) -> (Issued, String) {
        let (who, device) = reader;
        let LinkOptions { made_at: now, expires_at, download, outside } = options;
        let i = Issued {
            id: format!("lnk_{}", uuid::Uuid::new_v4().simple()),
            workspace_id: ws.into(),
            file_id: file.into(),
            version,
            who: who.clone(),
            device: device.map(str::to_owned),
            result,
            by: who.to_string(),
            made_at: now,
            expires_at,
            download,
            outside,
        };
        let v = version.map_or(String::new(), |v| format!("&v={v}"));
        let mut url =
            format!("/files/{file}?ws={ws}&link={}{v}&exp={expires_at}&sig={}", i.id, self.sign(&i));
        if download {
            url.push_str("&download=1");
        }
        let mut open = self.open.lock().unwrap_or_else(|e| e.into_inner());
        open.retain(|_, l| l.expires_at > now);
        open.insert(i.id.clone(), i.clone());
        (i, url)
    }
    /// The links that are open now, newest first.
    pub fn list(&self, ws: &str, now: Ms) -> Vec<Issued> {
        let open = self.open.lock().unwrap_or_else(|e| e.into_inner());
        let mut v: Vec<Issued> = open
            .values()
            .filter(|l| l.workspace_id == ws && l.expires_at > now && l.result.is_none())
            .cloned()
            .collect();
        v.sort_by_key(|l| std::cmp::Reverse(l.made_at));
        v
    }
    /// Ends one link. Whether it was open.
    pub fn end(&self, ws: &str, id: &str) -> bool {
        let mut open = self.open.lock().unwrap_or_else(|e| e.into_inner());
        if open.get(id).is_some_and(|l| l.workspace_id == ws) { open.remove(id).is_some() } else { false }
    }
    fn still_open(&self, i: &Issued, now: Ms) -> bool {
        i.expires_at > now && self.open.lock().unwrap_or_else(|e| e.into_inner()).contains_key(&i.id)
    }
    /// The link, if this is one this process made, signed as shown, not ended and not out of time.
    fn find(&self, ws: &str, file: &str, link: &str, sig: &str, now: Ms) -> Option<Issued> {
        let i = self.open.lock().unwrap_or_else(|e| e.into_inner()).get(link)?.clone();
        let want = self.sign(&i);
        let same =
            want.len() == sig.len() && want.bytes().zip(sig.bytes()).fold(0u8, |a, (x, y)| a | (x ^ y)) == 0;
        (same && i.workspace_id == ws && i.file_id == file && i.expires_at > now).then_some(i)
    }
}

/// What a source found for an id: where its bytes are, and the two things the link check needs
/// from it. A source says only "this is the thing"; whether the one holding a link may have it is
/// decided here, in `may_still_read`, the same for every source.
pub struct Served {
    pub workspace_id: String,
    /// Still there: not in the trash, not put away.
    pub live: bool,
    pub path: std::path::PathBuf,
    pub mime: String,
    pub name: String,
    /// Always given as a download, never shown in the window.
    pub attachment: bool,
}

/// Something other than a workspace file whose bytes go out through these links, such as a
/// content library item. Ids starting with `prefix` are its. `open` refuses what it cannot answer
/// for: an unknown id, another workspace, or a version it does not have.
pub trait Source: Send + Sync {
    fn prefix(&self) -> &'static str;
    fn open(&self, k: &Kernel, ws: &str, id: &str, version: Option<u32>) -> Result<Served>;
}

/// The sources other modules add (at their `start`). Files are the source when none claims an id.
#[derive(Default)]
pub struct Sources(Mutex<Vec<Arc<dyn Source>>>);
impl Sources {
    pub fn add(&self, s: Arc<dyn Source>) {
        let mut v = self.0.lock().unwrap_or_else(|e| e.into_inner());
        v.retain(|x| x.prefix() != s.prefix());
        v.push(s);
    }
    fn find(&self, id: &str) -> Option<Arc<dyn Source>> {
        let v = self.0.lock().unwrap_or_else(|e| e.into_inner());
        v.iter().find(|s| id.starts_with(s.prefix())).cloned()
    }
}

/// A workspace file, as a source.
fn file_served(store: &Store, ws: &str, id: &str, version: Option<u32>) -> Result<Served> {
    let f = store.find(ws, Some(id), None)?;
    // A versioned chat attachment must not revive an item moved to the trash.
    // Recovery in Files is a separate, explicit operation.
    if f.state != FileState::Live {
        return Err(no_such_file());
    }
    let path = store.content_path(ws, &f, version)?;
    Ok(Served {
        workspace_id: f.workspace_id.clone(),
        live: f.state == FileState::Live,
        path,
        mime: f.mime,
        name: f.name,
        attachment: false,
    })
}

/// Whether the one who made the link could read this at this moment. Anything else is answered
/// as if the link had never existed. Every source goes through here.
fn may_still_read(k: &Kernel, i: &Issued) -> bool {
    let ws = i.workspace_id.as_str();
    if let Some(result) = &i.result {
        return result.check(k, ws, &i.who, i.device.as_deref()).is_ok();
    }
    let exists = |sql: &str, id: &str| {
        k.db()
            .read(|c| Ok(c.query_row(sql, params![id, ws], |_| Ok(())).optional()?.is_some()))
            .unwrap_or(false)
    };
    if !exists("SELECT 1 FROM workspaces WHERE id=?1 AND ?2=?2", ws) {
        return false;
    }
    if let Some(device) = &i.device {
        return k
            .db()
            .read(|db| {
                let snapshot = db.unchecked_transaction()?;
                Ok(chausar_server::teammates::theirs(&snapshot, device)?
                    .is_some_and(|scope| scope.contains(ws))
                    && k.scope_in(&snapshot, device, ws)?.is_none())
            })
            .unwrap_or(false);
    }
    match &i.who {
        Actor::Owner | Actor::System { .. } => true,
        // A revoked device, a workspace taken away from them and an unknown device all see nothing.
        Actor::Person { .. } => {
            k.theirs(&i.who, Some(ws)).is_ok_and(|t| t.contains(ws))
                && k.agent_scope(&i.who, Some(ws)).is_ok_and(|scope| scope.is_none())
        }
        Actor::Agent { agent_id, .. } => {
            exists("SELECT 1 FROM agents WHERE id=?1 AND workspace_id=?2 AND state<>'archived'", agent_id)
        }
        Actor::Workflow { workflow_id, .. } => exists(
            "SELECT 1 FROM workflows WHERE id=?1 AND workspace_id=?2 AND state<>'archived'",
            workflow_id,
        ),
    }
}

/// HMAC-SHA256 (RFC 2104).
fn hmac(key: &[u8; 32], msg: &[u8]) -> [u8; 32] {
    let mut k = [0u8; 64];
    k[..32].copy_from_slice(key);
    let (mut ipad, mut opad) = ([0x36u8; 64], [0x5cu8; 64]);
    for i in 0..64 {
        ipad[i] ^= k[i];
        opad[i] ^= k[i];
    }
    let inner = Sha256::new().chain_update(ipad).chain_update(msg).finalize();
    Sha256::new().chain_update(opad).chain_update(inner).finalize().into()
}

pub struct FileRoutes;
impl Routes for FileRoutes {
    fn routes(&self, k: &Kernel) -> Router {
        Router::new().route("/files/{id}", get(download)).route("/files", post(upload)).with_state(k.clone())
    }
}

#[derive(Deserialize)]
struct DownloadQ {
    ws: Option<String>,
    v: Option<u32>,
    exp: Option<Ms>,
    sig: Option<String>,
    link: Option<String>,
    #[serde(default)]
    download: Option<String>,
}

fn bearer(k: &Kernel, h: &HeaderMap) -> Option<chausar_server::Admitted> {
    let token = h.get(header::AUTHORIZATION)?.to_str().ok()?.strip_prefix("Bearer ")?;
    // The same gate the server uses: the owner token and paired devices.
    DeviceGate { owner: chausar_server::owner_token(k).ok()? }.admit(k, token)
}
fn workspace(h: &HeaderMap, q: Option<&str>) -> Result<String> {
    q.map(str::to_string)
        .or_else(|| h.get("x-chausar-workspace").and_then(|v| v.to_str().ok()).map(str::to_string))
        .ok_or_else(|| Error::invalid("Say which workspace (ws=...)."))
}

async fn download(
    State(k): State<Kernel>,
    Path(id): Path<String>,
    Query(q): Query<DownloadQ>,
    req: Request,
) -> Response {
    match serve(k, id, q, req).await {
        Ok(r) => r,
        Err(e) => ApiError(e).into_response(),
    }
}
/// What a source answers for an id it does not have; the route says the same for every refusal.
pub fn no_such_file() -> Error {
    Error::new(Code::NotFound, "There is no such file.")
}
async fn serve(k: Kernel, id: String, q: DownloadQ, req: Request) -> Result<Response> {
    let ws = workspace(req.headers(), q.ws.as_deref())?;
    let store = Store::new(k.clone());
    let nothing = no_such_file;
    // A link says which of Chausar's links it is. Without one, only a connected device may read.
    let (issued, access) = match (&q.link, &q.exp, &q.sig) {
        (Some(link), Some(exp), Some(sig)) => {
            let links = k.ext::<Links>().ok_or_else(|| Error::internal("links not set up"))?;
            if exp <= &k.now() {
                return Err(Error::new(Code::AuthRequired, "This link has expired.")
                    .recovery("Open the file again from Chausar."));
            }
            let issued = links.find(&ws, &id, link, sig, k.now()).ok_or_else(nothing)?;
            if issued.result.is_some()
                && !bearer(&k, req.headers())
                    .is_some_and(|auth| auth.actor == issued.who && auth.device == issued.device)
            {
                return Err(nothing());
            }
            let access = DownloadAccess::link(&k, links, issued.clone())?;
            (Some(issued), access)
        }
        _ => {
            let auth = bearer(&k, req.headers())
                .ok_or_else(|| Error::new(Code::AuthRequired, "This device is not connected to Chausar."))?;
            (None, DownloadAccess::bearer(&k, &ws, auth)?)
        }
    };
    access.check()?;
    let via_link = issued.is_some();
    // The issued record determines a signed link's version.
    let version = issued.as_ref().map_or(q.v, |i| i.version);
    let result = issued.as_ref().and_then(|i| i.result.clone());
    let f = crate::blocking(move || {
        let source = k.ext::<Sources>().and_then(|s| s.find(&id));
        let found = match (&result, &source) {
            (Some(result), _) => result.served(&store, &ws).map(|(f, size, body)| (f, Some((size, body)))),
            (None, Some(s)) => s.open(&k, &ws, &id, version).map(|f| (f, None)),
            (None, None) => file_served(&store, &ws, &id, version).map(|f| (f, None)),
        };
        let (f, body) =
            found.map_err(|e| if via_link || e.code == Code::NotFound { nothing() } else { e })?;
        if f.workspace_id != ws || (via_link && !f.live) {
            return Err(nothing());
        }
        Ok((f, body))
    })
    .await;
    access.check()?;
    let (f, body) = f?;
    let mime: mime_type::Mime = f.mime.parse().unwrap_or(mime_type::APPLICATION_OCTET_STREAM);
    let get = req.method() == axum::http::Method::GET;
    let mut res = if let Some((size, body)) = body {
        axum::http::Response::builder()
            .header(header::CONTENT_TYPE, mime.as_ref())
            .header(header::CONTENT_LENGTH, size)
            .body(if get { body } else { Body::empty() })
            .map_err(Error::internal)?
    } else {
        tower_http::services::ServeFile::new_with_mime(&f.path, &mime)
            .oneshot(req)
            .await
            .map_err(Error::internal)?
            .map(Body::new)
    };
    let disp = if f.attachment || q.download.is_some() || issued.as_ref().is_some_and(|i| i.download) {
        "attachment"
    } else {
        "inline"
    };
    if let Ok(v) = HeaderValue::from_str(&format!("{disp}; filename*=UTF-8''{}", pct(&f.name))) {
        res.headers_mut().insert(header::CONTENT_DISPOSITION, v);
    }
    res.headers_mut().insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    // Pages and pictures from files are shown, never run with the engine's origin.
    res.headers_mut().insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(
            "sandbox; default-src 'none'; img-src 'self' data:; style-src 'unsafe-inline'; media-src 'self'",
        ),
    );
    res.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("private, no-store"));
    access.check()?;
    if get && res.status().is_success() {
        res = res.map(|body| access.bind(body));
    }
    Ok(res)
}

#[derive(Deserialize)]
struct UploadQ {
    ws: Option<String>,
    path: String,
    expect_version: Option<u32>,
    upload_id: Option<String>,
    expected_access: Option<String>,
    #[serde(default)]
    owner_draft: bool,
}

#[derive(Clone)]
pub(crate) struct UploadAccess {
    pub admitted: chausar_server::Admitted,
    pub owner_draft: bool,
    pub expected_access: Option<String>,
    pub upload_key: Option<String>,
    pub interrupted: tokio_util::sync::CancellationToken,
}
impl UploadAccess {
    pub fn check(&self, tx: &chausar_kernel::Tx<'_>, ws: &str) -> Result<()> {
        chausar_server::devices::check_upload(
            tx,
            &self.admitted,
            ws,
            self.owner_draft,
            self.expected_access.as_deref(),
        )?;
        if self.interrupted.is_cancelled() {
            return Err(Error::invalid("The upload was cut short."));
        }
        Ok(())
    }
}

// A disconnected client can drop the receive future during either streaming loop.
// The blocking worker owns this guard once the whole body has arrived.
struct Incoming(std::path::PathBuf);
impl Incoming {
    fn create(spool: &std::path::Path) -> Result<(Self, std::fs::File)> {
        let path = spool.join(format!(".chausar-up-{}", uuid::Uuid::new_v4().simple()));
        let file = std::fs::File::create_new(&path)?;
        Ok((Self(path), file))
    }
    fn path(&self) -> &std::path::Path {
        &self.0
    }
}
impl Drop for Incoming {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

async fn upload(
    State(k): State<Kernel>,
    Query(q): Query<UploadQ>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    match receive(k, q, headers, body).await {
        Ok(files) => (StatusCode::OK, axum::Json(serde_json::json!({ "ok": files }))).into_response(),
        Err(e) => ApiError(e).into_response(),
    }
}
async fn receive(k: Kernel, q: UploadQ, headers: HeaderMap, body: Body) -> Result<Vec<crate::model::File>> {
    let admitted = bearer(&k, &headers)
        .ok_or_else(|| Error::new(Code::AuthRequired, "This device is not connected to Chausar."))?;
    let actor = admitted.actor.clone();
    let ws = workspace(&headers, q.ws.as_deref())?;
    // Uploading is writing: a viewer may not, and nobody but the owner outside their workspaces.
    if let Actor::Person { role, .. } = &actor
        && !role.allows(chausar_kernel::Effect::Write)
    {
        return Err(Error::new(Code::Denied, "Your role on this Chausar does not allow adding files.")
            .recovery("Ask the owner to change your role."));
    }
    k.ctx(actor.clone(), Some(&ws)).admit(false)?;
    if k.agent_scope(&actor, Some(&ws))?.is_some() {
        return Err(chausar_kernel::people::nothing_here());
    }
    let store = Store::new(k.clone());
    let ctype = headers.get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
    let upload_key = if let Some(id) = q.upload_id {
        let invalid = || Error::invalid("An upload receipt needs a new file and a valid upload ID.");
        if q.expect_version != Some(0) || ctype.starts_with("multipart/form-data") {
            return Err(invalid());
        }
        let id = uuid::Uuid::parse_str(&id).map_err(|_| invalid())?;
        let scope = serde_json::json!([ws, actor.to_string(), admitted.device, id.to_string()]);
        Some(hex::encode(Sha256::digest(scope.to_string())))
    } else {
        None
    };
    // Dropping a request does not stop a spawn_blocking worker. If the request
    // disappears while it waits or hashes, do not publish that uncommitted file.
    let interrupted = tokio_util::sync::CancellationToken::new();
    let _cancel = interrupted.clone().drop_guard();
    let access = UploadAccess {
        admitted,
        owner_draft: q.owner_draft,
        expected_access: q.expected_access,
        upload_key,
        interrupted,
    };
    let spool = k.home().dir("tmp")?;
    if let Some(boundary) =
        ctype.strip_prefix("multipart/form-data").and_then(|r| r.split("boundary=").nth(1))
    {
        let boundary = boundary.trim_matches('"').to_string();
        let mut mp = multer::Multipart::new(body.into_data_stream(), boundary);
        let mut out = Vec::new();
        while let Some(mut field) =
            mp.next_field().await.map_err(|e| Error::invalid("The upload was cut short.").detail(e))?
        {
            let Some(name) = field.file_name().map(str::to_string) else { continue };
            let (tmp, mut f) = Incoming::create(&spool)?;
            while let Some(chunk) =
                field.chunk().await.map_err(|e| Error::invalid("The upload was cut short.").detail(e))?
            {
                f.write_all(&chunk)?;
            }
            drop(f);
            let target = format!(
                "{}/{}",
                q.path.trim_end_matches('/'),
                name.rsplit(['/', '\\']).next().unwrap_or(&name)
            );
            let (s, ws, who) = (store.clone(), ws.clone(), actor.to_string());
            let access = access.clone();
            out.push(
                crate::blocking(move || {
                    s.adopt_checked(&who, &ws, &target, tmp.path(), WriteOpts::default(), Some(access))
                })
                .await?,
            );
        }
        return Ok(out);
    }
    let (tmp, mut f) = Incoming::create(&spool)?;
    let mut stream = body.into_data_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| Error::invalid("The upload was cut short.").detail(e))?;
        f.write_all(&chunk)?;
    }
    drop(f);
    let (who, path, expect) = (actor.to_string(), q.path.clone(), q.expect_version);
    let file = crate::blocking(move || {
        store.adopt_checked(
            &who,
            &ws,
            &path,
            tmp.path(),
            WriteOpts { expect_version: expect, note: Some("uploaded".into()) },
            Some(access),
        )
    })
    .await?;
    Ok(vec![file])
}

/// Percent-encode a file name for `Content-Disposition`.
fn pct(s: &str) -> String {
    s.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

pub fn links(k: &Kernel) -> Result<Arc<Links>> {
    k.ext::<Links>().ok_or_else(|| Error::internal("links not set up"))
}
