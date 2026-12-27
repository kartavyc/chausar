//! Permission to pair the local Chrome panel. It grants no page access by itself.
//! Only the host can issue a code, and a new grant never adopts earlier codes or devices.
use super::{PairStart, Sessions, teams};
use chausar_kernel::rusqlite::{Connection, params};
use chausar_kernel::{Code, Ctx, Effect, Empty, Error, Kernel, Op, Result, Role, Setup, Tx, new_id};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

pub(super) const PLATFORM: &str = "Chrome panel";

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ChromeAccess {
    enabled: bool,
    revision: String,
}

fn access(db: &Connection) -> Result<ChromeAccess> {
    Ok(db.query_row("SELECT enabled,revision FROM chrome_access WHERE id=1", [], |r| {
        Ok(ChromeAccess { enabled: r.get(0)?, revision: r.get(1)? })
    })?)
}

fn host(c: &Ctx) -> Result<()> {
    if !c.is_host_owner() {
        return Err(Error::new(Code::Denied, "Only the owner on this computer can manage Chrome access."));
    }
    Ok(())
}

pub(super) fn check_code(c: &Ctx, db: &Connection, input: &PairStart) -> Result<()> {
    let Some(grant) = &input.chrome_grant else { return Ok(()) };
    host(c)?;
    let current = access(db)?;
    if !current.enabled || grant != &current.revision {
        return Err(changed());
    }
    if input.role != Role::Member || input.every || input.workspaces.len() != 1 || input.team_id.is_some() {
        return Err(Error::new(Code::Denied, "Pair Chrome with one workspace as a member."));
    }
    Ok(())
}

fn changed() -> Error {
    Error::conflict("Chrome access changed. Check the setting on this computer and try again.")
}

fn change(tx: &Tx, enabled: bool) -> Result<Vec<String>> {
    tx.execute(
        "UPDATE chrome_access SET enabled=?,revision=?,changed_at=? WHERE id=1",
        params![enabled, new_id("chrome"), tx.now],
    )?;
    tx.execute(
        "UPDATE pairings SET expires_at=?1
         WHERE chrome_grant IS NOT NULL AND used_at IS NULL AND expires_at>?1",
        [tx.now],
    )?;
    let ids = tx
        .prepare("UPDATE devices SET revoked_at=? WHERE platform=? AND revoked_at IS NULL RETURNING id")?
        .query_map(params![tx.now, PLATFORM], |r| r.get::<_, String>(0))?
        .collect::<chausar_kernel::rusqlite::Result<Vec<_>>>()?;
    for id in &ids {
        super::history::record(super::history::removed(tx, id, None, "chrome"));
        teams::changed(tx, "revoked", id)?;
    }
    teams::changed(tx, "chrome_access", "chrome")?;
    Ok(ids)
}

// A restored home can have a different host, or predate a revocation.
pub(crate) fn on_start(k: &Kernel) -> Result<()> {
    k.db().write(|tx| {
        if let Some(restored) = chausar_kernel::mark::last_put_back(tx)? {
            let since: i64 =
                tx.query_row("SELECT changed_at FROM chrome_access WHERE id=1", [], |r| r.get(0))?;
            if since <= restored.noticed_at && access(tx)?.enabled {
                change(tx, false)?;
            }
        }
        Ok(())
    })
}

pub(super) fn register(s: &mut Setup, sessions: Arc<Sessions>) {
    s.ops.add(
        Op::read("devices.chrome_access", "Check access to signed-in Chrome").ui_only(),
        |c: Ctx, _: Empty| async move {
            if !c.is_host_owner() {
                return Ok(None);
            }
            c.read(access).map(Some)
        },
    );
    s.ops.add(
        Op::new(Effect::Admin, "devices.set_chrome_access", "Change access to signed-in Chrome").ui_only(),
        move |c: Ctx, input: ChromeAccess| {
            let sessions = sessions.clone();
            async move {
                host(&c)?;
                let (next, ids) = c.write(|tx| {
                    let current = access(tx)?;
                    if input.enabled && current.revision != input.revision {
                        return Err(changed());
                    }
                    if current.enabled == input.enabled {
                        return Ok((current, vec![]));
                    }
                    let ids = change(tx, input.enabled)?;
                    Ok((access(tx)?, ids))
                })?;
                for id in ids {
                    sessions.drop_device(&id);
                }
                Ok(next)
            }
        },
    );
}

// An HTTP request can still be waiting for its answer when access ends.
// Register before the final check, so a concurrent revoke cannot miss it.
pub(crate) struct ConnectionGuard {
    sessions: Arc<Sessions>,
    device: String,
    id: u64,
    stop: tokio_util::sync::CancellationToken,
}

impl ConnectionGuard {
    pub(crate) async fn cancelled(&self) {
        self.stop.cancelled().await;
    }
}

impl Drop for ConnectionGuard {
    fn drop(&mut self) {
        self.sessions.close(&self.device, self.id);
    }
}

pub(crate) fn attach(k: &Kernel, actor: &chausar_kernel::Actor) -> Result<ConnectionGuard> {
    let denied = || Error::new(Code::Denied, "Pair Chrome with one workspace as a member.");
    let chausar_kernel::Actor::Person { device_id, role: Role::Member } = actor else {
        return Err(denied());
    };
    let sessions = k.ext::<Sessions>().ok_or_else(denied)?;
    let (id, stop) = sessions.open(device_id);
    let guard = ConnectionGuard { sessions, device: device_id.clone(), id, stop };
    let valid: bool = k.db().read(|db| {
        Ok(db.query_row(
            "SELECT EXISTS(SELECT 1 FROM devices d JOIN pairings p ON p.device_id=d.id
                JOIN chrome_access a ON a.revision=p.chrome_grant
                WHERE d.id=? AND d.platform=? AND d.revoked_at IS NULL AND d.role='member'
                AND a.enabled=1 AND p.used_at IS NOT NULL AND d.workspaces=p.workspaces
                AND json_array_length(d.workspaces)=1)",
            params![device_id, PLATFORM],
            |r| r.get(0),
        )?)
    })?;
    if !valid {
        return Err(denied());
    }
    Ok(guard)
}
