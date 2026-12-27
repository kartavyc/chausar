//! Where a workspace's bytes live, and how they are named in a workspace file.
//!
//! Bytes travel by their SHA-256 only. A name inside a file is never a path on disk: every place
//! is made here, from a checked hash, a checked record id, or a path checked by `relative`.

use chausar_kernel::{Error, Kernel, Result};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

/// Byte stores, by the name used in a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Store {
    /// Every version of every workspace file (`<home>/blobs`).
    Files,
    /// Content assets: pictures, video, sound (`<home>/content/blobs`).
    Content,
    /// Attachments of messages (`<home>/inbox/<message id>/<name>`), carried by hash.
    Inbox,
}
impl Store {
    pub fn name(self) -> &'static str {
        match self {
            Store::Files => "files",
            Store::Content => "content",
            Store::Inbox => "inbox",
        }
    }
    pub fn parse(s: &str) -> Option<Store> {
        [Store::Files, Store::Content, Store::Inbox].into_iter().find(|x| x.name() == s)
    }
}
/// Columns that hold the hash of bytes in a store.
pub const COLUMNS: &[(&str, &str, Store)] = &[
    ("files", "sha256", Store::Files),
    ("file_versions", "sha256", Store::Files),
    ("content_assets", "sha256", Store::Content),
];

pub fn is_sha(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
/// A record id as the engine makes them; anything else is never part of a path.
pub fn is_id(s: &str) -> bool {
    let Some((head, tail)) = s.split_once('_') else { return false };
    (1..=10).contains(&head.len())
        && head.bytes().all(|b| b.is_ascii_lowercase())
        && (6..=64).contains(&tail.len())
        && tail.bytes().all(|b| b.is_ascii_alphanumeric())
}
/// The place of content-addressed bytes in a store (not for `Inbox`).
pub fn blob(k: &Kernel, store: Store, sha: &str) -> Result<PathBuf> {
    if !is_sha(sha) {
        return Err(Error::internal(format!("not a content hash: {sha}")));
    }
    let root = match store {
        Store::Files => k.home().dir("blobs")?,
        Store::Content => k.home().dir("content")?.join("blobs"),
        Store::Inbox => return Err(Error::internal("attachments have no blob store")),
    };
    Ok(root.join(&sha[..2]).join(sha))
}
/// A message's attachment folder, from its checked id.
pub fn attachments(k: &Kernel, message_id: &str) -> Result<PathBuf> {
    if !is_id(message_id) {
        return Err(Error::internal(format!("not a message id: {message_id}")));
    }
    Ok(k.home().root().join("inbox").join(message_id))
}
/// An attachment's own name: one plain file name, as connect writes them.
pub fn plain_name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 255
        && !s.starts_with('.')
        && !s.chars().any(|c| matches!(c, '/' | '\\' | '\0' | ':') || c.is_control())
}
/// A path inside a workspace's Files folder, checked part by part. `None` if it could leave it.
pub fn relative(root: &Path, rel: &str) -> Option<PathBuf> {
    if rel.is_empty() || rel.len() > 4096 || rel.starts_with('/') || rel.contains('\\') || rel.contains('\0')
    {
        return None;
    }
    let mut p = root.to_path_buf();
    for part in rel.split('/') {
        if part.is_empty() || part == "." || part == ".." || part.contains(':') || part.len() > 255 {
            return None;
        }
        p.push(part);
    }
    Some(p)
}
/// Text that names a place on a computer: `/Users/..`, `~/..`, `C:\..`, `\\server\..`, `file:..`.
pub fn is_local_path(s: &str) -> bool {
    let b = s.as_bytes();
    s.starts_with('/')
        || s.starts_with('~')
        || s.starts_with('\\')
        || s.to_ascii_lowercase().starts_with("file:")
        || (b.len() > 2 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/'))
}

/// Copy `from` into `to` while making its SHA-256, at most `limit` bytes. Memory stays flat.
pub fn copy_hashing(from: &mut impl Read, to: &mut impl Write, limit: u64) -> Result<(String, u64)> {
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 256 * 1024];
    let mut n = 0u64;
    loop {
        let got = from.read(&mut buf)?;
        if got == 0 {
            break;
        }
        n += got as u64;
        if n > limit {
            return Err(Error::invalid(
                "A part of this file is larger than it may be, so nothing was brought in.",
            ));
        }
        h.update(&buf[..got]);
        to.write_all(&buf[..got])?;
    }
    Ok((hex::encode(h.finalize()), n))
}
pub fn hash_file(p: &Path) -> Result<(String, u64)> {
    copy_hashing(&mut std::fs::File::open(p)?, &mut std::io::sink(), u64::MAX)
}
/// Put a staged file in its place unless the same bytes are there. Returns whether it was placed.
pub fn place(staged: &Path, at: &Path) -> Result<bool> {
    if at.exists() {
        return Ok(false);
    }
    if let Some(dir) = at.parent() {
        std::fs::create_dir_all(dir)?;
    }
    if std::fs::rename(staged, at).is_err() {
        std::fs::copy(staged, at)?;
    }
    Ok(true)
}
