use super::{Sessions, chrome};
use chausar_kernel::{Actor, Code, Error, Kernel, Result, Role};
use std::sync::Arc;

// An HTTP request can still be waiting for its answer when access ends.
// Register before the final check, so a concurrent revoke cannot miss it.
pub struct ConnectionGuard {
    sessions: Arc<Sessions>,
    device: String,
    id: u64,
    admitted: Option<chausar_kernel::Clock>,
    stop: tokio_util::sync::CancellationToken,
}

impl ConnectionGuard {
    /// Register before rechecking the grant so a concurrent disconnect cannot miss this request.
    pub fn track(k: &Kernel, device: &str, actor: Option<&Actor>) -> Result<Self> {
        let mut guard = watch(k, device)?;
        guard.check(k, actor)?;
        expire_machine(k, device, &guard.stop)?;
        guard.admitted = Some(k.clock().clone());
        Ok(guard)
    }

    /// Recheck the device, and the admitted role when the request depends on it.
    pub fn check(&self, k: &Kernel, actor: Option<&Actor>) -> Result<()> {
        if !current(k, &self.device, actor)? || self.is_cancelled() {
            return Err(Error::new(Code::AuthRequired, "This device was disconnected by the owner."));
        }
        Ok(())
    }

    pub async fn cancelled(&self) {
        self.stop.cancelled().await;
    }

    pub(crate) fn is_cancelled(&self) -> bool {
        self.stop.is_cancelled()
    }
}

pub(crate) fn expire_machine(k: &Kernel, id: &str, stop: &tokio_util::sync::CancellationToken) -> Result<()> {
    if !id.starts_with("mt_") {
        return Ok(());
    }
    let until = k
        .db()
        .read(|db| crate::account::parity::machine_expiry(db, id))?
        .filter(|at| *at > k.now())
        .ok_or_else(|| Error::new(Code::AuthRequired, "This device was disconnected by the owner."))?;
    let stop = stop.clone();
    let clock = k.clock().clone();
    tokio::spawn(async move {
        loop {
            let wait = until.saturating_sub(clock.now());
            if wait <= 0 {
                stop.cancel();
                break;
            }
            tokio::select! {
                _=stop.cancelled()=>break,
                _=tokio::time::sleep(std::time::Duration::from_millis(wait.min(1000) as u64))=>{}
            }
        }
    });
    Ok(())
}

impl Drop for ConnectionGuard {
    fn drop(&mut self) {
        self.stop.cancel();
        self.sessions.close_at(&self.device, self.id, self.admitted.as_ref().map(|clock| clock.now()));
    }
}

// The bearer may have been admitted just before deprovisioning. A second
// check after registering for cancellation closes that window on both transports.
pub(crate) fn current(k: &Kernel, device: &str, actor: Option<&Actor>) -> Result<bool> {
    let role = match actor {
        Some(Actor::Owner) => Some("owner"),
        Some(Actor::Person { device_id, role }) if device_id == device => Some(match role {
            Role::Owner => "owner",
            Role::Member => "member",
            Role::Viewer => "viewer",
        }),
        Some(_) => return Ok(false),
        None => None,
    };
    k.db().read(|db| {
        Ok(db.query_row(
            "SELECT EXISTS(SELECT 1 FROM devices WHERE id=?1 AND revoked_at IS NULL AND (?2 IS NULL OR role=?2))",
            chausar_kernel::rusqlite::params![device, role],
            |r| r.get(0),
        )?)
    })
}

pub(crate) fn watch(k: &Kernel, id: &str) -> Result<ConnectionGuard> {
    let sessions = k
        .ext::<Sessions>()
        .ok_or_else(|| Error::new(Code::AuthRequired, "This device was disconnected by the owner."))?;
    let (index, stop) = sessions.open(id);
    Ok(ConnectionGuard { sessions, device: id.to_owned(), id: index, admitted: None, stop })
}

pub(crate) fn track(k: &Kernel, device: &str) -> Result<ConnectionGuard> {
    ConnectionGuard::track(k, device, None)
}

pub(crate) fn attach(
    k: &Kernel,
    actor: &Actor,
    device: Option<&str>,
    panel: bool,
) -> Result<Option<ConnectionGuard>> {
    let connection = device.map(|id| ConnectionGuard::track(k, id, Some(actor))).transpose()?;
    if panel {
        chrome::check_connection(k, actor)?;
    }
    Ok(connection)
}

/// Give the revocation notice a chance to flush. A timed-out JoinHandle otherwise
/// detaches the writer, keeping the socket alive until the peer decides to read.
pub(crate) async fn finish_writer(mut writer: tokio::task::JoinHandle<()>) {
    if tokio::time::timeout(std::time::Duration::from_secs(2), &mut writer).await.is_err() {
        writer.abort();
        let _ = writer.await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ServerModule;
    use chausar_kernel::testkit;

    #[tokio::test]
    async fn a_stalled_writer_does_not_outlive_revocation() {
        let (tx, mut rx) = tokio::sync::mpsc::channel(1);
        tx.send(()).await.unwrap();
        let writer = tokio::spawn(async move {
            let _ = tx.send(()).await;
        });
        finish_writer(writer).await;
        assert!(rx.is_closed(), "writer still owns the connection");
        assert_eq!(rx.recv().await, Some(()));
        assert_eq!(rx.recv().await, None);
    }

    #[tokio::test]
    async fn stale_admission_does_not_keep_an_owner_role() {
        let k = testkit::kernel(vec![Box::new(ServerModule::default())]).await;
        k.db().write(|tx| {
            tx.execute(
                "INSERT INTO devices(id,name,role,token_hash,created_at) VALUES('sample','Sample','owner','hash',0)",
                [],
            )?;
            Ok(())
        }).unwrap();
        assert!(current(&k, "sample", Some(&Actor::Owner)).unwrap());
        k.db()
            .write(|tx| {
                tx.execute("UPDATE devices SET role='member' WHERE id='sample'", [])?;
                Ok(())
            })
            .unwrap();
        assert!(!current(&k, "sample", Some(&Actor::Owner)).unwrap());
        assert!(attach(&k, &Actor::Owner, Some("sample"), false).is_err());
        let member = Actor::Person { device_id: "sample".into(), role: Role::Member };
        assert!(attach(&k, &member, Some("sample"), false).unwrap().is_some());
        k.shutdown().await;
    }
}
