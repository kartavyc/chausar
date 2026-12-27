//! What a yes covers when a call only points at things: a hash of the exact request. The kernel
//! compares `Facts.content` when an approved call runs, so a prompt, a setting or a file that has
//! changed since the owner said yes stops the call. Nothing hashed here may hold a time, a counter
//! or a random value, or every run would differ from what was approved.

use crate::assets;
use chausar_kernel::Ctx;
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::Path;

/// One hash of an ordered list of parts. Each part is length-prefixed, so moving a character from
/// one part to the next gives a different hash.
pub fn digest(parts: &[String]) -> String {
    let mut h = Sha256::new();
    for p in parts {
        h.update((p.len() as u64).to_le_bytes());
        h.update(p.as_bytes());
    }
    hex::encode(h.finalize())
}

/// The hash of a file's bytes as they are now, read in pieces so a long video is not held in memory.
pub fn file(path: &Path) -> std::io::Result<String> {
    let mut f = std::fs::File::open(path)?;
    let (mut h, mut buf) = (Sha256::new(), vec![0u8; 1 << 20]);
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            return Ok(hex::encode(h.finalize()));
        }
        h.update(&buf[..n]);
    }
}

/// The hash of the file behind a library asset, read from disk now rather than trusted from the
/// record, because a file swapped under an approved call is the attack. A missing asset or file
/// gives a fixed word, so the facts never fail and a later run sees the difference.
pub async fn asset_file(c: &Ctx, id: &str) -> String {
    let Ok((_, path)) = assets::path(c, id) else { return "no such asset".into() };
    tokio::task::spawn_blocking(move || file(&path).unwrap_or_else(|_| "file missing".into()))
        .await
        .unwrap_or_else(|_| "file missing".into())
}
