//! Bind all private writes in a turn to the login seen before opening its thread.
use super::{ID, Lease, NAME, failed};
use crate::fault;
use chausar_kernel::{Code, Error, Result};
use serde_json::{Value, json};
use std::sync::Arc;
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;

const ACCOUNT_CHANGED: &str = "account_changed";
const ACCOUNT_UNVERIFIED: &str = "account_unverified";

pub(super) struct Login {
    pub server: Arc<Lease>,
    pub account: Value,
    changed: watch::Receiver<u64>,
}

// AuthRequired or a transport error can send this work to a backup or retry it
// against the new login. Only the owner should decide what to do with it.
pub(super) fn changed() -> Error {
    let name = NAME;
    Error::conflict("The AI account or address changed. Choose the AI again.")
        .recovery(format!("Open Settings, AI and connect {name}, or choose another one."))
        .data(json!({"provider":ID, "reason":ACCOUNT_CHANGED}))
}

fn unverified() -> Error {
    Error {
        code: Code::Conflict,
        ..fault::down(ID, NAME).data(json!({"provider":ID,"reason":ACCOUNT_UNVERIFIED}))
    }
}

impl Login {
    pub async fn read(server: Arc<Lease>, changed: watch::Receiver<u64>) -> Result<Arc<Self>> {
        let account = server
            .call("account/read", json!({"refreshToken":false}))
            .await
            .map_err(|e| failed(e, &server.peer))?;
        if account["account"].is_null() && account["requiresOpenaiAuth"] == true {
            return Err(fault::auth(ID, NAME));
        }
        if !account["requiresOpenaiAuth"].is_boolean()
            || !(account["account"].is_object() || account.get("account") == Some(&Value::Null))
        {
            return Err(unverified());
        }
        let login = Arc::new(Self { server, account, changed });
        login.current()?;
        Ok(login)
    }

    // The receiver is never advanced. A switch back also invalidates queued writes.
    pub fn current(&self) -> Result<()> {
        if self.server.signing_in() || self.changed.has_changed().unwrap_or(true) {
            return Err(changed());
        }
        Ok(())
    }

    pub fn guard(self: &Arc<Self>) -> crate::runtime::DispatchGuard {
        let login = self.clone();
        Arc::new(move |write| {
            login.current()?;
            write();
            Ok(())
        })
    }

    pub async fn verify(&self, cancel: &CancellationToken) -> Result<()> {
        self.current()?;
        let live = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(fault::stopped()),
            r = self.server.call("account/read", json!({"refreshToken":false})) => r,
        };
        let live = live.map_err(|_| unverified())?;
        // Ordinary turns also support a configured service, API key or business seat.
        // Compare every reported account field, including workspace, not just the email.
        if live.get("account") != self.account.get("account")
            || live.get("requiresOpenaiAuth") != self.account.get("requiresOpenaiAuth")
        {
            return Err(changed());
        }
        self.current()
    }
}
