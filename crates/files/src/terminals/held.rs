//! The folder a command runs in, tied to the yes whole (finding 72). Reading the command line cannot
//! settle which file will run: a `cd`, a search path or a script that starts others can all lead
//! somewhere the reading did not follow. So what the owner agrees to includes every file in the
//! folder the command runs in; if any of them differs when the command is about to start, nothing
//! starts. A folder too large to be tied this way is said not to be.

use sha2::{Digest, Sha256};
use std::path::Path;

/// Files looked at, and bytes read, at most.
const FILES_MAX: usize = 5_000;
const BYTES_MAX: u64 = 128 * 1024 * 1024;
/// A file larger than this is tied by its size and time, not its content.
const CONTENT_MAX: u64 = 2 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Folder {
    pub files: usize,
    pub bytes: u64,
    pub sha: String,
    /// Every file was looked at.
    pub whole: bool,
}

pub fn of(dir: &Path) -> Folder {
    let mut h = Sha256::new();
    let (mut files, mut bytes, mut whole, mut read) = (0usize, 0u64, true, 0u64);
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        let mut entries: Vec<_> = rd.filter_map(|e| e.ok()).collect();
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            let p = e.path();
            let rel = p.strip_prefix(dir).unwrap_or(&p).to_string_lossy().to_string();
            // Git's object store is not something a command is started from.
            if rel == ".git/objects" || rel == ".git/logs" {
                continue;
            }
            let Ok(m) = std::fs::symlink_metadata(&p) else { continue };
            if m.is_dir() {
                h.update(format!("d:{rel}\n"));
                stack.push(p);
                continue;
            }
            files += 1;
            if files > FILES_MAX {
                whole = false;
                break;
            }
            use std::os::unix::fs::MetadataExt;
            h.update(format!("f:{rel}:{}:{:o}\n", m.len(), m.mode()));
            if m.file_type().is_symlink() {
                h.update(std::fs::read_link(&p).map(|t| t.to_string_lossy().to_string()).unwrap_or_default());
            } else if m.len() <= CONTENT_MAX && read + m.len() <= BYTES_MAX {
                read += m.len();
                if let Ok(data) = std::fs::read(&p) {
                    h.update(Sha256::digest(&data));
                }
            } else {
                whole = false;
                h.update(format!("{}", m.mtime_nsec() + m.mtime() * 1_000_000_000));
            }
            bytes += m.len();
        }
        if !whole && files > FILES_MAX {
            break;
        }
    }
    Folder { files, bytes, sha: hex::encode(h.finalize()), whole }
}
