use super::{Sessions, chrome};
use chausar_kernel::{Actor, Code, Error, Kernel, Result, Role};
use std::sync::Arc;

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

    pub(crate) fn is_cancelled(&self) -> bool {
        self.stop.is_cancelled()
    }
}

impl Drop for ConnectionGuard {
    fn drop(&mut self) {
        self.sessions.close(&self.device, self.id);
    }
}

// The bearer may have been admitted just before deprovisioning. A second
// check after registering for cancellation closes that window on both transports.
pub(crate) fn current(k: &Kernel, device: &str) -> Result<bool> {
    k.db().read(|db| {
        Ok(db.query_row(
            "SELECT EXISTS(SELECT 1 FROM devices WHERE id=? AND revoked_at IS NULL)",
            [device],
            |r| r.get(0),
        )?)
    })
}

pub(crate) fn track(k: &Kernel, device: &str) -> Result<ConnectionGuard> {
    let denied = || Error::new(Code::AuthRequired, "This device was disconnected by the owner.");
    let sessions = k.ext::<Sessions>().ok_or_else(denied)?;
    let (id, stop) = sessions.open(device);
    let guard = ConnectionGuard { sessions, device: device.to_owned(), id, stop };
    if !current(k, device)? {
        return Err(denied());
    }
    Ok(guard)
}

pub(crate) fn attach(k: &Kernel, actor: &Actor, panel: bool) -> Result<Option<ConnectionGuard>> {
    let Actor::Person { device_id, role: Role::Member } = actor else {
        if panel {
            chrome::check_connection(k, actor)?;
        }
        return Ok(None);
    };
    if !panel
        && !k.db().read(|db| {
            Ok(db.query_row(
                "SELECT EXISTS(SELECT 1 FROM devices WHERE id=? AND scim_user IS NOT NULL)",
                [device_id],
                |r| r.get::<_, bool>(0),
            )?)
        })?
    {
        return Ok(None);
    }
    let guard = track(k, device_id)?;
    if panel {
        chrome::check_connection(k, actor)?;
    }
    Ok(Some(guard))
}
