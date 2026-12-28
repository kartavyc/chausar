//! A versioned result link keeps the reader and the source that authorized it.

use super::{Served, no_such_file};
use crate::{
    Store,
    model::{File, FileState},
};
use chausar_kernel::{Actor, Ctx, Kernel, Result};
use rusqlite::Connection;
use sha2::{Digest, Sha256};
use std::{fmt, io::Read, path::PathBuf, sync::Arc};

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
                if !snapshot.prepare_cached("SELECT 1 FROM workspaces WHERE id=?")?.exists([ws])? {
                    return Err(no_such_file());
                }
                match (actor, device) {
                    (Actor::Owner, None) => {}
                    (Actor::Owner | Actor::Person { .. }, Some(device))
                        if chausar_server::teammates::theirs(&snapshot, device)?
                            .is_some_and(|scope| scope.contains(ws))
                            && k.scope_in(&snapshot, device, ws)?.is_none() => {}
                    _ => return Err(no_such_file()),
                }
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

    pub(crate) fn open(&self, store: &Store, ws: &str) -> Result<(File, PathBuf)> {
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
            if file.sha256 != self.sha256 || path.file_name().and_then(|n| n.to_str()) != Some(&self.sha256) {
                return Err(no_such_file());
            }
            // A blob's name records the digest. Verify the contents before previewing or serving it.
            let mut bytes = std::fs::File::open(&path)?;
            let mut chunk = [0; 64 * 1024];
            let mut hash = Sha256::new();
            let head = bytes.read(&mut chunk)?;
            file.name.clone_from(&self.name);
            file.mime = crate::mime::sniff(&file.name, &chunk[..head]);
            hash.update(&chunk[..head]);
            loop {
                let count = bytes.read(&mut chunk)?;
                if count == 0 {
                    break;
                }
                hash.update(&chunk[..count]);
            }
            if hex::encode(hash.finalize()) != self.sha256 {
                return Err(no_such_file());
            }
            Ok((file, path))
        };
        open().map_err(|_| no_such_file())
    }

    pub(super) fn served(&self, store: &Store, ws: &str) -> Result<Served> {
        let (file, path) = self.open(store, ws)?;
        Ok(Served {
            workspace_id: file.workspace_id,
            live: true,
            path,
            mime: file.mime,
            name: file.name,
            attachment: false,
        })
    }
}
