use crate::vault::{MAIL_REPLY_PREFIX, clear_browser_saved_signins};
use rusqlite::backup::{Backup, StepResult};
use rusqlite::{Connection, Error, ffi};
use std::path::Path;

/// Capture a consistent SQLite snapshot and write only the filtered, compacted result.
pub fn snapshot_to(source: &Connection, path: &Path) -> rusqlite::Result<()> {
    // An empty path gives SQLite a private temporary database it deletes on close. Only the
    // scrubbed database is ever written to the named backup, even if the process stops mid-copy.
    let mut scratch = Connection::open("")?;
    match Backup::new(source, &mut scratch)?.step(-1)? {
        StepResult::Done => {}
        StepResult::Busy => return Err(Error::SqliteFailure(ffi::Error::new(ffi::SQLITE_BUSY), None)),
        StepResult::Locked => return Err(Error::SqliteFailure(ffi::Error::new(ffi::SQLITE_LOCKED), None)),
        _ => return Err(Error::SqliteFailure(ffi::Error::new(ffi::SQLITE_ERROR), None)),
    }
    clear_local_snapshot_state(&scratch)?;
    // Compaction also discards freed pages from older writes that may contain sealed sign-ins.
    scratch.execute("VACUUM INTO ?", [path.to_string_lossy()])?;
    Ok(())
}

/// A backup does not represent an uninterrupted editor or approval history.
/// Apply to the scratch copy, legacy restores and a detected rollback. Explicit
/// restore must do this even when no event was emitted since the last backup.
pub fn clear_local_snapshot_state(db: &Connection) -> rusqlite::Result<usize> {
    let has = |table: &str| {
        db.query_row(
            "SELECT EXISTS(SELECT 1 FROM main.sqlite_schema WHERE type='table' AND name=?)",
            [table],
            |row| row.get::<_, bool>(0),
        )
    };
    let mut cleared = clear_browser_saved_signins(db)?;
    if has("inbox_mail_recovery")? {
        cleared += db.execute("DELETE FROM main.inbox_mail_recovery", [])?;
    }
    if has("secrets")? {
        cleared +=
            db.execute("DELETE FROM main.secrets WHERE name GLOB ?", [format!("{MAIL_REPLY_PREFIX}*")])?;
    }
    if has("settings")? {
        cleared += db.execute("DELETE FROM main.settings WHERE key GLOB 'account:primary-pool:*'", [])?;
    }
    Ok(cleared)
}
