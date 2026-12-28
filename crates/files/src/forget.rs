//! Forgetting a person in Files. The owner's own files are never changed here: the ones that name
//! the person are listed for the owner to decide. What Chausar made from them is cleared: the
//! search text, version notes, snapshot labels and terminal records and logs.

pub mod drafts;

use chausar_kernel::forget::{Who, scrub, scrub_table, scrub_table_where};
use chausar_kernel::{Forget, Kept, Result, Tx};

pub fn forget(tx: &Tx, f: &Forget) -> Result<Vec<Kept>> {
    let ws = f.workspace_id.as_str();
    // Retained paper is reported by Money. Delete its derived text, even when the
    // index contains only an address or a previous name absent from the erasure request.
    crate::index::clear_papers(tx, Some(ws))?;
    let values = f.values();
    if values.is_empty() {
        return Ok(vec![]);
    }
    let likes: Vec<String> = values.iter().map(|v| format!("%{}%", v.to_lowercase())).collect();
    let any = |col: &str| {
        (0..likes.len()).map(|i| format!("lower({col}) LIKE ?{}", i + 2)).collect::<Vec<_>>().join(" OR ")
    };
    let mut args: Vec<&dyn rusqlite::ToSql> = vec![&ws];
    for l in &likes {
        args.push(l);
    }

    // Files that name them, by name or by what is in them: found before the index is cleared.
    let named: Vec<(String, String)> = {
        let sql = format!(
            "SELECT path, state FROM files WHERE workspace_id=?1 AND state!='purged' AND (({}) OR id IN
               (SELECT file_id FROM files_fts WHERE workspace_id=?1 AND ({}))
               OR id IN (SELECT file_id FROM file_versions WHERE {}))
             ORDER BY state, path",
            any("path"),
            any("body"),
            any("path")
        );
        let mut q = tx.prepare(&sql)?;
        let rows = q.query_map(args.as_slice(), |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    let mut kept: Vec<Kept> = named
        .iter()
        .map(|(path, state)| Kept {
            what: if state == "trashed" { format!("{path}, in the trash") } else { path.clone() },
            why: "Your own file mentions them. Chausar does not change your files; open it to edit it, or delete it for good to remove it and its earlier versions.".into(),
        })
        .collect();

    // What Chausar made: the search text, notes and labels.
    scrub_table(tx, "files_fts", "file_id", &["path", "body"], Some(ws), &values)?;
    // Money's trusted revision marker contains record IDs and is used to verify
    // ownership. It is not an editable note.
    scrub_table_where(
        tx,
        "file_versions",
        "rowid",
        &["note"],
        None,
        &Who::of(&values)?,
        &format!("NOT (by='system:money' AND coalesce(note, '') GLOB '{}*')", drafts::NOTE),
    )?;
    scrub_table(tx, "file_snapshots", "id", &["label"], Some(ws), &values)?;

    // Terminals: their titles and commands, and the output saved for finished ones.
    scrub_table(tx, "terminals", "id", &["title", "command"], Some(ws), &values)?;
    let terms: Vec<(String, String, String)> = {
        let mut q = tx.prepare("SELECT title, state, log_path FROM terminals WHERE workspace_id=?")?;
        let rows = q.query_map([ws], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    for (title, state, log) in terms {
        let Ok(bytes) = std::fs::read(&log) else { continue };
        let text = String::from_utf8_lossy(&bytes);
        let Some(clean) = scrub(&text, &values) else { continue };
        if state == "running" {
            kept.push(Kept {
                what: format!("The terminal \"{title}\", still running"),
                why: "Its output mentions them and it is still writing to it. Close the terminal, then forget them again to clear it.".into(),
            });
        } else {
            std::fs::write(&log, clean)?;
        }
    }
    Ok(kept)
}
