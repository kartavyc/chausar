//! Resolve only the identity authenticated by the transport. A display name,
//! a link or a claimed reader id never identifies someone.
use super::{chrome, task_people};
use crate::account;
use chausar_kernel::rusqlite::{Connection, params};
use chausar_kernel::{Actor, Code, Ctx, Error, Result, Role, Tx};

/// Remove any private reader state attached to a verified account being erased.
pub struct EraseAccountReader(pub fn(&Tx, &str) -> Result<()>);

pub fn auth_required() -> Error {
    Error::new(Code::AuthRequired, "Connect this browser securely to Chausar to save private notes.")
}

pub fn identity(c: &Ctx, db: &Connection, ws: &str, now: i64) -> Result<String> {
    if c.is_host_owner() {
        return Ok(account::signed_in_reader(db, "host", now)?.unwrap_or_else(|| "host".into()));
    }

    let device = c.protected_device().ok_or_else(auth_required)?;
    let (role, own_id) = match &c.actor {
        Actor::Owner => ("owner", device),
        Actor::Person { device_id, role: Role::Viewer } => ("viewer", device_id.as_str()),
        Actor::Person { device_id, role: Role::Member } => ("member", device_id.as_str()),
        _ => return Err(auth_required()),
    };
    if device != own_id
        || !db.query_row(
            "SELECT EXISTS(SELECT 1 FROM devices WHERE id=?1 AND role=?2 AND revoked_at IS NULL
          AND platform IS NOT ?3 AND (scim_user IS NULL OR EXISTS (
            SELECT 1 FROM scim_users u JOIN scim_directories d ON d.id=u.directory
            WHERE u.id=devices.scim_user AND u.state='active' AND devices.workspaces=json_array(d.room)
          )))",
            params![device, role, chrome::PLATFORM],
            |r| r.get::<_, bool>(0),
        )?
    {
        return Err(auth_required());
    }
    if role == "owner" {
        return Ok(account::signed_in_reader(db, device, now)?.unwrap_or_else(|| format!("device:{device}")));
    }
    if role == "member" {
        let reader = task_people::reader(db, ws, device)?;
        if !reader.cursor.starts_with("unlinked:") {
            return Ok(format!("member:{}", reader.cursor));
        }
    }
    Ok(format!("device:{device}"))
}
