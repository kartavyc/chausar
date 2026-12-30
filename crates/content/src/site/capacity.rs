//! Host-wide publication count and storage. A limit never disables a live site.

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
    pub limit: WebsiteLimit,
    /// Whether the disk has room, independent of the owner’s limit.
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
    Ok(SiteHosting { sites, bytes, disk_free: free, room: fits(free, 0), limit: limit(db)? })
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

// Generic settings operations cannot write the experiments namespace.
// This lives on the host, so an imported workspace never raises its limit.
const KEY: &str = "experiments.sites.live_limit";

#[derive(Debug, Clone, PartialEq, Serialize, serde::Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WebsiteLimit {
    pub revision: String,
    #[serde(deserialize_with = "serde::Deserialize::deserialize")]
    pub maximum: Option<u32>,
}

fn limit(db: &Connection) -> Result<WebsiteLimit> {
    Ok(chausar_kernel::base::setting(db, KEY)?
        .map(serde_json::from_value)
        .transpose()?
        .unwrap_or_else(|| WebsiteLimit { revision: "initial".into(), maximum: None }))
}

pub(super) fn available(db: &Connection) -> Result<()> {
    if let Some(maximum) = limit(db)?.maximum {
        let live: u32 =
            db.query_row("SELECT count(*) FROM sites_publications WHERE token_hash IS NOT NULL", [], |r| {
                r.get(0)
            })?;
        if live >= maximum {
            return Err(Error::new(Code::NotAllowedNow, "This server has reached its website limit.")
                .recovery("Take a website offline or ask the owner to raise the limit."));
        }
    }
    Ok(())
}

pub(super) fn register(s: &mut chausar_kernel::Setup) {
    use chausar_kernel::{Effect, Op, base, new_id};
    s.ops.add(
        Op::new(Effect::Admin, "sites.set_hosting_limit", "Set the server’s website limit")
            .ui_only()
            .owner_only(),
        |c: Ctx, i: WebsiteLimit| async move {
            if !c.is_host_owner()
                || c.is_local_script()
                || c.model_request().is_some()
                || c.approval().is_some()
            {
                return Err(Error::new(
                    Code::Denied,
                    "Only the owner on this server can change the website limit.",
                ));
            }
            c.write(|tx| {
                if limit(tx)?.revision != i.revision {
                    return Err(Error::conflict("The website limit changed. Check it again."));
                }
                let next = WebsiteLimit { revision: new_id("limit"), maximum: i.maximum };
                base::set_setting(tx, KEY, &serde_json::to_value(&next)?)?;
                Ok(next)
            })
        },
    );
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
