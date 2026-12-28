//! What published websites take up on this computer, as measured now. There is no plan or allowance
//! behind these numbers. The one limit is the free space Chausar needs to keep saving work.

use super::render::Files;
use chausar_kernel::rusqlite::{Connection, OptionalExtension, params};
use chausar_kernel::{Code, Ctx, Error, Result};
use chausar_server::resources::{self, LOW_DISK};
use schemars::JsonSchema;
use serde::Serialize;
use std::collections::BTreeSet;

#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct SiteHosting {
    /// Website links that are on, in every workspace on this computer.
    pub sites: i64,
    /// What their files take up. A file used twice in a workspace is stored once and counted once.
    pub bytes: i64,
    /// Free space on the disk that holds them. Empty when it cannot be read.
    pub disk_free: Option<u64>,
    /// Whether another website can be published.
    pub room: bool,
}

pub(super) fn free(c: &Ctx) -> Option<u64> {
    resources::free_space(c.k.home().root())
}

/// A disk that cannot be read is not reported as full.
fn fits(free: Option<u64>, added: u64) -> bool {
    free.is_none_or(|f| f >= LOW_DISK.saturating_add(added))
}

/// Refuse what would leave less space than Chausar needs to keep working.
pub(super) fn room(free: Option<u64>, added: u64) -> Result<()> {
    if fits(free, added) {
        return Ok(());
    }
    Err(Error::new(Code::NotAllowedNow, "There is too little free disk space for another published website.")
        .recovery("Free some space on the computer that runs Chausar, then try again."))
}

/// Counts every workspace, so it is only for the owner of this computer.
pub(super) fn measure(db: &Connection, free: Option<u64>) -> Result<SiteHosting> {
    let sites =
        db.query_row("SELECT count(*) FROM sites_publications WHERE token_hash IS NOT NULL", [], |r| {
            r.get(0)
        })?;
    let bytes = db.query_row(
        "SELECT coalesce(sum(length(f.bytes)),0) FROM (
            SELECT DISTINCT p.workspace_id AS ws, json_extract(e.value,'$.sha') AS sha
            FROM sites_publications p JOIN sites_versions v ON v.id=p.version_id, json_each(v.manifest) e
            WHERE p.token_hash IS NOT NULL
         ) u JOIN sites_files f ON f.workspace_id=u.ws AND f.sha=u.sha",
        [],
        |r| r.get(0),
    )?;
    Ok(SiteHosting { sites, bytes, disk_free: free, room: fits(free, 0) })
}

/// The bytes of a build that are not stored yet.
pub(super) fn to_store(db: &Connection, ws: &str, files: &Files) -> Result<u64> {
    let mut seen = BTreeSet::new();
    let mut added = 0;
    for bytes in files.values() {
        let sha = crate::store::sha256(bytes);
        let kept = db
            .query_row("SELECT 1 FROM sites_files WHERE workspace_id=? AND sha=?", params![ws, sha], |_| {
                Ok(())
            })
            .optional()?
            .is_some();
        if !kept && seen.insert(sha) {
            added += bytes.len() as u64;
        }
    }
    Ok(added)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn space_is_kept_for_chausar_and_an_unread_disk_is_not_called_full() {
        assert!(room(Some(LOW_DISK), 0).is_ok());
        assert!(room(Some(LOW_DISK + 10), 10).is_ok());
        assert!(room(None, u64::MAX).is_ok());
        for (free, added) in [(0, 0), (LOW_DISK - 1, 0), (LOW_DISK + 9, 10), (u64::MAX - 1, u64::MAX)] {
            let e = room(Some(free), added).unwrap_err();
            assert_eq!(e.code, Code::NotAllowedNow);
            assert!(e.recovery.is_some());
        }
    }
}
