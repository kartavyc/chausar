//! A versioned result link keeps the reader and the source that authorized it.

use super::{Served, no_such_file};
use crate::{
    Store,
    model::{File, FileState},
};
use axum::body::Body;
use chausar_kernel::{Actor, Ctx, Kernel, Result, Role};
use rusqlite::{Connection, params};
use sha2::{Digest, Sha256};
use std::{
    fmt,
    io::{Read, Seek, SeekFrom},
    path::PathBuf,
    sync::Arc,
};
use tokio::io::AsyncReadExt;

const CHUNK: usize = 64 * 1024;

type CheckSource = dyn Fn(&Kernel, &Connection, &Actor, &str) -> Result<()> + Send + Sync;

#[derive(Clone)]
pub struct ResultRevision {
    pub(super) file: String,
    pub(super) version: u32,
    sha256: String,
    name: String,
    check_source: Arc<CheckSource>,
}

impl fmt::Debug for ResultRevision {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ResultRevision").finish_non_exhaustive()
    }
}

pub(super) fn device(c: &Ctx) -> Option<&str> {
    c.authenticated_device().or_else(|| match &c.actor {
        Actor::Person { device_id, .. } => Some(device_id.as_str()),
        _ => None,
    })
}

pub fn check_result_reader(c: &Ctx, db: &Connection) -> Result<()> {
    if c.is_paired() && device(c).is_none() {
        return Err(no_such_file());
    }
    check_reader(&c.k, db, &c.actor, device(c), c.workspace()?)
}

fn check_reader(k: &Kernel, db: &Connection, actor: &Actor, device: Option<&str>, ws: &str) -> Result<()> {
    if !db.prepare_cached("SELECT 1 FROM workspaces WHERE id=?")?.exists([ws])? {
        return Err(no_such_file());
    }
    let (device, role) = match (actor, device) {
        (Actor::Owner, None) => return Ok(()),
        (Actor::Owner, Some(device)) => (device, "owner"),
        (Actor::Person { device_id, role }, Some(device)) if device_id == device => (
            device,
            match role {
                Role::Viewer => "viewer",
                Role::Member => "member",
                Role::Owner => return Err(no_such_file()),
            },
        ),
        _ => return Err(no_such_file()),
    };
    if !db
        .prepare_cached("SELECT 1 FROM devices WHERE id=? AND role=? AND revoked_at IS NULL")?
        .exists(params![device, role])?
        || !chausar_server::teammates::theirs(db, device)?.is_some_and(|grant| grant.contains(ws))
        || k.scope_in(db, device, ws)?.is_some()
    {
        return Err(no_such_file());
    }
    Ok(())
}

struct Verified {
    file: File,
    path: PathBuf,
    bytes: std::fs::File,
    chunks: Vec<[u8; 32]>,
}

impl Verified {
    fn body(self) -> Body {
        let bytes = tokio::fs::File::from_std(self.bytes);
        let left = self.file.size;
        let chunks = self.chunks.into_iter();
        Body::from_stream(futures::stream::try_unfold(
            (bytes, left, chunks),
            |(mut bytes, mut left, mut chunks)| async move {
                let Some(expected) = chunks.next() else { return Ok(None) };
                let count = left.min(CHUNK as u64) as usize;
                let mut data = vec![0; count];
                bytes.read_exact(&mut data).await?;
                let actual: [u8; 32] = Sha256::digest(&data).into();
                if actual != expected {
                    return Err(std::io::Error::from(std::io::ErrorKind::InvalidData));
                }
                left -= count as u64;
                Ok(Some((data, (bytes, left, chunks))))
            },
        ))
    }
}

impl ResultRevision {
    pub fn new(
        file: String,
        version: u32,
        sha256: String,
        name: String,
        check_source: impl Fn(&Kernel, &Connection, &Actor, &str) -> Result<()> + Send + Sync + 'static,
    ) -> Self {
        Self { file, version, sha256, name, check_source: Arc::new(check_source) }
    }

    pub(super) fn check(&self, k: &Kernel, ws: &str, actor: &Actor, device: Option<&str>) -> Result<()> {
        k.db()
            .read(|db| {
                let snapshot = db.unchecked_transaction()?;
                check_reader(k, &snapshot, actor, device, ws)?;
                (self.check_source)(k, &snapshot, actor, ws)
            })
            .map_err(|_| no_such_file())
    }

    pub(crate) fn check_issuer(&self, c: &Ctx) -> Result<()> {
        if c.is_paired() && device(c).is_none() {
            return Err(no_such_file());
        }
        self.check(&c.k, c.workspace()?, &c.actor, device(c))
    }

    pub(crate) fn preview(&self, store: &Store, ws: &str) -> Result<(File, PathBuf)> {
        let verified = self.open(store, ws, false)?;
        Ok((verified.file, verified.path))
    }

    fn open(&self, store: &Store, ws: &str, serving: bool) -> Result<Verified> {
        let open = || -> Result<_> {
            let current = store.find(ws, Some(&self.file), None)?;
            if current.state != FileState::Live
                || current.draft
                || current.withheld.is_some()
                || !current.missing.is_empty()
                || current.version < self.version
                || self.version == 0
            {
                return Err(no_such_file());
            }
            let path = store.content_path(ws, &current, Some(self.version))?;
            let mut file = store.as_of(ws, current, self.version)?;
            if file.sha256 != self.sha256
                || path.file_name().and_then(|n| n.to_str()) != Some(self.sha256.as_str())
            {
                return Err(no_such_file());
            }
            // Verify the revision before giving any bytes out. While streaming, verify each
            // chunk again on the same open file so a replacement cannot change the download.
            let mut bytes = std::fs::File::open(&path)?;
            let mut chunk = [0; CHUNK];
            let mut hash = Sha256::new();
            let mut chunks = Vec::new();
            let mut left = file.size;
            file.name.clone_from(&self.name);
            file.mime = crate::mime::sniff(&file.name, &[]);
            while left > 0 {
                let count = left.min(CHUNK as u64) as usize;
                let data = &mut chunk[..count];
                bytes.read_exact(data)?;
                if left == file.size {
                    file.mime = crate::mime::sniff(&file.name, data);
                }
                hash.update(&*data);
                if serving {
                    chunks.push(Sha256::digest(&*data).into());
                }
                left -= count as u64;
            }
            if bytes.read(&mut chunk[..1])? != 0 || hex::encode(hash.finalize()) != self.sha256 {
                return Err(no_such_file());
            }
            bytes.seek(SeekFrom::Start(0))?;
            Ok(Verified { file, path, bytes, chunks })
        };
        open().map_err(|_| no_such_file())
    }

    pub(super) fn served(&self, store: &Store, ws: &str) -> Result<(Served, u64, Body)> {
        let verified = self.open(store, ws, true)?;
        let served = Served {
            workspace_id: verified.file.workspace_id.clone(),
            live: true,
            path: verified.path.clone(),
            mime: verified.file.mime.clone(),
            name: verified.file.name.clone(),
            attachment: false,
        };
        Ok((served, verified.file.size, verified.body()))
    }
}
