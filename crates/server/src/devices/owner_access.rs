//! Owner access belongs to this whole server. The credential on the host computer cannot be given
//! to a teammate, so a team has no owner of its own to transfer. What can be ended safely is the
//! owner access that was paired to other devices. The host always keeps its own.
use super::{Sessions, hash, history, teams};
use chausar_kernel::rusqlite::{Connection, params};
use chausar_kernel::{Code, Ctx, DONE, Effect, Empty, Error, NewEvent, Op, Result, Setup, Tx};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeSet;
use std::sync::Arc;

const ENDED: &str = "owner_access_ended";

#[derive(Serialize, JsonSchema)]
struct OwnerAccessDevice {
    id: String,
    name: String,
    platform: Option<String>,
    created_at: i64,
    last_seen_at: Option<i64>,
}

#[derive(Serialize, JsonSchema)]
struct OwnerAccessInvite {
    id: String,
    name: Option<String>,
    expires_at: i64,
}

#[derive(Serialize, JsonSchema)]
struct OwnerAccessReview {
    revision: String,
    /// Paired devices that can do everything the owner can. The host computer is not one of them.
    devices: Vec<OwnerAccessDevice>,
    /// Unused codes that would give owner access.
    invites: Vec<OwnerAccessInvite>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct EndOwnerAccess {
    revision: String,
    /// The reviewed devices to sign out. The others keep owner access.
    device_ids: BTreeSet<String>,
}

fn host(c: &Ctx) -> Result<()> {
    if c.is_host_owner() {
        Ok(())
    } else {
        Err(Error::new(Code::Denied, "Only the owner on this computer can end owner access."))
    }
}

fn review(db: &Connection, now: i64) -> Result<OwnerAccessReview> {
    let mut q = db.prepare(
        "SELECT id,name,platform,created_at,last_seen_at,handoff_revision FROM devices
         WHERE role='owner' AND revoked_at IS NULL ORDER BY id",
    )?;
    let (devices, revisions): (Vec<OwnerAccessDevice>, Vec<i64>) = q
        .query_map([], |r| {
            let device = OwnerAccessDevice {
                id: r.get(0)?,
                name: r.get(1)?,
                platform: r.get(2)?,
                created_at: r.get(3)?,
                last_seen_at: r.get(4)?,
            };
            Ok((device, r.get::<_, i64>(5)?))
        })?
        .collect::<chausar_kernel::rusqlite::Result<Vec<_>>>()?
        .into_iter()
        .unzip();
    let mut q = db.prepare(
        "SELECT id,name,expires_at FROM pairings
         WHERE role='owner' AND used_at IS NULL AND expires_at>? ORDER BY id",
    )?;
    let invites = q
        .query_map([now], |r| {
            Ok(OwnerAccessInvite { id: r.get(0)?, name: r.get(1)?, expires_at: r.get(2)? })
        })?
        .collect::<chausar_kernel::rusqlite::Result<Vec<_>>>()?;
    // Being seen again changes nothing the owner decides on, so it is not in the revision.
    let reviewed: Vec<_> = devices.iter().map(|d| (&d.id, &d.name, &d.platform, d.created_at)).collect();
    let revision = hash(&serde_json::to_string(&(ENDED, reviewed, revisions, &invites))?);
    Ok(OwnerAccessReview { revision, devices, invites })
}

fn end(c: &Ctx, tx: &Tx, i: &EndOwnerAccess) -> Result<Vec<String>> {
    // Repeating the exact request after a lost reply is acknowledged and changes nothing more.
    let receipt = hash(&serde_json::to_string(&(ENDED, &i.revision, &i.device_ids))?);
    if tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM events WHERE entity_id=?1 AND topic='devices' AND kind=?2)",
        params![receipt, ENDED],
        |r| r.get::<_, bool>(0),
    )? {
        return Ok(vec![]);
    }
    let current = review(tx, tx.now)?;
    if current.revision != i.revision
        || !i.device_ids.iter().all(|id| current.devices.iter().any(|d| d.id == *id))
    {
        return Err(Error::conflict("Team access changed. Review the current devices and invitations."));
    }
    if i.device_ids.is_empty() && current.invites.is_empty() {
        return Err(Error::invalid("Choose a device that should lose owner access."));
    }
    for id in &i.device_ids {
        tx.execute("UPDATE devices SET revoked_at=? WHERE id=?", params![tx.now, id])?;
        history::record(history::removed(tx, id, c.protected_device(), "removed"));
        crate::account::disconnect(tx, id)?;
        tx.emit(NewEvent {
            workspace_id: None,
            topic: "devices".into(),
            kind: "revoked".into(),
            entity_id: id.clone(),
            data: json!({}),
        })?;
    }
    for invite in &current.invites {
        tx.execute("UPDATE pairings SET expires_at=? WHERE id=?", params![tx.now, invite.id])?;
        teams::changed(tx, "cancelled", &invite.id)?;
    }
    teams::changed(tx, ENDED, &receipt)?;
    Ok(i.device_ids.iter().cloned().collect())
}

pub(super) fn register(s: &mut Setup, sessions: Arc<Sessions>) {
    s.ops.add(
        Op::read("devices.review_owner_access", "Review who has owner access").ui_only().owner_only(),
        |c: Ctx, _: Empty| async move {
            host(&c)?;
            c.read(|db| {
                let snapshot = db.unchecked_transaction()?;
                review(&snapshot, c.k.now())
            })
        },
    );
    s.ops.add(
        Op::new(Effect::Admin, "devices.end_owner_access", "End owner access on other devices")
            .ui_only()
            .owner_only(),
        move |c: Ctx, i: EndOwnerAccess| {
            let sessions = sessions.clone();
            async move {
                host(&c)?;
                for device in c.write(|tx| end(&c, tx, &i))? {
                    sessions.drop_device(&device);
                }
                Ok(DONE)
            }
        },
    );
}

#[cfg(test)]
mod tests;
