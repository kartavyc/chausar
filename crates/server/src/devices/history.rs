//! Only the owner can read the server's access history. Snapshot names here, never
//! in shared event payloads, so renames and removals don't rewrite past changes.
use chausar_kernel::rusqlite::{OptionalExtension, params};
use chausar_kernel::{Actor, Code, Ctx, Empty, Error, Op, Result, Role, Setup, Tx};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, JsonSchema)]
struct AccessScope {
    role: Role,
    /// None means every workspace, including future ones.
    rooms: Option<Vec<String>>,
}

#[derive(Serialize, JsonSchema)]
struct AccessChange {
    seq: i64,
    at: i64,
    kind: String,
    device: String,
    changed_by: Option<String>,
    prior: Option<AccessScope>,
    granted: Option<AccessScope>,
}

pub(crate) struct Grant {
    name: String,
    role: Role,
    rooms: Option<String>,
}

pub(crate) fn current(tx: &Tx, id: &str) -> Result<Option<Grant>> {
    Ok(tx
        .query_row("SELECT name,role,workspaces FROM devices WHERE id=? AND revoked_at IS NULL", [id], |r| {
            Ok(Grant { name: r.get(0)?, role: chausar_kernel::enum_col(r, "role")?, rooms: r.get(2)? })
        })
        .optional()?)
}

impl Grant {
    fn scope(&self, tx: &Tx) -> Result<String> {
        let rooms = match self.rooms.as_deref() {
            None | Some("*") => None,
            Some(ids) => {
                let mut rooms = tx.prepare(
                    "SELECT substr(w.name,1,200) FROM json_each(?) s
                     JOIN workspaces w ON w.id=s.value ORDER BY w.name",
                )?;
                Some(
                    rooms
                        .query_map([ids], |r| r.get::<_, String>(0))?
                        .collect::<chausar_kernel::rusqlite::Result<Vec<_>>>()?,
                )
            }
        };
        let role = self.role;
        Ok(serde_json::to_string(&AccessScope { role, rooms })?)
    }
}

pub(crate) fn changed(tx: &Tx, c: &Ctx, id: &str, prior: Option<Grant>) -> Result<()> {
    let (Some(old), Some(new)) = (prior, current(tx, id)?) else { return Ok(()) };
    let kind = if old.role != new.role {
        "role"
    } else if old.rooms != new.rooms {
        "workspaces"
    } else {
        return Ok(());
    };
    add(tx, kind, &new.name, c.protected_device(), Some(&old), Some(&new))
}

/// The role and the workspaces are as they were. Which agents is not written here.
pub(super) fn agents(tx: &Tx, c: &Ctx, id: &str) -> Result<()> {
    if let Some(now) = current(tx, id)? {
        add(tx, "agents", &now.name, c.protected_device(), Some(&now), Some(&now))?;
    }
    Ok(())
}

pub(super) fn joined(tx: &Tx, id: &str) -> Result<()> {
    if let Some(new) = current(tx, id)? {
        add(tx, "joined", &new.name, None, None, Some(&new))?;
    }
    Ok(())
}

pub(super) fn removed(tx: &Tx, id: &str, by: Option<&str>, kind: &str) -> Result<()> {
    let old = tx.query_row("SELECT name,role,workspaces FROM devices WHERE id=?", [id], |r| {
        Ok(Grant { name: r.get(0)?, role: chausar_kernel::enum_col(r, "role")?, rooms: r.get(2)? })
    })?;
    add(tx, kind, &old.name, by, Some(&old), None)
}

pub(super) fn confirmed(tx: &Tx, c: &Ctx, id: &str) -> Result<()> {
    if let Some(new) = current(tx, id)? {
        add(tx, "confirmed", &new.name, c.protected_device(), None, Some(&new))?;
    }
    Ok(())
}

pub(super) fn directory(tx: &Tx, kind: &str, label: &str) {
    record(add(tx, kind, label, None, None, None));
}

fn add(
    tx: &Tx,
    kind: &str,
    name: &str,
    by: Option<&str>,
    prior: Option<&Grant>,
    granted: Option<&Grant>,
) -> Result<()> {
    let actor: Option<String> =
        tx.query_row("SELECT substr(name,1,200) FROM devices WHERE id=?", [by], |r| r.get(0)).optional()?;
    let before = prior.map(|g| g.scope(tx)).transpose()?;
    let after = granted.map(|g| g.scope(tx)).transpose()?;
    tx.execute(
        "INSERT INTO device_access_history(at,kind,device,changed_by,prior,granted)
         VALUES(?,?,substr(?,1,200),?,?,?)",
        params![tx.now, kind, name, actor, before, after],
    )?;
    tx.execute(
        "DELETE FROM device_access_history WHERE seq <=
        (SELECT seq FROM device_access_history ORDER BY seq DESC LIMIT 1 OFFSET 500)",
        [],
    )?;
    Ok(())
}

// Recording history must never prevent a device from losing access.
pub(crate) fn record(result: Result<()>) {
    if result.is_err() {
        tracing::warn!("Could not save a device access change");
    }
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("devices.history", "Review changes to device access").ui_only(),
        |c: Ctx, _: Empty| async move {
            if !matches!(c.actor, Actor::Owner) {
                return Err(Error::new(Code::Denied, "Only the owner can manage devices."));
            }
            c.read(|db| {
                let mut q = db.prepare(
                    "SELECT seq,at,kind,device,changed_by,prior,granted
                     FROM device_access_history ORDER BY seq DESC LIMIT 500",
                )?;
                let mut rows = q.query([])?;
                let mut changes = Vec::new();
                while let Some(row) = rows.next()? {
                    let scope = |col: usize| -> Result<Option<AccessScope>> {
                        Ok(row
                            .get::<_, Option<String>>(col)?
                            .map(|v| serde_json::from_str(&v))
                            .transpose()?)
                    };
                    let (Ok(prior), Ok(granted)) = (scope(5), scope(6)) else { continue };
                    changes.push(AccessChange {
                        seq: row.get(0)?,
                        at: row.get(1)?,
                        kind: row.get(2)?,
                        device: row.get(3)?,
                        changed_by: row.get(4)?,
                        prior,
                        granted,
                    });
                }
                Ok(changes)
            })
        },
    );
}
