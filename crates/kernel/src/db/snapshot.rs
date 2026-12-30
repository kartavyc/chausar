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
    // Share snapshots predate layout grants. Preserve their contents, access
    // protection and revocation, but never restore authority to publish changes.
    if db.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('dashboard_shares','main')
         WHERE name='follow_scope')",
        [],
        |row| row.get::<_, bool>(0),
    )? {
        cleared += db.execute(
            "UPDATE main.dashboard_shares SET follow_scope=NULL,follow_guard=NULL,follow_receipt=NULL
             WHERE follow_scope IS NOT NULL OR follow_guard IS NOT NULL OR follow_receipt IS NOT NULL",
            [],
        )?;
    }
    Ok(cleared)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pre_layout_backup_can_still_open_and_an_unchanged_restore_drops_grants() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(
            "CREATE TABLE dashboard_shares(token_hash TEXT PRIMARY KEY,html TEXT,revoked_at INTEGER);
             INSERT INTO dashboard_shares VALUES('page','saved',NULL);",
        )
        .unwrap();
        assert_eq!(clear_local_snapshot_state(&db).unwrap(), 0);
        db.execute_batch(
            "ALTER TABLE dashboard_shares ADD COLUMN follow_scope TEXT;
             ALTER TABLE dashboard_shares ADD COLUMN follow_guard TEXT;
             ALTER TABLE dashboard_shares ADD COLUMN follow_receipt TEXT;
             UPDATE dashboard_shares SET follow_scope='layout',follow_guard='old',follow_receipt='old';",
        )
        .unwrap();
        assert_eq!(clear_local_snapshot_state(&db).unwrap(), 1);
        assert_eq!(clear_local_snapshot_state(&db).unwrap(), 0);
        let kept: bool = db
            .query_row(
                "SELECT html='saved' AND revoked_at IS NULL AND follow_scope IS NULL
             AND follow_guard IS NULL AND follow_receipt IS NULL
             FROM dashboard_shares WHERE token_hash='page'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert!(kept);
    }
}
