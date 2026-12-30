//! Short-lived optional connection guards. A ticket only narrows a normal
//! authenticated connection. It cannot be exchanged for a device token.
use chausar_kernel::{Code, Ctx, DONE, Done, Empty, Error, MINUTE, Ms, Op, Result, Setup, new_id};
use hmac::{Hmac, KeyInit, Mac};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio_util::sync::CancellationToken;

struct Lease {
    subject: String,
    until: Ms,
    stop: CancellationToken,
}
pub(crate) struct TicketState {
    signing_key: [u8; 32],
    active: Mutex<HashMap<String, Lease>>,
}
impl Default for TicketState {
    fn default() -> Self {
        let mut signing_key = [0; 32];
        getrandom::fill(&mut signing_key).expect("system random");
        Self { signing_key, active: Mutex::default() }
    }
}

#[derive(Serialize, JsonSchema)]
struct RouteTicket {
    ticket_id: String,
    route_ticket: String,
    expires_at: Ms,
}

impl TicketState {
    fn mac(&self, payload: &str) -> Hmac<Sha256> {
        let mut mac = Hmac::<Sha256>::new_from_slice(&self.signing_key).expect("hmac key");
        mac.update(payload.as_bytes());
        mac
    }
    fn issue(&self, subject: &str, now: Ms) -> Result<RouteTicket> {
        let ticket_id = new_id("rt");
        let expires_at = now + 15 * MINUTE;
        let payload = format!("{ticket_id}:{expires_at}");
        let route_ticket = format!("{payload}:{}", hex::encode(self.mac(&payload).finalize().into_bytes()));
        let mut active = self.active.lock().unwrap_or_else(|e| e.into_inner());
        active.retain(|_, lease| {
            if lease.until <= now {
                lease.stop.cancel();
            }
            !lease.stop.is_cancelled()
        });
        if active.len() >= 1024 || active.values().filter(|l| l.subject == subject).count() >= 16 {
            return Err(Error::new(
                Code::RateLimited,
                "Too many active connection tickets. Try again later.",
            ));
        }
        let stop = CancellationToken::new();
        active.insert(
            ticket_id.clone(),
            Lease { subject: subject.to_owned(), until: expires_at, stop: stop.clone() },
        );
        tokio::spawn(async move {
            tokio::select! {
                _=stop.cancelled()=>{},
                _=tokio::time::sleep(Duration::from_millis((15*MINUTE) as u64))=>stop.cancel(),
            }
        });
        Ok(RouteTicket { ticket_id, route_ticket, expires_at })
    }

    pub(crate) fn verify_and_attach(
        &self,
        ticket: &str,
        subject: &str,
        now: Ms,
    ) -> Option<CancellationToken> {
        if ticket.len() > 160 {
            return None;
        }
        let (payload, tag) = ticket.rsplit_once(':')?;
        self.mac(payload).verify_slice(&hex::decode(tag).ok()?).ok()?;
        let (id, until) = payload.split_once(':')?;
        let active = self.active.lock().unwrap_or_else(|e| e.into_inner());
        let lease = active.get(id)?;
        if lease.until <= now {
            lease.stop.cancel();
        }
        (lease.subject == subject && until == lease.until.to_string() && !lease.stop.is_cancelled())
            .then(|| lease.stop.clone())
    }

    fn revoke(&self, id: &str) {
        if let Some(lease) = self.active.lock().unwrap_or_else(|e| e.into_inner()).remove(id) {
            lease.stop.cancel();
        }
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct RevokeRouteTicketInput {
    ticket_id: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct WorkspaceVersions {
    #[serde(default)]
    have: HashMap<String, String>,
}

#[derive(Serialize, JsonSchema)]
struct WorkspaceDelta {
    versions: HashMap<String, String>,
    upsert: Vec<serde_json::Value>,
    delete: Vec<String>,
}

pub(crate) fn register(s: &mut Setup, tickets: Arc<TicketState>) {
    let tk = tickets.clone();
    s.ops.add(
        Op::read("servers.route_ticket", "Create a connection ticket").ui_only(),
        move |c: Ctx, _: Empty| {
            let tk = tk.clone();
            async move {
                if c.is_optional_fetch() || c.approval().is_some() {
                    return Err(Error::new(Code::Denied, "Open this on your device."));
                }
                tk.issue(c.authenticated_device().unwrap_or("host"), c.k.now())
            }
        },
    );
    s.ops.add(
        Op::new(chausar_kernel::Effect::Admin, "servers.revoke_route_ticket", "End a ticketed connection")
            .ui_only()
            .owner_only(),
        move |c: Ctx, i: RevokeRouteTicketInput| {
            let tickets = tickets.clone();
            async move {
                if !c.is_host_owner() || c.approval().is_some() || c.is_optional_fetch() {
                    return Err(Error::new(Code::Denied, "Only the host owner can end this connection."));
                }
                tickets.revoke(&i.ticket_id);
                Ok::<Done, Error>(DONE)
            }
        },
    );

    // Derive content versions only from data already visible to this caller.
    // Existing event replay retains its own cursor and authorization checks.
    s.ops.add(
        Op::read("workspaces.sync_collections", "Check for changed workspaces").ui_only(),
        |c: Ctx, i: WorkspaceVersions| async move {
            if i.have.len() > 4096 {
                return Err(Error::invalid("Too many saved workspace versions."));
            }
            let rows = c.call("workspaces.list", serde_json::json!({})).await?;
            let mut versions = HashMap::new();
            let mut upsert = vec![];
            for row in rows.as_array().ok_or_else(|| Error::internal("workspace list"))? {
                let id = row["id"].as_str().ok_or_else(|| Error::internal("workspace id"))?;
                let hash = hex::encode(Sha256::digest(serde_json::to_vec(row)?));
                if i.have.get(id) != Some(&hash) {
                    upsert.push(row.clone());
                }
                versions.insert(id.to_owned(), hash);
            }
            let mut delete: Vec<_> = i.have.into_keys().filter(|id| !versions.contains_key(id)).collect();
            delete.sort();
            Ok::<WorkspaceDelta, Error>(WorkspaceDelta { versions, upsert, delete })
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn ticket_binding_lifetime_and_revoke() {
        let state = TicketState::default();
        let item = state.issue("one", 1).unwrap();
        let check = |subject, now| state.verify_and_attach(&item.route_ticket, subject, now);
        assert!(check("two", 1).is_none());
        let open = check("one", 1).unwrap();
        assert!(check("one", item.expires_at).is_none());
        assert!(open.is_cancelled());
        assert!(check("one", 1).is_none());
        let another = state.issue("one", 2).unwrap();
        state.revoke(&another.ticket_id);
        assert!(state.verify_and_attach(&another.route_ticket, "one", 2).is_none());
    }
}
