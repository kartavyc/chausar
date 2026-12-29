//! The immutable versions must already be available when the message commits.
//! Keep the live copy outside the workspace until then. A no-clobber link
//! installs it, even if another writer took the name after the last check.
use super::File;
use crate::cleanup::{self, Node};
use crate::paths::{Located, RelPath, Roots};
use crate::store::{hash_file, make_dirs, mtime_of};
use chausar_kernel::{Error, Ms, Result, Tx};
use rusqlite::{Connection, OptionalExtension};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

const OUTBOX: &str = "reply-copies";

fn directory(p: &Path) -> Result<()> {
    match fs::create_dir(p) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == ErrorKind::AlreadyExists && fs::symlink_metadata(p)?.is_dir() => Ok(()),
        Err(e) => Err(e.into()),
    }
}

fn destination(home: &Path, f: &File) -> Result<Located> {
    let ws = &f.workspace_id;
    let rel = RelPath::parse(&f.path)?;
    if ws.is_empty()
        || !ws.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        || rel.is_root()
        || rel.components().any(|s| s.starts_with('.') || super::super::ignored(s))
        || rel.components().next().is_some_and(|s| s.eq_ignore_ascii_case(crate::paths::LINKED))
    {
        return Err(Error::internal("invalid reply file path"));
    }
    let root = home.join("files");
    let files = root.join(ws);
    if !fs::symlink_metadata(root)?.is_dir() || !fs::symlink_metadata(&files)?.is_dir() {
        return Err(Error::internal("reply folder unavailable"));
    }
    Roots { files, linked: vec![] }.resolve(&rel)
}

fn install(home: &Path, tmp: &Path, f: &File) -> Result<()> {
    let loc = destination(home, f)?;
    make_dirs(&loc.base, loc.disk.parent().ok_or_else(|| Error::internal("missing reply folder"))?)?;
    match fs::hard_link(tmp, &loc.disk) {
        Ok(()) => Ok(()),
        // An outside edit owns the name. It must never be overwritten on recovery.
        Err(e) if e.kind() == ErrorKind::AlreadyExists => Ok(()),
        Err(e) => Err(e.into()),
    }
}

// Keep a second name for each *new* immutable copy until commit. A crash
// before commit can then be distinguished from a shared, previously owned
// blob. Never expose a partially written blob under its content hash.
struct NewBlob {
    temporary: PathBuf,
    placed: Option<PathBuf>,
}

impl Drop for NewBlob {
    fn drop(&mut self) {
        if let Some(blob) = &self.placed {
            let _ = remove_owned(&self.temporary, blob);
        }
        let _ = fs::remove_file(&self.temporary);
    }
}

fn remove_owned(temporary: &Path, blob: &Path) -> Result<()> {
    if cleanup::blob_exists(blob)?
        && Node::of(&fs::symlink_metadata(temporary)?)? == Node::of(&fs::symlink_metadata(blob)?)?
    {
        fs::remove_file(blob)?;
    }
    Ok(())
}

pub(super) struct Prepared {
    file: File,
    home: PathBuf,
    tmp: Option<PathBuf>,
    blobs: Vec<NewBlob>,
}

impl Drop for Prepared {
    fn drop(&mut self) {
        // Only ever unlink the private copies this transaction created.
        if let Some(tmp) = &self.tmp {
            let _ = fs::remove_file(tmp);
        }
    }
}

impl Prepared {
    pub(super) fn mtime(&self) -> Ms {
        self.tmp.as_deref().map_or(0, mtime_of)
    }

    pub(super) fn publish(mut self) {
        for b in &mut self.blobs {
            b.placed = None;
        }
        if let Some(tmp) = &self.tmp
            && let Err(error) = install(&self.home, tmp, &self.file)
        {
            tracing::warn!(?error, "could not install a reply copy");
            self.tmp = None; // retry at startup or first read
        }
    }
}

pub(super) fn prepare(
    tx: &Tx,
    f: &File,
    versions: &[(File, Vec<u8>, Option<String>)],
) -> Result<Option<Prepared>> {
    let home = Path::new(tx.path().ok_or_else(|| Error::internal("missing database path"))?)
        .parent()
        .ok_or_else(|| Error::internal("missing engine home"))?
        .to_path_buf();
    let Ok(loc) = destination(&home, f) else { return Ok(None) };
    if loc.disk.try_exists()?
        || loc.rel.as_str() != f.path
        || crate::terminals::busy::blocks_delivery(tx, &f.workspace_id, &loc.disk)?
    {
        return Ok(None);
    }
    let mut p = Prepared { file: f.clone(), home, tmp: None, blobs: Vec::new() };
    let pending = p.home.join(OUTBOX);
    directory(&pending)?;
    let blobs = p.home.join("blobs");
    directory(&blobs)?;
    for (v, bytes, _) in versions {
        let sha = hex::encode(Sha256::digest(bytes));
        if bytes.len() as u64 != v.size || sha != v.sha256 {
            return Ok(None);
        }
        let bucket = blobs.join(&sha[..2]);
        directory(&bucket)?;
        let blob = bucket.join(&sha);
        if crate::cleanup::blob_exists(&blob)? {
            if hash_file(&blob)? != (sha, v.size) {
                return Ok(None);
            }
        } else {
            let temporary = pending.join(format!("blob-{sha}"));
            let mut file = fs::File::create_new(&temporary)?;
            let mut staged = NewBlob { temporary, placed: None };
            file.write_all(bytes)?;
            file.sync_all()?;
            fs::hard_link(&staged.temporary, &blob)?;
            staged.placed = Some(blob);
            p.blobs.push(staged);
        }
    }
    let tmp = pending.join(&f.id);
    let mut copy = fs::File::create_new(&tmp)?;
    p.tmp = Some(tmp);
    copy.write_all(&versions.last().ok_or_else(|| Error::internal("empty reply history"))?.1)?;
    copy.sync_all()?;
    Ok(Some(p))
}

fn recover_one(db: &Connection, home: &Path, tmp: &Path, id: &str) -> Result<()> {
    let file = db
        .query_row("SELECT * FROM files WHERE id=? AND state='live'", [id], crate::model::load_file)
        .optional()?;
    if let Some(f) = file
        && fs::symlink_metadata(tmp)?.is_file()
        && hash_file(tmp)? == (f.sha256.clone(), f.size)
    {
        install(home, tmp, &f)?;
    }
    fs::remove_file(tmp)?;
    Ok(())
}

pub(crate) fn recover(db: &Connection, home: &Path) -> Result<()> {
    let root = home.join(OUTBOX);
    if !root.try_exists()? {
        return Ok(());
    }
    if !fs::symlink_metadata(&root)?.is_dir() {
        return Err(Error::internal("reply copies redirected"));
    }
    for entry in fs::read_dir(&root)? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(id) = name.to_str() else { continue };
        if valid_id(id) {
            if let Err(error) = recover_one(db, home, &entry.path(), id) {
                tracing::warn!(?error, "could not restore a reply copy");
            }
        } else if let Some(sha) = id.strip_prefix("blob-")
            && sha.len() == 64
            && sha.bytes().all(|b| b.is_ascii_hexdigit())
        {
            if !cleanup::referenced(db, sha)? {
                remove_owned(&entry.path(), &home.join("blobs").join(&sha[..2]).join(sha))?;
            }
            fs::remove_file(entry.path())?;
        }
    }
    Ok(())
}

fn valid_id(id: &str) -> bool {
    id.strip_prefix("file_").is_some_and(|s| s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit()))
}

pub(crate) fn retry(db: &Connection, home: &Path, id: &str) -> Result<()> {
    let root = home.join(OUTBOX);
    if valid_id(id) && root.try_exists()? && fs::symlink_metadata(&root)?.is_dir() {
        let tmp = root.join(id);
        if tmp.try_exists()? {
            recover_one(db, home, &tmp, id)?;
        }
    }
    Ok(())
}
