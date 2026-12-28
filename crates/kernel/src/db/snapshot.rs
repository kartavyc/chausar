use crate::vault::clear_browser_saved_signins;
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
    clear_browser_saved_signins(&scratch)?;
    // Compaction also discards freed pages from older writes that may contain sealed sign-ins.
    scratch.execute("VACUUM INTO ?", [path.to_string_lossy()])?;
    Ok(())
}
