//! Files that another part keeps exactly as they were made: the paper of an issued invoice or credit
//! note (Money records each one as a `document_file`). Such a file does not go to the trash, is not
//! written over, moved or deleted for good, so what was sent to a customer is what is on file years
//! later. It stops being kept when the record that names it is erased, which is what the law's
//! erasure does; nothing else lifts it. Without Money's table nothing is kept.

use crate::{model::File, paths::RelPath};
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

/// Money creates issued paper directly under Invoices. Drafts go in a separate folder.
pub(crate) fn writing_paper(actor: &str, path: &RelPath) -> bool {
    actor == "system:money" && path.parent().as_str() == "Invoices"
}

/// A file may be published before Money saves its document_file link. Its first version
/// records the trusted writer and original folder even if the current version changes.
/// The managed link also identifies old files first picked up by the disk watcher.
/// The predicate expects a files row aliased as f.
pub(crate) fn paper_filter(c: &Connection) -> Result<String> {
    const ORIGIN: &str = "EXISTS (SELECT 1 FROM file_versions v WHERE v.file_id=f.id AND v.version=1
        AND v.by='system:money' AND v.path GLOB 'Invoices/*' AND v.path NOT GLOB 'Invoices/*/*')";
    const LINK: &str = "EXISTS (SELECT 1 FROM objects o WHERE o.workspace_id=f.workspace_id
        AND o.type='document_file' AND json_extract(o.fields,'$.file_id')=f.id)";
    let has_objects = c.query_row(
        "SELECT EXISTS (SELECT 1 FROM sqlite_schema WHERE type='table' AND name='objects')",
        [],
        |r| r.get::<_, bool>(0),
    )?;
    Ok(if has_objects { format!("({ORIGIN} OR {LINK})") } else { ORIGIN.into() })
}

pub(crate) fn is_paper(c: &Connection, f: &File) -> Result<bool> {
    let paper = paper_filter(c)?;
    Ok(c.prepare_cached(&format!(
        "SELECT EXISTS (SELECT 1 FROM files f WHERE f.workspace_id=?1 AND f.id=?2 AND {paper})"
    ))?
    .query_row(rusqlite::params![f.workspace_id, f.id], |r| r.get(0))?)
}

pub(crate) fn allow_extraction(c: &Connection, f: &File) -> Result<()> {
    if is_paper(c, f)? {
        return Err(Error::new(
            Code::NotAllowedNow,
            "Open the issued document in Money or Files to review it.",
        ));
    }
    Ok(())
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
