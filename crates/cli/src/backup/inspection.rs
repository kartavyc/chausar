//! Desktop safe mode has no running kernel. The only inspection output is
//! an exit code. In particular SQLite errors can contain private schema text.
use super::{DB, RESTORING};
use crate::daemon;
use chausar_kernel::rusqlite::{self, Connection, ErrorCode, OpenFlags};
use std::fs::{self, File, TryLockError};
use std::io::{self, Read};
use std::path::Path;
use std::time::Duration;

// Kept in step with desktop/database_recovery/check.rs. Unknown codes,
// including clap failures from an older sidecar, never authorize replacement.
#[derive(Clone, Copy, PartialEq)]
#[repr(i32)]
pub enum Finding {
    Healthy = 0,
    Busy = 3,
    Damaged = 4,
    Unavailable = 5,
    Pending = 6,
    InvalidHeader = 7,
}

pub(crate) fn size(path: &Path) -> Result<Option<u64>, Finding> {
    match path.symlink_metadata() {
        Ok(m) if m.is_file() => {
            #[cfg(windows)]
            if std::os::windows::fs::MetadataExt::file_attributes(&m) & 0x440 != 0 {
                return Err(Finding::Unavailable);
            }
            Ok(Some(m.len()))
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        _ => Err(Finding::Unavailable),
    }
}

pub fn check(home: &Path) -> Finding {
    // daemon::lock creates the lock file and clears stale engine metadata.
    // A check must do neither, even on an empty or read-only home.
    let path = home.join(daemon::LOCK);
    let lock = match size(&path) {
        Ok(Some(_)) => {
            let Ok(file) = open_file(&path) else { return Finding::Unavailable };
            match file.try_lock_shared() {
                Ok(()) => Some(file),
                Err(TryLockError::WouldBlock) => return Finding::Busy,
                Err(_) => return Finding::Unavailable,
            }
        }
        Ok(None) => None,
        Err(finding) => return finding,
    };
    inspect(home, lock.is_some()).err().unwrap_or(Finding::Healthy)
}

pub(super) fn inspect(home: &Path, stopped: bool) -> Result<(), Finding> {
    if size(&home.join(RESTORING))?.is_some() || size(&home.join(crate::restore::REQUEST))?.is_some() {
        return Err(Finding::Pending);
    }
    let db = home.join(DB);
    let Some(length) = size(&db)? else { return Err(Finding::Unavailable) };
    let wal = size(&home.join(format!("{DB}-wal")))?;
    let shm = size(&home.join(format!("{DB}-shm")))?;
    if size(&home.join(format!("{DB}-journal")))?.is_some() {
        return Err(Finding::Pending);
    }
    let mut header = [0; 20];
    let mut file = open_file(&db).map_err(|_| Finding::Unavailable)?;
    if length < 100 {
        return Err(Finding::InvalidHeader);
    }
    file.read_exact(&mut header).map_err(|_| Finding::Unavailable)?;
    if !header.starts_with(b"SQLite format 3\0") {
        return Err(Finding::InvalidHeader);
    }
    // Even read-only SQLite can create a WAL or shared memory. Use immutable
    // only on a stopped, checkpointed WAL database. Ordinary databases keep
    // SQLite's own lock checks, including an exclusive lock held by another app.
    let mode = if header[18..] == [1, 1] && wal.unwrap_or(0) == 0 {
        "readonly_shm=1"
    } else if stopped && wal.unwrap_or(0) == 0 {
        "immutable=1"
    } else if wal.is_some() && shm.is_some() {
        "readonly_shm=1"
    } else {
        return Err(Finding::Pending);
    };
    let parent = home.canonicalize().map_err(|_| Finding::Unavailable)?;
    let mut uri = reqwest::Url::from_file_path(parent.join(DB)).map_err(|_| Finding::Unavailable)?;
    uri.set_query(Some(mode));
    Err(match integrity(uri.as_str()) {
        Ok(true) => return Ok(()),
        Ok(false) => Finding::Damaged,
        Err(e) => match e.sqlite_error_code() {
            Some(ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked) => Finding::Busy,
            Some(ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase) => Finding::Damaged,
            _ => Finding::Unavailable,
        },
    })
}

fn integrity(uri: &str) -> rusqlite::Result<bool> {
    let db = Connection::open_with_flags(
        uri,
        OpenFlags::SQLITE_OPEN_READ_ONLY
            | OpenFlags::SQLITE_OPEN_URI
            | OpenFlags::SQLITE_OPEN_NOFOLLOW
            | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    db.busy_timeout(Duration::from_millis(250))?;
    db.execute_batch("PRAGMA trusted_schema=OFF; PRAGMA query_only=ON; PRAGMA temp_store=MEMORY;")?;
    db.query_row("PRAGMA integrity_check(1)", [], |row| Ok(row.get_ref(0)?.as_str()? == "ok"))
}

pub enum Action {
    Restore,
    Fresh,
}

/// Called only after an explicit choice. Check again with the exclusive
/// engine lock held through the existing journalled restore or move aside.
pub fn recover(home: &Path, action: Action) -> i32 {
    let Ok(daemon::Locked::Mine(_lock)) = daemon::lock(home) else { return Finding::Busy as i32 };
    recover_locked(home, action)
}

pub(super) fn recover_locked(home: &Path, action: Action) -> i32 {
    match inspect(home, true) {
        Err(Finding::Damaged | Finding::InvalidHeader) => {}
        Err(Finding::Busy) => return Finding::Busy as i32,
        _ => return Finding::Unavailable as i32,
    }
    match action {
        Action::Restore => {
            let Some(backup) = super::latest(home) else { return 8 };
            return restored(home, super::restore_locked(home, &backup.dir));
        }
        Action::Fresh => {
            if super::set_aside(home, "damaged").is_err() {
                return 9;
            }
            let _ = fs::remove_file(home.join(super::DAMAGED));
        }
    }
    0
}

pub(super) fn restored(home: &Path, result: anyhow::Result<std::path::PathBuf>) -> i32 {
    if let Err(error) = result {
        // A failure between renames can leave the database in replaced/.
        // Roll the journal back before offering another check.
        if home.join(RESTORING).exists() && matches!(super::recover(home), Ok(Some(true))) {
            return 0;
        }
        // The normal restore checks need to read workspace move
        // history. Never bypass them when the file is unreadable.
        if let Some(e) = error.downcast_ref::<rusqlite::Error>()
            && matches!(e.sqlite_error_code(), Some(ErrorCode::NotADatabase | ErrorCode::DatabaseCorrupt))
        {
            return 10;
        }
        return 9;
    }
    0
}

fn open_file(path: &Path) -> io::Result<File> {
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
    options.read(true).open(path)
}
