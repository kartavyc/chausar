//! Saved sign-ins have no public events. Their own generation goes forward in the same
//! transaction as the Vault rows and is witnessed separately from the event sequence.

use crate::vault::{browser_saved_signin_glob, clear_browser_saved_signins};
use crate::{Error, Kernel, Result, Tx};
use rusqlite::{Connection, OptionalExtension, params};
use std::path::{Path, PathBuf};

pub(crate) const GENERATION: &str = "engine.browser_signins.generation";
pub(super) const FILE: &str = "mark.saved-signins.generation";

/// Watch the reserved namespace on the engine writer. This includes secure erasure
/// by profile, workspace and account cleanup, and also rolls back with a savepoint.
pub(crate) fn track(db: &Connection) -> Result<()> {
    db.execute_batch(
        "CREATE TEMP TABLE browser_signin_change(dirty INTEGER NOT NULL);
         INSERT INTO browser_signin_change VALUES (0);",
    )?;
    let glob = browser_saved_signin_glob();
    for (action, when) in [
        ("INSERT", format!("new.name GLOB '{glob}'")),
        ("UPDATE", format!("old.name GLOB '{glob}' OR new.name GLOB '{glob}'")),
        ("DELETE", format!("old.name GLOB '{glob}'")),
    ] {
        db.execute_batch(&format!(
            "CREATE TEMP TRIGGER browser_signin_{action} AFTER {action} ON main.secrets
             WHEN {when} BEGIN
                 UPDATE browser_signin_change SET dirty=1 WHERE dirty=0;
             END;"
        ))?;
    }
    Ok(())
}

fn paths(root: &Path) -> impl Iterator<Item = PathBuf> {
    [Some(root.join(FILE)), super::witness_file(root).map(|p| p.with_extension("saved-signins.generation"))]
        .into_iter()
        .flatten()
}

fn write_generation(path: &Path, generation: &[u8], replaced: impl FnOnce()) -> std::io::Result<()> {
    #[cfg(unix)]
    let (parent, new_dir) = {
        let parent = path.parent().expect("generation path has a parent");
        (parent, !parent.exists())
    };
    if let Err(error) = super::write_file(path, generation) {
        let _ = std::fs::remove_file(path.with_extension("tmp"));
        return Err(error);
    }
    replaced();
    #[cfg(unix)]
    {
        sync_dir(parent)?;
        if new_dir && let Some(outer) = parent.parent() {
            sync_dir(outer)?;
        }
    }
    Ok(())
}

#[cfg(unix)]
fn sync_dir(dir: &Path) -> std::io::Result<()> {
    std::fs::File::open(if dir.as_os_str().is_empty() { Path::new(".") } else { dir })?.sync_all()
}

fn invalidate_generation(path: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(path) {
        Ok(()) => {
            #[cfg(unix)]
            sync_dir(path.parent().expect("generation path has a parent"))?;
            Ok(())
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

#[derive(Default)]
pub(crate) struct PendingGeneration {
    next: Option<String>,
    previous: Vec<(PathBuf, Option<Vec<u8>>)>,
}

impl PendingGeneration {
    /// When the transaction is refused after advancing the files, put back
    /// exactly the state that vouched for the still-committed SQLite version.
    pub(crate) fn restore(self) -> Result<()> {
        let mut result = Ok(());
        for (path, previous) in self.previous.into_iter().rev() {
            let restored = match previous {
                Some(bytes) => write_generation(&path, &bytes, || {}),
                None => invalidate_generation(&path),
            };
            if let Err(error) = restored {
                result = Err(mark_error(error));
            }
        }
        result
    }

    pub(crate) fn restore_if_rolled_back(self, db: &Connection) -> Result<()> {
        if let Some(next) = &self.next
            && db.is_autocommit()
            && db
                .query_row("SELECT value FROM settings WHERE key=?", [GENERATION], |row| {
                    row.get::<_, String>(0)
                })
                .optional()
                .is_ok_and(|current| current.as_ref() != Some(next))
        {
            self.restore()?;
        }
        Ok(())
    }
}

fn mark_error(error: std::io::Error) -> Error {
    Error::internal(format!("could not persist the saved sign-in mark: {error}"))
}

fn advance(pending: &mut PendingGeneration, root: &Path, generation: &str) -> Result<()> {
    for path in paths(root) {
        let previous = match std::fs::read(&path) {
            Ok(bytes) => Some(bytes),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(mark_error(e)),
        };
        write_generation(&path, generation.as_bytes(), || {
            pending.previous.push((path.clone(), previous));
        })
        .map_err(mark_error)?;
    }
    Ok(())
}

/// Persist the next generation before SQLite can commit. A crash between the two
/// leaves a mismatch and discards local sign-ins on open. Advancing the file after
/// commit would leave a window where an older copy could resurrect a deletion.
pub(crate) fn before_commit(tx: &Tx, root: &Path) -> Result<PendingGeneration> {
    let mut pending = PendingGeneration::default();
    let dirty: bool =
        tx.prepare_cached("SELECT dirty FROM temp.browser_signin_change")?.query_row([], |r| r.get(0))?;
    if !dirty {
        return Ok(pending);
    }
    tx.execute("UPDATE temp.browser_signin_change SET dirty=0", [])?;
    let generation = uuid::Uuid::new_v4().simple().to_string();
    tx.execute(
        "INSERT INTO settings(key,value,updated_at) VALUES(?,?,?)
         ON CONFLICT(key) DO UPDATE SET value=excluded.value, updated_at=excluded.updated_at",
        params![GENERATION, generation, tx.now],
    )?;
    if let Err(error) = advance(&mut pending, root, &generation) {
        pending.restore()?;
        return Err(error);
    }
    pending.next = Some(generation);
    Ok(pending)
}

/// Trust the rows only when the database and all configured local marks agree.
/// There is no way to distinguish an old install that lacks a mark from a rollback.
pub(super) fn check(k: &Kernel) -> Result<()> {
    k.db().write(|tx| {
        let has_signins: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM secrets WHERE name GLOB ?)",
            [browser_saved_signin_glob()],
            |r| r.get(0),
        )?;
        if !has_signins {
            // A supported restore can install an empty copy with the old generation.
            // Once opened, that generation must never again vouch for rows from a raw copy.
            for path in paths(k.home().root()) {
                invalidate_generation(&path).map_err(|e| {
                    Error::internal(format!("could not invalidate the saved sign-in mark: {e}"))
                })?;
            }
            return Ok(());
        }
        let generation: Option<String> =
            tx.query_row("SELECT value FROM settings WHERE key=?", [GENERATION], |r| r.get(0)).optional()?;
        let matches = generation.is_some_and(|generation| {
            paths(k.home().root()).all(|path| std::fs::read(path).is_ok_and(|v| v == generation.as_bytes()))
        });
        if !matches {
            clear_browser_saved_signins(tx)?;
        }
        Ok(())
    })
}
