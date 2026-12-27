//! Files that another part keeps exactly as they were made: the paper of an issued invoice or credit
//! note (Money records each one as a `document_file`). Such a file does not go to the trash, is not
//! written over, moved or deleted for good, so what was sent to a customer is what is on file years
//! later. It stops being kept when the record that names it is erased, which is what the law's
//! erasure does; nothing else lifts it. Without Money's table nothing is kept.

use crate::model::File;
use chausar_kernel::{Code, Error, Result};
use rusqlite::Connection;

fn kept(c: &Connection, ws: &str, file_id: &str) -> bool {
    c.query_row(
        "SELECT 1 FROM objects WHERE workspace_id=?1 AND type='document_file' AND json_extract(fields,'$.file_id')=?2 LIMIT 1",
        rusqlite::params![ws, file_id],
        |_| Ok(()),
    )
    .is_ok()
}

fn refusal(path: &str) -> Error {
    Error::new(
        Code::NotAllowedNow,
        format!("{path} is an issued invoice or credit note, kept exactly as it was issued."),
    )
    .recovery("To correct an invoice, issue a credit note. A copy of the file can be made and changed.")
}

/// Refuse when any of these files is kept.
pub fn refuse_any(c: &Connection, files: &[File]) -> Result<()> {
    for f in files {
        if kept(c, &f.workspace_id, &f.id) {
            return Err(refusal(&f.path));
        }
    }
    Ok(())
}

/// Refuse when the live file at this path (by its case-folded key) is kept.
pub fn refuse_key(c: &Connection, ws: &str, key: &str, path: &str) -> Result<()> {
    let id: Option<String> = c
        .query_row(
            "SELECT id FROM files WHERE workspace_id=?1 AND key=?2 AND state='live'",
            rusqlite::params![ws, key],
            |r| r.get(0),
        )
        .ok();
    match id {
        Some(id) if kept(c, ws, &id) => Err(refusal(path)),
        _ => Ok(()),
    }
}
