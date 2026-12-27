//! Passkeys prove an existing local account identity. The browser proves possession,
//! while a separate, direct owner request decides whether to apply the result.
mod browser;
mod ceremony;
mod store;
#[cfg(test)]
mod tests;

pub(super) use store::{email_proved, on_start};

use ceremony::{Phase, Verified};
use chausar_kernel::{Code, Ctx, Effect, Empty, Error, Op, Result, Setup};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use store::BoundIntent;
use tokio::{net::TcpListener, time::Instant};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

const WINDOW: Duration = Duration::from_secs(300);

#[derive(Deserialize, JsonSchema)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
enum Intent {
    SignIn { email: String },
    Enroll { account_id: String, session: String, label: String },
    Remove { account_id: String, session: String, id: String },
}

#[derive(Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Mode {
    SignIn,
    Enroll,
    Remove,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Selection {
    attempt: String,
}

#[derive(Serialize, JsonSchema)]
struct PasskeyInfo {
    id: String,
    label: String,
    created_at: i64,
}

#[derive(Serialize, JsonSchema)]
struct PasskeySetup {
    account_id: Option<String>,
    session: Option<String>,
    keys: Vec<PasskeyInfo>,
    email_proof: bool,
    can_sign_in: bool,
    limit: usize,
}

#[derive(Serialize, JsonSchema)]
struct OpenBrowser {
    attempt: String,
    authorization: Option<String>,
}

#[derive(Serialize, JsonSchema)]
#[serde(tag = "state", rename_all = "snake_case")]
enum Status {
    Waiting,
    Complete { mode: Mode },
    Cancelled,
    Expired,
    Rejected,
}

#[derive(Default)]
struct Attempts(Mutex<Option<Attempt>>);

struct Attempt {
    id: String,
    binding: BoundIntent,
    phase: Arc<Mutex<Phase>>,
    expires: Instant,
    stop: CancellationToken,
}

impl Attempt {
    fn live(&self) -> bool {
        !self.stop.is_cancelled() && self.expires > Instant::now()
    }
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
        Err(Error::new(Code::Denied, "Account passkeys are available to the owner on this computer."))
    }
}

fn stale() -> Error {
    Error::new(Code::NotAllowedNow, "The account changed. Start a new passkey request.")
}

fn proof_required() -> Error {
    Error::new(Code::AuthRequired, "Use a recent email sign-in or another passkey for this change.")
}

fn no_passkey() -> Error {
    Error::missing("account", "There is no passkey for this email account on this computer.")
}

fn attempts(c: &Ctx) -> Result<Arc<Attempts>> {
    c.k.ext().ok_or_else(|| Error::internal("account passkeys unavailable"))
}

async fn begin(c: Ctx, mut intent: Intent) -> Result<OpenBrowser> {
    require_host(&c)?;
    if let Intent::Enroll { label, .. } = &mut intent {
        *label = label.trim().to_owned();
        if label.is_empty() || label.chars().count() > 64 || label.chars().any(char::is_control) {
            return Err(Error::invalid("Enter a passkey name with up to 64 characters."));
        }
    }
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .map_err(|_| Error::unavailable("Could not open a local page for the passkey."))?;
    let port = listener.local_addr()?.port();
    let host = format!("localhost:{port}");
    let origin = format!("http://{host}");
    let attempts = attempts(&c)?;
    let mut active = attempts.0.lock().unwrap_or_else(|e| e.into_inner());
    let (binding, phase) = c.read(|db| {
        let db = db.unchecked_transaction()?;
        let now = c.k.now();
        if let Some(current) = active.as_ref()
            && current.live()
            && current.binding.valid(&db, now)?
            && !matches!(*current.phase.lock().unwrap_or_else(|e| e.into_inner()), Phase::Rejected)
        {
            return Err(Error::conflict(
                "A passkey request is already in progress. Finish it or cancel it first.",
            ));
        }
        let binding = BoundIntent::new(&db, now, intent)?;
        let phase = ceremony::prepare(&binding, &db, &origin)?;
        Ok((binding, phase))
    })?;

    let id = Uuid::new_v4().simple().to_string();
    let phase = Arc::new(Mutex::new(phase));
    let stop = c.k.stopping().child_token();
    let expires = Instant::now() + WINDOW;
    let authorization = if matches!(*phase.lock().unwrap_or_else(|e| e.into_inner()), Phase::Waiting(_)) {
        let path = format!("/passkey/{}/", Uuid::new_v4().simple());
        browser::listen(listener, host, &path, phase.clone(), expires, stop.clone());
        Some(format!("{origin}{path}"))
    } else {
        None
    };
    *active = Some(Attempt { id: id.clone(), binding, phase, expires, stop });
    Ok(OpenBrowser { attempt: id, authorization })
}

fn settle(c: &Ctx, input: Selection, cancel: bool) -> Result<Status> {
    require_host(c)?;
    let attempts = attempts(c)?;
    let mut active = attempts.0.lock().unwrap_or_else(|e| e.into_inner());
    let Some(attempt) = active.as_ref().filter(|a| a.id == input.attempt) else {
        return Ok(Status::Expired);
    };
    let status = if !attempt.live() {
        Status::Expired
    } else if cancel {
        Status::Cancelled
    } else {
        let mut phase = attempt.phase.lock().unwrap_or_else(|e| e.into_inner());
        match &*phase {
            Phase::Waiting(_) => {
                let valid = c.read(|db| {
                    let db = db.unchecked_transaction()?;
                    attempt.binding.valid(&db, c.k.now())
                })?;
                if valid {
                    return Ok(Status::Waiting);
                }
                Status::Expired
            }
            Phase::Rejected => Status::Rejected,
            Phase::Ready(_) => {
                let Phase::Ready(proof) = std::mem::replace(&mut *phase, Phase::Rejected) else {
                    unreachable!("checked phase under the same lock")
                };
                // Once taken, this proof cannot be retried, even if the transaction fails.
                drop(phase);
                let result = c.write(|tx| {
                    if !attempt.live() {
                        return Ok(Status::Expired);
                    }
                    attempt.binding.apply(tx, proof)
                });
                *active = None;
                return result;
            }
        }
    };
    *active = None;
    Ok(status)
}

pub(super) fn register(s: &mut Setup) {
    s.provide(Arc::new(Attempts::default()));
    s.ops.add(
        Op::read("account.passkey_status", "Check account passkeys on this computer").ui_only(),
        |c: Ctx, _: Empty| async move {
            require_host(&c)?;
            c.read(|db| {
                let db = db.unchecked_transaction()?;
                store::status(&db, c.k.now())
            })
        },
    );
    s.ops.add(
        Op::new(Effect::Admin, "account.passkey_begin", "Start an account passkey request")
            .ui_only()
            .shows(|_| vec![]),
        begin,
    );
    s.ops.add(
        Op::new(Effect::Admin, "account.passkey_finish", "Finish an account passkey request")
            .ui_only()
            .shows(|_| vec![]),
        |c: Ctx, input: Selection| async move { settle(&c, input, false) },
    );
    s.ops.add(
        Op::new(Effect::Admin, "account.passkey_cancel", "Cancel an account passkey request")
            .ui_only()
            .shows(|_| vec![]),
        |c: Ctx, input: Selection| async move { settle(&c, input, true) },
    );
}
