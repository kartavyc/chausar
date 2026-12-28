//! Temporary upload and blob cleanup is engine-local. Versions in other workspaces and snapshots can still
//! need a purged file's bytes. Never queue a user path or follow a redirected bucket.
use crate::store::{Store, hash_file};
use chausar_kernel::{Error, JobCtx, JobHandler, Kernel, NewJob, Outcome, Result, Tx};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use std::fs::{Metadata, symlink_metadata};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

pub(super) const JOB: &str = "files.cleanup";
pub(super) struct Cleanup;

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq)]
pub(super) struct Node {
    #[cfg(unix)]
    node: (u64, u64),
    #[cfg(not(unix))]
    created: SystemTime,
}

impl Node {
    pub(super) fn of(meta: &Metadata) -> Result<Self> {
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt;
        Ok(Self {
            #[cfg(unix)]
            node: (meta.dev(), meta.ino()),
            #[cfg(not(unix))]
            created: meta.created()?,
        })
    }
}

#[derive(Serialize, Deserialize, PartialEq)]
struct Identity {
    node: Node,
    modified: SystemTime,
    bytes: u64,
}

#[derive(Serialize, Deserialize)]
enum Candidate {
    Blob { sha: String, original: Option<Identity> },
    Upload { id: String, node: Node },
}

impl Candidate {
    fn queue(self, tx: &Tx) -> Result<()> {
        let mut job = NewJob::new("", JOB, serde_json::to_value(self)?).attempts(20);
        job.workspace_id = None;
        tx.enqueue(job)?;
        Ok(())
    }
}

pub(super) fn spool_path(k: &Kernel, id: uuid::Uuid) -> PathBuf {
    k.home().root().join("tmp").join(format!(".chausar-up-{}", id.simple()))
}

pub(super) fn owns_upload(path: &Path, node: Node) -> Result<bool> {
    let spool = path.parent().ok_or_else(|| Error::internal("missing upload folder"))?;
    if !symlink_metadata(spool)?.is_dir() {
        return Err(Error::internal("upload folder redirected"));
    }
    match symlink_metadata(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.into()),
        Ok(meta) => Ok(meta.is_file() && Node::of(&meta)? == node),
    }
}

fn remove_upload(path: &Path, node: Node) -> Result<()> {
    if owns_upload(path, node)? {
        std::fs::remove_file(path)?;
    }
    Ok(())
}

pub(super) fn discard_upload(k: &Kernel, id: uuid::Uuid, node: Node) {
    if remove_upload(&spool_path(k, id), node).is_err()
        && let Err(e) = k.db().write(|tx| Candidate::Upload { id: id.to_string(), node }.queue(tx))
    {
        tracing::warn!(error = ?e, "could not queue upload cleanup");
    }
}

fn referenced(db: &Connection, sha: &str) -> Result<bool> {
    Ok(db.query_row(
        "SELECT EXISTS (SELECT 1 FROM file_versions WHERE sha256=?1)
             OR EXISTS (SELECT 1 FROM file_snapshots WHERE instr(entries, ?1)>0)",
        [sha],
        |r| r.get(0),
    )?)
}

pub(super) fn blob_exists(path: &Path) -> Result<bool> {
    Ok(inspect(path)?.is_some())
}

fn inspect(path: &Path) -> Result<Option<Identity>> {
    let bucket = path.parent().ok_or_else(|| Error::internal("missing blob bucket"))?;
    let root = bucket.parent().ok_or_else(|| Error::internal("missing blob root"))?;
    for entry in [root, bucket, path] {
        match symlink_metadata(entry) {
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.into()),
            Ok(meta) if entry == path && meta.is_file() => {
                return Ok(Some(Identity {
                    node: Node::of(&meta)?,
                    modified: meta.modified()?,
                    bytes: meta.len(),
                }));
            }
            Ok(meta) if entry != path && meta.is_dir() => {}
            _ => return Err(Error::internal("blob storage entry unavailable")),
        }
    }
    unreachable!()
}

impl Store {
    pub(super) fn queue_unused(&self, tx: &Tx, mut shas: Vec<String>) -> Result<()> {
        shas.sort_unstable();
        shas.dedup();
        for sha in shas {
            if referenced(tx, &sha)? {
                continue;
            }
            let path = self.blob_path(&sha)?;
            let original = match inspect(&path) {
                Ok(None) => continue,
                Ok(found) => found,
                // A temporarily inaccessible bucket must not lose the cleanup request.
                Err(_) => None,
            };
            Candidate::Blob { sha, original }.queue(tx)?;
        }
        Ok(())
    }

    fn remove_unused(&self, sha: String, original: Option<Identity>) -> Result<()> {
        let path = self.blob_path(&sha)?;
        if self.k.db().read(|db| referenced(db, &sha))? {
            return Ok(());
        }
        let Some(before) = inspect(&path)? else { return Ok(()) };
        if original.is_some_and(|original| original != before)
            || hash_file(&path)? != (sha.clone(), before.bytes)
        {
            return Ok(());
        }
        // Hash outside the writer. A new upload can have reclaimed the blob in the meantime.
        self.k.db().write(|tx| {
            if !referenced(tx, &sha)?
                && inspect(&path)?.as_ref() == Some(&before)
                && let Err(e) = std::fs::remove_file(&path)
                && e.kind() != ErrorKind::NotFound
            {
                return Err(e.into());
            }
            Ok(())
        })
    }
}

#[async_trait::async_trait]
impl JobHandler for Cleanup {
    async fn run(&self, job: JobCtx) -> Result<Outcome> {
        if job.job.workspace_id.is_some() {
            return Err(Error::internal("file cleanup belongs to the local engine"));
        }
        let candidate = job.payload()?;
        let store = Store::new(job.k.clone());
        // A sharing violation or temporary loss of directory access is retryable here.
        crate::blocking(move || match candidate {
            Candidate::Blob { sha, original } => store.remove_unused(sha, original),
            Candidate::Upload { id, node } => {
                let id = uuid::Uuid::parse_str(&id).map_err(Error::internal)?;
                remove_upload(&spool_path(&store.k, id), node)
            }
        })
        .await
        .map_err(Error::internal)?;
        Outcome::done()
    }
}
