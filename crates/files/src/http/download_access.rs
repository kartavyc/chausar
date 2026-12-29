use super::{Issued, Links, may_still_read, no_such_file};
use axum::body::Body;
use chausar_kernel::{Actor, Kernel, Result};
use chausar_server::{Admitted, ConnectionGuard, devices::Sessions};
use futures::StreamExt;
use std::sync::Arc;

enum Grant {
    Bearer(Actor),
    Link(Arc<Links>, Box<Issued>),
}

pub(super) struct DownloadAccess {
    k: Kernel,
    ws: String,
    grant: Grant,
    connection: Option<ConnectionGuard>,
}

impl DownloadAccess {
    pub(super) fn bearer(k: &Kernel, ws: &str, auth: Admitted) -> Result<Self> {
        let connection =
            auth.device.as_deref().map(|id| ConnectionGuard::track(k, id, Some(&auth.actor))).transpose()?;
        Ok(Self { k: k.clone(), ws: ws.into(), grant: Grant::Bearer(auth.actor), connection })
    }

    pub(super) fn link(k: &Kernel, links: Arc<Links>, issued: Issued) -> Result<Self> {
        let connection = match (&issued.device, &issued.who) {
            (Some(device), actor) => {
                let expected = if issued.result.is_some() { Some(actor) } else { paired_owner(actor) };
                Some(ConnectionGuard::track(k, device, expected).map_err(|_| no_such_file())?)
            }
            (None, Actor::Person { device_id, .. }) if k.ext::<Sessions>().is_some() => {
                // A link can still be used when the maker's role has changed but still allows reading.
                Some(ConnectionGuard::track(k, device_id, None).map_err(|_| no_such_file())?)
            }
            _ => None,
        };
        Ok(Self {
            k: k.clone(),
            ws: issued.workspace_id.clone(),
            grant: Grant::Link(links, Box::new(issued)),
            connection,
        })
    }

    pub(super) fn check(&self) -> Result<()> {
        match &self.grant {
            Grant::Bearer(actor) => {
                self.k.ctx(actor.clone(), Some(&self.ws)).admit(false)?;
                if !self.k.agent_scope(actor, Some(&self.ws)).is_ok_and(|scope| scope.is_none()) {
                    return Err(no_such_file());
                }
                if let Some(connection) = &self.connection {
                    connection.check(&self.k, Some(actor))?;
                }
            }
            Grant::Link(links, issued) => {
                if !may_still_read(&self.k, issued) {
                    return Err(no_such_file());
                }
                if let Some(connection) = &self.connection {
                    let actor = &issued.who;
                    let expected = if issued.result.is_some() { Some(actor) } else { paired_owner(actor) };
                    connection.check(&self.k, expected).map_err(|_| no_such_file())?;
                }
                if !links.still_open(issued, self.k.now()) {
                    return Err(no_such_file());
                }
            }
        }
        Ok(())
    }

    pub(super) fn bind(self, body: Body) -> Body {
        if self.connection.is_none() && matches!(self.grant, Grant::Bearer(Actor::Owner)) {
            return body;
        }
        // The body owns the subscription and file. Dropping it releases both, including when the
        // client disconnects while the next read is pending.
        Body::from_stream(futures::stream::try_unfold(
            (body.into_data_stream(), self),
            |(mut stream, access)| async move {
                let interrupted =
                    || axum::Error::new(std::io::Error::from(std::io::ErrorKind::PermissionDenied));
                let stopping = access.k.stopping();
                let next = tokio::select! {
                    biased;
                    _ = stopping.cancelled() => return Err(interrupted()),
                    _ = access.cancelled() => return Err(interrupted()),
                    next = stream.next() => next,
                };
                let Some(chunk) = next else { return Ok(None) };
                let chunk = chunk?;
                // A grant may have changed during the read, before its cancellation was sent.
                access.check().map_err(|_| interrupted())?;
                Ok(Some((chunk, (stream, access))))
            },
        ))
    }

    async fn cancelled(&self) {
        match &self.connection {
            Some(connection) => connection.cancelled().await,
            None => std::future::pending().await,
        }
    }
}

// An owner link was issued with owner authority. Other paired people may
// keep reading across a role change that leaves their Files access intact.
fn paired_owner(actor: &Actor) -> Option<&Actor> {
    (*actor == Actor::Owner).then_some(actor)
}
