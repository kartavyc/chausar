//! The sidecar has already rejected this database (exit 4). Only its normal
//! startup check can clear that verdict. Never open SQLite here: even a
//! read-only connection can create shared memory alongside a WAL.
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::Path;
use std::time::SystemTime;

const DATABASE: &str = "chausar.sqlite";

#[derive(Clone, Copy, Debug, PartialEq)]
struct Stamp {
    length: u64,
    modified: SystemTime,
    #[cfg(unix)]
    inode: u64,
}

fn stamp(meta: fs::Metadata) -> io::Result<Stamp> {
    #[cfg(windows)]
    if std::os::windows::fs::MetadataExt::file_attributes(&meta) & 0x440 != 0 {
        // Device or reparse point.
        return Err(io::ErrorKind::InvalidInput.into());
    }
    if !meta.is_file() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    Ok(Stamp {
        length: meta.len(),
        modified: meta.modified()?,
        #[cfg(unix)]
        inode: std::os::unix::fs::MetadataExt::ino(&meta),
    })
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Snapshot {
    database: Stamp,
    wal: Option<Stamp>,
}

impl Snapshot {
    pub fn read(home: &Path) -> Option<Self> {
        let database = stamp(fs::symlink_metadata(home.join(DATABASE)).ok()?).ok()?;
        let wal = match fs::symlink_metadata(home.join("chausar.sqlite-wal")) {
            Ok(wal) => Some(stamp(wal).ok()?),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(_) => return None,
        };
        Some(Self { database, wal })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Finding {
    Unavailable,
    Changed,
    InvalidHeader,
    Recognized,
}

fn open_database(home: &Path) -> io::Result<File> {
    let mut options = File::options();
    // As in the desktop's file importer, avoid following a swapped link or
    // waiting on a FIFO between the path check and the opened-file check.
    #[cfg(any(
        target_os = "macos",
        all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64"))
    ))]
    {
        use std::os::unix::fs::OpenOptionsExt;
        #[cfg(target_os = "macos")]
        options.custom_flags(0x0100 | 0x0004); // O_NOFOLLOW | O_NONBLOCK
        #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
        options.custom_flags(0x2_0000 | 0x0800);
        #[cfg(all(target_os = "linux", target_arch = "aarch64"))]
        options.custom_flags(0x8000 | 0x0800);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(0x0020_0000); // FILE_FLAG_OPEN_REPARSE_POINT
    }
    options.read(true).open(home.join(DATABASE))
}

pub fn inspect(home: &Path, failed: Option<Snapshot>) -> Finding {
    let Some(current) = Snapshot::read(home) else { return Finding::Unavailable };
    if Some(current) != failed {
        return Finding::Changed;
    }
    let Ok(mut file) = open_database(home) else { return Finding::Unavailable };
    if file.metadata().and_then(stamp).ok() != Some(current.database) {
        return Finding::Changed;
    }
    let mut header = [0; 16];
    let result = file.read_exact(&mut header);
    match result {
        Ok(()) if header == *b"SQLite format 3\0" => Finding::Recognized,
        Ok(()) => Finding::InvalidHeader,
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => Finding::InvalidHeader,
        Err(_) => Finding::Unavailable,
    }
}

pub fn can_replace(home: &Path, failed: Option<Snapshot>) -> bool {
    failed.is_some() && Snapshot::read(home) == failed
}

#[derive(Default)]
pub enum Phase {
    #[default]
    Running,
    Reviewing,
    Later(Option<Snapshot>),
}

impl Phase {
    // A tray click can only bring back a deferred review. One worker owns
    // the prompt and any subsequent action until it returns.
    pub fn begin(&mut self, from_tray: bool) -> Option<Self> {
        match (&*self, from_tray) {
            (Self::Running, false) | (Self::Later(_), true) => Some(std::mem::replace(self, Self::Reviewing)),
            _ => None,
        }
    }
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
