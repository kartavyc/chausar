//! Coordinate installation changes across callers and engines using the same home.

use chausar_kernel::{Code, Ctx, Error, Result};
use rusqlite::OptionalExtension;
use std::fs::{File, TryLockError};

pub(super) fn existing(c: &Ctx, id: &str, write: bool) -> Result<File> {
    lock_existing(c, id, write, false)
}

pub(super) fn recover(c: &Ctx, id: &str, write: bool) -> Result<File> {
    lock_existing(c, id, write, true)
}

fn lock_existing(c: &Ctx, id: &str, write: bool, recovering: bool) -> Result<File> {
    let ws = c.workspace()?;
    // Check ownership before creating a lock file or reporting a busy installation.
    let revision = || {
        c.read(|db| {
            db.query_row(
                "SELECT updated_at, state FROM market_installations WHERE id=?1 AND workspace_id=?2",
                [id, ws],
                |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)),
            )
            .optional()?
            .ok_or_else(|| Error::not_found("installation", id))
        })
    };
    let before = revision()?;
    let file = acquire(c, id, write)?;
    // Another request may have finished while the file was being opened.
    if before != revision()? {
        return Err(stale());
    }
    if before.1 == "changing" && !recovering {
        return Err(Error::new(Code::Conflict, "This playbook has an unfinished version change.")
            .recovery("Open the playbook and review the interrupted change."));
    }
    Ok(file)
}

pub(super) fn stale() -> Error {
    Error::new(Code::Conflict, "This playbook changed after it was reviewed.")
        .recovery("Review the playbook again before trying the change again.")
}

pub(super) fn acquire(c: &Ctx, id: &str, write: bool) -> Result<File> {
    lock_file(c, "playbook-locks", id, write, || {
        Error::new(Code::Conflict, "This playbook is already being changed or reviewed in another request.")
            .recovery("Wait for it to finish, then review the playbook again.")
    })
}

/// Package dependencies can cross the whole workspace. Hold one exclusive lock from
/// before reading the plan through all delegated operations and the final commit.
pub(crate) fn packages(c: &Ctx) -> Result<File> {
    lock_file(c, "market-locks", c.workspace()?, true, || {
        Error::conflict("Another package change is in progress in this workspace.")
            .recovery("Wait for it to finish, then review the package again.")
    })
}

fn lock_file(c: &Ctx, folder: &str, id: &str, write: bool, busy: impl FnOnce() -> Error) -> Result<File> {
    let dir = c.k.home().dir(folder)?;
    let file = File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(dir.join(crate::catalog::package::sha256(id)))?;
    // Leave the empty file in place. Unlinking it could let another caller lock a new inode
    // while an open handle still holds the old one. The OS releases the lock on exit.
    let locked = if write { file.try_lock() } else { file.try_lock_shared() };
    match locked {
        Ok(()) => Ok(file),
        Err(TryLockError::WouldBlock) => Err(busy()),
        Err(TryLockError::Error(e)) => Err(e.into()),
    }
}
