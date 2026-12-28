//! Temporary upload, command folder and blob cleanup is engine-local. Versions in other workspaces
//! and snapshots can still need a purged file's bytes. Never queue a user path or follow a
//! redirected bucket.
use crate::store::{Store, hash_file};
use crate::terminals::Terminals;
use chausar_kernel::{Code, Error, JobCtx, JobHandler, Kernel, MINUTE, NewJob, Outcome, Result, Tx};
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
    Blob {
        sha: String,
        original: Option<Identity>,
    },
    Upload {
        id: String,
        node: Node,
    },
    /// The private home of one confined command. `None` when it could not be looked at.
    Command {
        id: String,
        node: Option<Node>,
    },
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

pub(super) fn command_key(id: &str) -> String {
    format!("terminal-folder:{id}")
}

/// Where a confined command had its home, if a real folder is still there. The place is made from
/// the generated terminal ID and never from its working folder, command or saved paths.
fn command_folder(k: &Kernel, id: &str) -> Result<Option<(PathBuf, Node)>> {
    if !id
        .strip_prefix("term_")
        .is_some_and(|id| id.len() == 32 && id.bytes().all(|byte| byte.is_ascii_hexdigit()))
    {
        return Ok(None);
    }
    let root = k.home().root().join("terminals");
    let tmp = root.join("tmp");
    for parent in [&root, &tmp] {
        match symlink_metadata(parent) {
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.into()),
            Ok(meta) if meta.is_dir() => {}
            Ok(_) => return Err(Error::internal("command folder redirected")),
        }
    }
    let path = tmp.join(id);
    match symlink_metadata(&path) {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
        Ok(meta) if meta.is_dir() => Ok(Some((path, Node::of(&meta)?))),
        // A link or a file in its place is not what the command was given.
        Ok(_) => Ok(None),
    }
}

/// Removes the folder with what the command left in it. Links inside are removed, never followed.
fn remove_command(k: &Kernel, id: &str, node: Option<Node>) -> Result<()> {
    let Some((path, found)) = command_folder(k, id)? else { return Ok(()) };
    if node.is_some_and(|node| node != found) {
        return Ok(());
    }
    match std::fs::remove_dir_all(&path) {
        Err(e) if e.kind() != ErrorKind::NotFound => Err(e.into()),
        _ => Ok(()),
    }
}

/// Queue the folder of a command that has ended or is being stopped, if it is still there.
pub(super) fn queue_command(k: &Kernel, tx: &Tx, id: &str) -> Result<()> {
    let node = match command_folder(k, id) {
        Ok(None) => return Ok(()),
        Ok(Some((_, node))) => Some(node),
        // A folder that cannot be read now must not lose the request, or hold up a removal.
        Err(_) => None,
    };
    Candidate::Command { id: id.into(), node }.queue(tx)
}

/// The command has ended: remove its folder now, or leave it to the queue.
pub(super) fn discard_command(k: &Kernel, id: &str) {
    if remove_command(k, id, None).is_err()
        && let Err(e) = k.db().write(|tx| queue_command(k, tx, id))
    {
        tracing::warn!(error = ?e, "could not queue command folder cleanup");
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
        let candidate: Candidate = job.payload()?;
        if let Candidate::Command { id, .. } = &candidate
            && Terminals::of(&job.k)?.live(id)
        {
            return Ok(Outcome::Wait { key: command_key(id), until: Some(job.k.now() + MINUTE) });
        }
        let store = Store::new(job.k.clone());
        // A sharing violation or temporary loss of directory access is retryable here.
        crate::blocking(move || match candidate {
            Candidate::Blob { sha, original } => store.remove_unused(sha, original),
            Candidate::Upload { id, node } => {
                let id = uuid::Uuid::parse_str(&id).map_err(Error::internal)?;
                remove_upload(&spool_path(&store.k, id), node)
            }
            Candidate::Command { id, node } => remove_command(&store.k, &id, node).map_err(|e| {
                Error::new(Code::Unavailable, "An agent’s temporary folder could not be cleaned up.")
                    .recovery("Try the cleanup again from Home.")
                    .detail(e.detail.unwrap_or(e.message))
            }),
        })
        .await
        .map_err(|e| if e.code == Code::Unavailable { e } else { Error::internal(e) })?;
        Outcome::done()
    }
}
