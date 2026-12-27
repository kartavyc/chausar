//! The host's optional organization identity. A browser return is accepted once, then Google
//! must verify the identity before the requesting desktop can install an account session.
mod callback;
mod provider;
#[cfg(test)]
mod tests;

use chausar_kernel::rusqlite::{Connection, params};
use chausar_kernel::{
    Code, Ctx, DONE, Done, Effect, Empty, Error, HOUR, Op, Result, Secret, Setup, Vault, new_id,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::{net::TcpListener, time::Instant};
use tokio_util::sync::CancellationToken;

const CONFIG: &str = "account:google_workspace";
const WINDOW: Duration = Duration::from_secs(300);
const GENERATION: &str = "organization_login";

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SetupInput {
    google_workspace: Option<Registration>,
    disable: bool,
}

#[derive(Deserialize, JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
struct Registration {
    domain: String,
    client_id: String,
    client_secret: String,
}

#[derive(Deserialize, Serialize)]
struct Saved {
    revision: String,
    registration: Registration,
}

pub(super) struct GoogleWorkspace {
    domain: String,
    client_id: String,
    client_secret: Secret,
    revision: String,
}

#[derive(Serialize, JsonSchema)]
struct OrganizationStatus {
    domain: Option<String>,
}

#[derive(Serialize, JsonSchema)]
struct OpenBrowser {
    attempt: String,
    authorization: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Begin {
    domain: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Selection {
    attempt: String,
}

#[derive(Clone, Copy, Serialize, JsonSchema)]
#[serde(tag = "state", rename_all = "snake_case")]
enum Status {
    Waiting,
    Checking,
    SignedIn,
    Cancelled,
    Expired,
    Rejected,
    Failed,
}

enum Phase {
    Waiting,
    Checking,
    Verified(String),
    SignedIn,
    Cancelled,
    Expired,
    Rejected,
    Failed,
}

impl Phase {
    fn is_pending(&self) -> bool {
        matches!(self, Self::Waiting | Self::Checking | Self::Verified(_))
    }
}

#[derive(Default)]
struct Attempts(Mutex<Option<Attempt>>);

struct Attempt {
    id: String,
    phase: Arc<Mutex<Phase>>,
    expires: Instant,
    stop: CancellationToken,
    config_revision: String,
    desktop_session: Value,
}

impl Drop for Attempt {
    fn drop(&mut self) {
        self.stop.cancel();
    }
}

fn require_host(c: &Ctx) -> Result<()> {
    if c.is_host_owner() {
        Ok(())
    } else {
        Err(Error::new(Code::Denied, "Organization sign-in is available on the host computer."))
    }
}

fn configuration(c: &Ctx, db: &Connection) -> Result<Option<GoogleWorkspace>> {
    c.k.vault()
        .versioned_in(db, CONFIG)?
        .map(|(secret, _)| {
            let saved: Saved = serde_json::from_str(secret.expose())
                .map_err(|_| Error::unavailable("Set up organization sign-in again on this computer."))?;
            Ok(GoogleWorkspace {
                domain: saved.registration.domain,
                client_id: saved.registration.client_id,
                client_secret: Secret::new(saved.registration.client_secret),
                revision: saved.revision,
            })
        })
        .transpose()
}

fn good_domain(domain: &str) -> bool {
    domain.len() <= 253
        && domain.contains('.')
        && domain.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
}

fn configure(c: &Ctx, input: SetupInput) -> Result<Done> {
    require_host(c)?;
    let next = match (input.disable, input.google_workspace) {
        (true, None) => None,
        (false, Some(mut registration)) => {
            registration.domain = registration.domain.trim().to_ascii_lowercase();
            let client = registration.client_id.strip_suffix(".apps.googleusercontent.com");
            if !good_domain(&registration.domain)
                || !client.is_some_and(|s| {
                    !s.is_empty()
                        && s.len() <= 128
                        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
                })
                || registration.client_secret.is_empty()
                || registration.client_secret.len() > 256
                || !registration.client_secret.bytes().all(|b| b.is_ascii_graphic())
            {
                return Err(Error::invalid(
                    "Enter a Google Workspace domain and desktop OAuth client settings.",
                ));
            }
            Some(Secret::new(serde_json::to_string(&Saved {
                revision: new_id("organization_settings"),
                registration,
            })?))
        }
        _ => {
            return Err(Error::invalid("Supply the organization settings or turn off organization sign-in."));
        }
    };
    // Order configuration, cancellation and installation against the same host attempt.
    let attempts = attempts(c)?;
    let mut active = attempts.0.lock().unwrap_or_else(|e| e.into_inner());
    c.write(|tx| {
        match &next {
            Some(config) => c.k.vault().put(tx, CONFIG, config)?,
            None => {
                Vault::remove_named(tx, CONFIG)?;
            }
        }
        if tx.execute(
            "DELETE FROM account_sessions WHERE device='host' AND substr(generation,1,?1)=?2",
            params![GENERATION.len() + 1, format!("{GENERATION}_")],
        )? > 0
        {
            super::changed(tx, true)?;
        }
        Ok(())
    })?;
    *active = None;
    Ok(DONE)
}

fn attempts(c: &Ctx) -> Result<Arc<Attempts>> {
    c.k.ext().ok_or_else(|| Error::internal("organization sign-in service unavailable"))
}

async fn begin(c: Ctx, input: Begin) -> Result<OpenBrowser> {
    require_host(&c)?;
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .map_err(|_| Error::unavailable("Could not open a local return address for organization sign-in."))?;
    let host = listener.local_addr()?.to_string();
    let redirect_uri = format!("http://{host}{}", callback::PATH);
    let attempts = attempts(&c)?;
    let mut active = attempts.0.lock().unwrap_or_else(|e| e.into_inner());
    if active.as_ref().is_some_and(|a| {
        a.expires > Instant::now() && a.phase.lock().unwrap_or_else(|e| e.into_inner()).is_pending()
    }) {
        return Err(Error::conflict(
            "Organization sign-in is already in progress. Finish it or cancel it first.",
        ));
    }
    let (config, desktop_session) = c.read(|db| {
        let db = db.unchecked_transaction()?;
        let now = c.k.now();
        if super::session(&db, "host", now)?.is_some() {
            return Err(Error::conflict("Sign out of the current account first."));
        }
        let config = configuration(&c, &db)?.ok_or_else(|| {
            Error::missing("account", "Set up organization sign-in on this computer first.")
        })?;
        if config.domain != input.domain {
            return Err(Error::new(
                Code::NotAllowedNow,
                "Organization sign-in settings changed. Check the organization and try again.",
            ));
        }
        Ok((config, super::desktop_scope(&db, now)?.1))
    })?;
    let provider = match c.k.ext::<provider::Provider>() {
        Some(provider) => (*provider).clone(),
        None => provider::Provider::google()?,
    };
    let state = provider::random()?;
    let verifier = Secret::new(provider::random()?);
    let authorization = provider::authorization(&config, &state, &verifier, &redirect_uri).to_string();
    let stop = c.k.stopping().child_token();
    let expires = Instant::now() + WINDOW;
    let phase = Arc::new(Mutex::new(Phase::Waiting));
    let id = provider::random()?;
    *active = Some(Attempt {
        id: id.clone(),
        phase: phase.clone(),
        expires,
        stop: stop.clone(),
        config_revision: config.revision.clone(),
        desktop_session,
    });
    let listener_stop = stop.child_token();
    let reply = callback::listen(listener, host, state, expires, listener_stop.clone());
    tokio::spawn(async move {
        let wait = async {
            let reply = reply.await;
            listener_stop.cancel();
            match reply {
                Ok(callback::Reply::Code(code)) => {
                    {
                        let mut phase = phase.lock().unwrap_or_else(|e| e.into_inner());
                        if !matches!(*phase, Phase::Waiting) || stop.is_cancelled() {
                            return Phase::Cancelled;
                        }
                        *phase = Phase::Checking;
                    }
                    provider.verify(&config, code, &verifier, &redirect_uri).await
                }
                Ok(callback::Reply::Cancelled) => Phase::Cancelled,
                Ok(callback::Reply::Rejected) => Phase::Rejected,
                Err(_) => Phase::Failed,
            }
        };
        let result = tokio::select! {
            biased;
            _ = stop.cancelled() => return,
            _ = tokio::time::sleep_until(expires) => Phase::Expired,
            result = wait => result,
        };
        listener_stop.cancel();
        drop(config);
        drop(verifier);
        {
            let mut phase = phase.lock().unwrap_or_else(|e| e.into_inner());
            if phase.is_pending() && !stop.is_cancelled() {
                *phase = result;
            }
            if !phase.is_pending() {
                return;
            }
        }
        tokio::select! {
            _ = stop.cancelled() => {},
            _ = tokio::time::sleep_until(expires) => {
                let mut phase = phase.lock().unwrap_or_else(|e| e.into_inner());
                if phase.is_pending() { *phase = Phase::Expired; }
            },
        }
    });
    Ok(OpenBrowser { attempt: id, authorization })
}

fn settle(c: &Ctx, input: Selection, cancel: bool) -> Result<Status> {
    require_host(c)?;
    let attempts = attempts(c)?;
    let active = attempts.0.lock().unwrap_or_else(|e| e.into_inner());
    let Some(attempt) = active.as_ref().filter(|a| a.id == input.attempt && a.expires > Instant::now())
    else {
        return Ok(Status::Expired);
    };
    let mut phase = attempt.phase.lock().unwrap_or_else(|e| e.into_inner());
    if cancel && phase.is_pending() {
        *phase = Phase::Cancelled;
        attempt.stop.cancel();
    }
    Ok(match &*phase {
        Phase::Waiting => Status::Waiting,
        Phase::Checking => Status::Checking,
        Phase::Cancelled => Status::Cancelled,
        Phase::Expired => Status::Expired,
        Phase::Rejected => Status::Rejected,
        Phase::Failed => Status::Failed,
        Phase::SignedIn => Status::SignedIn,
        Phase::Verified(email) => {
            let installed = c.write(|tx| {
                if attempt.stop.is_cancelled()
                    || attempt.expires <= Instant::now()
                    || configuration(c, tx)?.is_none_or(|cfg| cfg.revision != attempt.config_revision)
                    || super::desktop_scope(tx, tx.now)?.1 != attempt.desktop_session
                    || super::session(tx, "host", tx.now)?.is_some()
                {
                    return Ok(false);
                }
                super::codes::close(tx, Some("host"))?;
                super::install_session(tx, "host", email, HOUR, GENERATION)?;
                Ok(true)
            });
            attempt.stop.cancel();
            match installed {
                Ok(true) => {
                    *phase = Phase::SignedIn;
                    Status::SignedIn
                }
                Ok(false) => {
                    *phase = Phase::Expired;
                    Status::Expired
                }
                Err(_) => {
                    *phase = Phase::Failed;
                    Status::Failed
                }
            }
        }
    })
}

pub(super) fn sign_out_host(c: &Ctx) -> Result<Done> {
    let attempts = attempts(c)?;
    let mut active = attempts.0.lock().unwrap_or_else(|e| e.into_inner());
    let result = c.write(|tx| super::sign_out(c, tx))?;
    *active = None;
    Ok(result)
}

pub(super) fn register(s: &mut Setup) {
    s.provide(Arc::new(Attempts::default()));
    s.ops.add(
        Op::new(Effect::Admin, "account.configure_organization", "Set up organization sign-in")
            .ui_only()
            .shows(|_| vec![]),
        |c: Ctx, input: SetupInput| async move { configure(&c, input) },
    );
    s.ops.add(
        Op::read("account.organization_status", "Check organization sign-in setup").ui_only(),
        |c: Ctx, _: Empty| async move {
            require_host(&c)?;
            c.read(|db| Ok(OrganizationStatus { domain: configuration(&c, db)?.map(|cfg| cfg.domain) }))
        },
    );
    s.ops.add(
        Op::new(Effect::Admin, "account.organization_begin", "Start organization sign-in")
            .ui_only()
            .shows(|_| vec![]),
        begin,
    );
    s.ops.add(
        Op::new(Effect::Admin, "account.organization_finish", "Finish organization sign-in")
            .ui_only()
            .shows(|_| vec![]),
        |c: Ctx, input: Selection| async move { settle(&c, input, false) },
    );
    s.ops.add(
        Op::new(Effect::Admin, "account.organization_cancel", "Cancel organization sign-in")
            .ui_only()
            .shows(|_| vec![]),
        |c: Ctx, input: Selection| async move { settle(&c, input, true) },
    );
}
