//! The bytes the database names, copied into a backup next to it and brought back with it.
//!
//! What is copied, as `<backup>/data/<tree>/…`, is every tree of the home whose files a record
//! points at: the workspaces' files, every earlier version of them, content assets (pictures,
//! video, sound, renders), message attachments and kept recordings. What is never copied: the
//! engine key, `owner.token`, `programs/` (Chausar's own Codex folder and other programs' sign-ins),
//! `browser/` (sign-ins), downloadable tools (`content/tools`: ffmpeg, the whisper model), working
//! and temporary folders, logs, and folders the owner linked from elsewhere on this computer.
//!
//! A file unchanged since the previous backup (same size and time) is taken from that backup,
//! never from the live folder: agents' commands may edit live files in place, and a hard link to
//! a live file would change the backup with it. On macOS `std::fs::copy` clones, so a copy costs
//! no space until one side changes; elsewhere the unchanged file is hard-linked from the previous
//! backup. Symbolic links are skipped, never followed, so nothing outside these trees is read.

use anyhow::{Context, anyhow, bail};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::Write;
use std::path::{Component, Path, PathBuf};

/// The trees of the home that are part of a backup, as paths below the home.
pub const TREES: [&str; 5] = ["files", "blobs", "content/blobs", "inbox", "voice/kept"];
/// Inside a backup: the copied trees, and the list of every file in them.
pub const DATA: &str = "data";
pub const LISTING: &str = "files.list";
/// Files being written are named so; they are not finished and are left out.
const TEMP_PREFIX: &str = ".chausar-";

/// What the manifest says about the files in a backup.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Summary {
    pub count: u64,
    pub bytes: u64,
    /// SHA-256 of the listing file, which holds each file's own SHA-256.
    pub sha256: String,
    pub trees: Vec<String>,
    /// Symbolic links found and left out.
    #[serde(default)]
    pub links_skipped: u64,
}

/// One line of the listing.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Entry {
    /// Below the home, `/`-separated, starting with one of `TREES`.
    p: String,
    /// `None` for a folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    sha: Option<String>,
    #[serde(default)]
    size: u64,
    /// Modified time, ms since 1970.
    #[serde(default)]
    mtime: i64,
}

/// There is not enough room on the disk. Its text is what the owner reads.
#[derive(Debug)]
pub struct NoRoom(pub String);
impl std::fmt::Display for NoRoom {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for NoRoom {}

pub fn is_full(e: &std::io::Error) -> bool {
    matches!(e.kind(), std::io::ErrorKind::StorageFull | std::io::ErrorKind::QuotaExceeded)
        || e.raw_os_error() == Some(28)
}

#[cfg(test)]
thread_local! {
    /// Bytes the "disk" takes before it is full, for tests.
    pub static ROOM: std::cell::Cell<u64> = const { std::cell::Cell::new(u64::MAX) };
}
fn take_room(_n: u64) -> std::io::Result<()> {
    #[cfg(test)]
    {
        let left = ROOM.with(|r| r.get());
        if _n > left {
            return Err(std::io::Error::from(std::io::ErrorKind::StorageFull));
        }
        ROOM.with(|r| r.set(left - _n));
    }
    Ok(())
}

fn mtime_ms(m: &std::fs::Metadata) -> i64 {
    m.modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}
fn set_mtime(p: &Path, ms: i64) {
    if ms <= 0 {
        return;
    }
    let t = std::time::UNIX_EPOCH + std::time::Duration::from_millis(ms as u64);
    if let Ok(f) = std::fs::File::options().write(true).open(p) {
        let _ = f.set_modified(t);
    }
}

/// A listed path, checked part by part: one of the trees, then plain names only.
fn checked(p: &str) -> anyhow::Result<PathBuf> {
    let path = Path::new(p);
    let ok = TREES.iter().any(|t| p == *t || p.starts_with(&format!("{t}/")))
        && path.components().all(|c| matches!(c, Component::Normal(_)))
        && !p.contains('\\');
    if !ok {
        bail!("the backup's list of files names a place outside the data: {p}");
    }
    Ok(path.to_path_buf())
}

/// Walk one tree, folders before what is in them. Symbolic links and unfinished files are left out.
fn walk(
    home: &Path,
    tree: &str,
    out: &mut Vec<(String, std::fs::Metadata)>,
    links: &mut u64,
) -> anyhow::Result<()> {
    let root = home.join(tree);
    let Ok(meta) = std::fs::symlink_metadata(&root) else { return Ok(()) };
    if !meta.is_dir() {
        if meta.file_type().is_symlink() {
            *links += 1;
        }
        return Ok(());
    }
    let mut stack = vec![(root, tree.to_string())];
    while let Some((dir, rel)) = stack.pop() {
        let mut names: Vec<_> = std::fs::read_dir(&dir)
            .with_context(|| format!("could not read {}", dir.display()))?
            .flatten()
            .collect();
        names.sort_by_key(|e| e.file_name());
        for e in names {
            let Some(name) = e.file_name().to_str().map(str::to_string) else {
                tracing::warn!(path = %e.path().display(), "a file name that is not text was left out of the backup");
                continue;
            };
            if name.starts_with(TEMP_PREFIX) {
                continue;
            }
            let m = std::fs::symlink_metadata(e.path())?;
            let child = format!("{rel}/{name}");
            if m.file_type().is_symlink() {
                *links += 1;
            } else if m.is_dir() {
                out.push((child.clone(), m));
                stack.push((e.path(), child));
            } else if m.is_file() {
                out.push((child, m));
            }
        }
    }
    Ok(())
}

fn read_listing(dir: &Path) -> anyhow::Result<(Vec<Entry>, String)> {
    let bytes = std::fs::read(dir.join(LISTING)).context("the backup's list of files is missing")?;
    let sum = super::sha256_bytes(&bytes);
    let mut out = vec![];
    for line in bytes.split(|b| *b == b'\n').filter(|l| !l.is_empty()) {
        out.push(serde_json::from_slice(line).context("the backup's list of files is damaged")?);
    }
    Ok((out, sum))
}

/// Copy the trees of `home` into the backup folder `dir`, taking what did not change from
/// `previous` (the last backup that has files). Checks the room first.
pub fn copy(home: &Path, dir: &Path, previous: Option<&Path>, db_bytes: u64) -> anyhow::Result<Summary> {
    let before: HashMap<String, Entry> = previous
        .and_then(|p| read_listing(p).ok())
        .map(|(l, _)| l.into_iter().map(|e| (e.p.clone(), e)).collect())
        .unwrap_or_default();
    let mut found = vec![];
    let mut links = 0;
    for t in TREES {
        walk(home, t, &mut found, &mut links)?;
    }
    if links > 0 {
        tracing::warn!(links, "symbolic links in the data were left out of the backup");
    }
    // What is unchanged comes from the previous backup; on macOS a copy is a clone and takes no room.
    let same = |rel: &str, m: &std::fs::Metadata| -> Option<(PathBuf, &Entry)> {
        let e = before.get(rel)?;
        let src = previous?.join(DATA).join(rel);
        let sm = std::fs::symlink_metadata(&src).ok()?;
        (e.sha.is_some() && e.size == m.len() && e.mtime == mtime_ms(m) && sm.is_file() && sm.len() == e.size)
            .then_some((src, e))
    };
    let new_bytes: u64 = if cfg!(target_os = "macos") {
        0
    } else {
        found.iter().filter(|(r, m)| m.is_file() && same(r, m).is_none()).map(|(_, m)| m.len()).sum()
    };
    if let Some(free) = crate::daemon::free_space(home) {
        let need = db_bytes.saturating_mul(2) + new_bytes + crate::daemon::LOW_DISK / 4;
        if free < need {
            return Err(anyhow!(NoRoom(format!(
                "There is not enough free space on the disk for a backup: {} MB free, about {} MB needed. Nothing of this backup was kept. Free some space and try again.",
                free / 1_000_000,
                need / 1_000_000
            ))));
        }
    }
    let data = dir.join(DATA);
    std::fs::create_dir_all(&data)?;
    let mut listing = Vec::new();
    let (mut count, mut bytes) = (0u64, 0u64);
    let full = |e: std::io::Error| -> anyhow::Error {
        if is_full(&e) {
            anyhow!(NoRoom(
                "The disk became full while the backup was being made. Nothing of this backup was kept. Free some space and try again."
                    .into()
            ))
        } else {
            anyhow::Error::from(e)
        }
    };
    for (rel, m) in &found {
        let dst = data.join(rel);
        if m.is_dir() {
            std::fs::create_dir_all(&dst).map_err(full)?;
            listing.push(Entry { p: rel.clone(), sha: None, size: 0, mtime: 0 });
            continue;
        }
        if let Some(parent) = dst.parent() {
            std::fs::create_dir_all(parent).map_err(full)?;
        }
        let entry = match same(rel, m) {
            Some((src, e)) => {
                take_room(if cfg!(target_os = "macos") { 0 } else { e.size }).map_err(full)?;
                let linked = !cfg!(target_os = "macos") && std::fs::hard_link(&src, &dst).is_ok();
                if !linked {
                    std::fs::copy(&src, &dst).map_err(full)?;
                }
                e.clone()
            }
            None => {
                take_room(m.len()).map_err(full)?;
                std::fs::copy(home.join(rel), &dst).map_err(full)?;
                // The digest is of the copy, which is what will come back.
                let sha = super::sha256_file(&dst)?;
                let size = std::fs::metadata(&dst)?.len();
                Entry { p: rel.clone(), sha: Some(sha), size, mtime: mtime_ms(m) }
            }
        };
        count += 1;
        bytes += entry.size;
        listing.push(entry);
    }
    let mut text = Vec::new();
    for e in &listing {
        serde_json::to_writer(&mut text, e)?;
        text.push(b'\n');
    }
    let mut f = std::fs::File::create(dir.join(LISTING)).map_err(full)?;
    f.write_all(&text).map_err(full)?;
    f.sync_all().map_err(full)?;
    Ok(Summary {
        count,
        bytes,
        sha256: super::sha256_bytes(&text),
        trees: TREES.iter().map(|t| t.to_string()).collect(),
        links_skipped: links,
    })
}

/// Every listed file is in the backup, unchanged.
pub fn verify(dir: &Path, s: &Summary) -> anyhow::Result<()> {
    let (listing, sum) = read_listing(dir)?;
    if sum != s.sha256 {
        bail!("the backup's list of files has changed since it was made; it cannot be trusted");
    }
    let mut count = 0;
    let mut bytes = 0_u64;
    let data = dir.join(DATA);
    for e in &listing {
        let p = data.join(checked(&e.p)?);
        for parent in p.ancestors().skip(1).take_while(|p| *p != dir) {
            if !parent.symlink_metadata().is_ok_and(|m| m.is_dir()) {
                bail!("the backup's copy of {} has an unavailable folder", e.p);
            }
        }
        let m = std::fs::symlink_metadata(&p).ok();
        match (&e.sha, m) {
            (None, Some(m)) if m.is_dir() => {}
            (Some(sha), Some(m)) if m.is_file() => {
                count += 1;
                bytes = bytes.checked_add(m.len()).context("the backup's size is invalid")?;
                if m.len() != e.size || &super::sha256_file(&p)? != sha {
                    bail!("the backup's copy of {} has changed since it was made", e.p);
                }
            }
            _ => bail!("the backup's copy of {} is missing", e.p),
        }
    }
    if count != s.count || bytes != s.bytes {
        bail!("the backup's file count or size does not match its contents");
    }
    Ok(())
}

/// Copy the backup's trees into `staging` (on the home's disk, so they can be renamed into place),
/// each copy checked against its digest. Every tree gets a folder, empty or not.
pub fn stage(dir: &Path, s: &Summary, staging: &Path) -> anyhow::Result<()> {
    let (listing, sum) = read_listing(dir)?;
    if sum != s.sha256 {
        bail!("the backup's list of files has changed since it was made; it cannot be trusted");
    }
    for t in &s.trees {
        checked(t)?;
        std::fs::create_dir_all(staging.join(t))?;
    }
    for e in &listing {
        let rel = checked(&e.p)?;
        let dst = staging.join(&rel);
        let Some(sha) = &e.sha else {
            std::fs::create_dir_all(&dst)?;
            continue;
        };
        if let Some(parent) = dst.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let src = dir.join(DATA).join(&rel);
        if !std::fs::symlink_metadata(&src).map(|m| m.is_file()).unwrap_or(false) {
            bail!("the backup's copy of {} is missing", e.p);
        }
        // A copy, never a link: the files that come back will be changed, the backup must not be.
        std::fs::copy(&src, &dst).map_err(|e| {
            if is_full(&e) { anyhow!("the disk is full; nothing was changed") } else { e.into() }
        })?;
        if &super::sha256_file(&dst)? != sha {
            bail!(
                "the copy of {} did not match the backup (the disk may be full or failing); nothing was changed",
                e.p
            );
        }
        set_mtime(&dst, e.mtime);
    }
    Ok(())
}
