//! The sidecar has already rejected this database (exit 4). Only its normal
//! startup check can clear that verdict. Never open SQLite here: even a
//! read-only connection can create shared memory alongside a WAL.
use std::fs;
use std::io;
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
    shm: Option<Stamp>,
    journal: Option<Stamp>,
}

impl Snapshot {
    pub fn read(home: &Path) -> Option<Self> {
        let database = stamp(fs::symlink_metadata(home.join(DATABASE)).ok()?).ok()?;
        let sidecar = |name: &str| match fs::symlink_metadata(home.join(name)) {
            Ok(meta) => Some(Some(stamp(meta).ok()?)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Some(None),
            Err(_) => None,
        };
        Some(Self {
            database,
            wal: sidecar("chausar.sqlite-wal")?,
            shm: sidecar("chausar.sqlite-shm")?,
            journal: sidecar("chausar.sqlite-journal")?,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Finding {
    Unavailable,
    Changed,
    InvalidHeader,
    Healthy,
    Busy,
    Pending,
    Damaged,
}

impl Finding {
    pub fn offers_recovery(self) -> bool {
        matches!(self, Self::Damaged | Self::InvalidHeader)
    }
}

pub fn interrupted(home: &Path) -> bool {
    ["restoring.json", "restore-request.json"].iter().any(
        |name| !matches!(home.join(name).symlink_metadata(), Err(e) if e.kind() == io::ErrorKind::NotFound),
    )
}

pub fn inspect(home: &Path, failed: Option<Snapshot>, check: impl FnOnce() -> Option<i32>) -> Finding {
    if interrupted(home) {
        return Finding::Pending;
    }
    let Some(current) = Snapshot::read(home) else { return Finding::Unavailable };
    if Some(current) != failed {
        return Finding::Changed;
    }
    let code = check();
    if !can_replace(home, failed) {
        return Finding::Changed;
    }
    // Only known outcomes from the bundled sidecar. No paths, SQL, rows,
    // diagnostic strings or output from another build enter the dialog.
    match code {
        Some(0) => Finding::Healthy,
        Some(3) => Finding::Busy,
        Some(4) => Finding::Damaged,
        Some(6) => Finding::Pending,
        Some(7) => Finding::InvalidHeader,
        _ => Finding::Unavailable,
    }
}

pub fn can_replace(home: &Path, failed: Option<Snapshot>) -> bool {
    !interrupted(home) && failed.is_some() && Snapshot::read(home) == failed
}

#[derive(Default)]
pub enum Phase {
    #[default]
    Running,
    Retrying(bool),
    Reviewing,
    Later(Option<Snapshot>),
}

impl Phase {
    // A tray click can only bring back a deferred review. One worker owns
    // the prompt and any subsequent action until it returns.
    pub fn begin(&mut self, from_tray: bool) -> Option<Self> {
        match (&*self, from_tray) {
            (Self::Running | Self::Retrying(_), false) | (Self::Later(_), true) => {
                Some(std::mem::replace(self, Self::Reviewing))
            }
            _ => None,
        }
    }
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
