use super::{bearer, workspace};
use crate::cleanup::{Node, discard_upload, owns_upload, spool_path};
use crate::paths::RelPath;
use crate::store::{Store, WriteOpts};
use axum::body::{Body, Bytes};
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use chausar_kernel::{Actor, Code, Error, Kernel, Result};
use chausar_server::ApiError;
use futures::{Stream, StreamExt};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::{Path, PathBuf};
use tokio::io::AsyncWriteExt;

const MIB: u64 = 1024 * 1024;
const ATTACHMENT_BYTES: u64 = 100 * MIB;
const BATCH_BYTES: u64 = 250 * MIB;

#[derive(Deserialize)]
pub(super) struct UploadQ {
    expected_sha256: Option<String>,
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
    pub received: Option<(String, u64)>,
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
pub(crate) struct Incoming {
    k: Kernel,
    id: uuid::Uuid,
    path: PathBuf,
    node: Node,
}
impl Incoming {
    fn create(k: &Kernel) -> Result<(Self, std::fs::File)> {
        let id = uuid::Uuid::new_v4();
        let path = spool_path(k, id);
        if !std::fs::symlink_metadata(k.home().dir("tmp")?)?.is_dir() {
            return Err(interrupted_upload());
        }
        let file = std::fs::File::create_new(&path)?;
        let node = Node::of(&file.metadata()?)?;
        Ok((Self { k: k.clone(), id, path, node }, file))
    }
    pub(crate) fn path(&self) -> Result<&Path> {
        if !owns_upload(&self.path, self.node)? {
            return Err(interrupted_upload());
        }
        Ok(&self.path)
    }
}
impl Drop for Incoming {
    fn drop(&mut self) {
        discard_upload(&self.k, self.id, self.node);
    }
}

pub(super) async fn upload(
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
    let multipart =
        ctype.split(';').next().is_some_and(|kind| kind.trim().eq_ignore_ascii_case("multipart/form-data"));
    let upload_key = if let Some(id) = q.upload_id {
        let invalid = || Error::invalid("An upload receipt needs a new file and a valid upload ID.");
        if q.expect_version != Some(0) || multipart {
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
        received: None,
        interrupted,
    };
    k.db().write(|tx| access.check(tx, &ws))?;
    let rel = RelPath::parse(&q.path)?;
    let attachment = q.owner_draft || access.expected_access.is_some() || in_attachments(&rel);
    let quota = store.quota(&ws)?;
    let limit = Limits { quota, attachment };
    let mut staged: Vec<(RelPath, Staged)> = Vec::new();
    if multipart {
        if q.expected_sha256.is_some() {
            return Err(interrupted_upload());
        }
        let boundary = multer::parse_boundary(&ctype).map_err(|_| interrupted_upload())?;
        // Count framing and skipped fields too. The file-byte budget below excludes framing.
        let mut remaining = if attachment { BATCH_BYTES.min(quota) } else { quota };
        let sizes = multer::SizeLimit::new().whole_stream(remaining.saturating_add(MIB));
        let mut mp = multer::Multipart::with_constraints(
            body.into_data_stream(),
            boundary,
            multer::Constraints::new().size_limit(sizes),
        );
        while let Some(field) = mp.next_field().await.map_err(|e| interrupted_upload().detail(e))? {
            let Some(name) = field.file_name() else { continue };
            if attachment && staged.len() >= 20 {
                return Err(Error::invalid("Attach up to 20 files at a time."));
            }
            let name = name.rsplit(['/', '\\']).next().unwrap_or_default();
            if matches!(name.trim(), "" | "." | "..") {
                return Err(Error::invalid("Give the file a name."));
            }
            let target = rel.join(name)?;
            if attachment && staged.iter().any(|(other, _)| other.key() == target.key()) {
                return Err(Error::conflict("Too many files with that name are already there."));
            }
            let item = stage(&k, field, &limit, remaining).await?;
            remaining -= item.size;
            staged.push((target, item));
        }
        if staged.is_empty() {
            return Err(interrupted_upload());
        }
    } else {
        let length = headers
            .get(header::CONTENT_LENGTH)
            .map(|v| v.to_str().ok().and_then(|s| s.parse::<u64>().ok()).ok_or_else(interrupted_upload))
            .transpose()?;
        if let Some(n) = length {
            limit.check(n, quota)?;
        }
        let item = stage(&k, body.into_data_stream(), &limit, quota).await?;
        if length.is_some_and(|n| n != item.size)
            || q.expected_sha256.is_some_and(|sha| !sha.eq_ignore_ascii_case(&item.sha))
        {
            return Err(interrupted_upload());
        }
        staged.push((rel, item));
    }
    // Do not publish a valid first part of an incomplete or oversized form.
    let expect = q.expect_version.or(attachment.then_some(0));
    crate::blocking(move || {
        let who = actor.to_string();
        let mut out = Vec::with_capacity(staged.len());
        for (target, item) in staged {
            let mut access = access.clone();
            access.received = Some((item.sha, item.size));
            out.push(store.adopt_checked(
                &who,
                &ws,
                target.as_str(),
                item.tmp.path()?,
                WriteOpts { expect_version: expect, note: Some("uploaded".into()) },
                Some(access),
            )?);
        }
        Ok(out)
    })
    .await
}

fn in_attachments(path: &RelPath) -> bool {
    path.components().next().is_some_and(|p| p.eq_ignore_ascii_case("Attachments"))
}

fn interrupted_upload() -> Error {
    Error::invalid("The upload was cut short.")
}

struct Limits {
    quota: u64,
    attachment: bool,
}

impl Limits {
    fn check(&self, size: u64, remaining: u64) -> Result<()> {
        if self.attachment && size > ATTACHMENT_BYTES {
            return Err(Error::invalid(format!("The file is larger than {} MB.", ATTACHMENT_BYTES / MIB)));
        }
        if size > remaining || size > self.quota {
            return Err(Error::new(Code::BudgetExceeded, "This file is larger than Chausar takes."));
        }
        Ok(())
    }

    fn finish(&self, size: u64) -> Result<()> {
        if self.attachment && size == 0 {
            return Err(Error::invalid("The file is empty."));
        }
        Ok(())
    }
}

struct Staged {
    tmp: Incoming,
    sha: String,
    size: u64,
}

async fn stage<E: std::fmt::Display>(
    k: &Kernel,
    mut chunks: impl Stream<Item = std::result::Result<Bytes, E>> + Unpin,
    limits: &Limits,
    remaining: u64,
) -> Result<Staged> {
    let (tmp, output) = Incoming::create(k)?;
    let mut file = tokio::fs::File::from_std(output);
    let mut hash = Sha256::new();
    let mut size = 0u64;
    while let Some(chunk) = chunks.next().await {
        let bytes = chunk.map_err(|e| interrupted_upload().detail(e))?;
        size = size.checked_add(bytes.len() as u64).ok_or_else(interrupted_upload)?;
        limits.check(size, remaining)?;
        hash.update(&bytes);
        file.write_all(&bytes).await?;
    }
    limits.finish(size)?;
    file.flush().await?;
    Ok(Staged { tmp, sha: hex::encode(hash.finalize()), size })
}

// Bound a local drop even if the source grows between inspection and copying.
// The caller owns only our private copy. A failed copy must never unlink the source.
pub(crate) fn stage_local(store: &Store, ws: &str, src: &Path, into: &str, draft: bool) -> Result<Incoming> {
    let attachment = draft || in_attachments(&RelPath::parse(into)?);
    let quota = store.quota(ws)?;
    let limits = Limits { quota, attachment };
    let max = if attachment { ATTACHMENT_BYTES.min(quota) } else { quota };
    let file = std::fs::File::open(src)?;
    let len = file.metadata()?.len();
    limits.check(len, quota)?;
    let (tmp, mut output) = Incoming::create(&store.k)?;
    let size = std::io::copy(&mut file.take(max.saturating_add(1)), &mut output)?;
    limits.check(size, quota)?;
    limits.finish(size)?;
    if size != len {
        return Err(interrupted_upload());
    }
    Ok(tmp)
}
