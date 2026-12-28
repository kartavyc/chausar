//! The system browser receives a ceremony URL. An attempt can be settled only
//! by its requesting window against the same local engine connection.
mod lifecycle;

use crate::account_browser::{self, CallError, local_engine, open_browser};
use crate::engine::{Conn, Engine};
use lifecycle::{AttemptTicket, WindowLifetime, WindowTicket};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use tauri::{
    Manager, Resource, Url, Window, Wry,
    ipc::{Invoke, InvokeBody, InvokeError},
};

#[derive(Default)]
pub struct Passkeys(Mutex<Option<WindowAttempt>>);

struct WindowAttempt {
    owner: AttemptTicket,
    id: String,
    launch_failed: Option<Arc<AtomicBool>>,
}

struct Active<'a> {
    engine: &'a Engine,
    ticket: AttemptTicket,
}

impl Active<'_> {
    fn while_current<T>(&self, work: impl FnOnce() -> T) -> Option<T> {
        self.engine.while_connected(self.ticket.conn(), || self.ticket.while_current(work))?
    }

    fn is_current(&self) -> bool {
        self.while_current(|| ()).is_some()
    }
}

#[derive(Deserialize)]
struct Args {
    address: String,
    token: String,
    request: Request,
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Request {
    Setup,
    Start { attempt: String, intent: Intent },
    Finish { attempt: String },
    Cancel { attempt: String },
}

#[derive(Deserialize, Serialize)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
pub enum Intent {
    SignIn { email: String },
    Enroll { account_id: String, session: String, label: String },
    Remove { account_id: String, session: String, id: String },
}

#[derive(Deserialize, Serialize)]
pub struct Setup {
    account_id: Option<String>,
    session: Option<String>,
    keys: Vec<Passkey>,
    email_proof: bool,
    can_sign_in: bool,
    limit: usize,
}

#[derive(Deserialize, Serialize)]
struct Passkey {
    id: String,
    label: String,
    created_at: i64,
}

#[derive(Deserialize)]
struct Browser {
    attempt: String,
    authorization: Option<String>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    SignIn,
    Enroll,
    Remove,
}

#[derive(Deserialize, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum ResultState {
    Setup { setup: Setup },
    Started { browser: bool },
    Waiting,
    Complete { mode: Mode },
    Cancelled,
    Expired,
    Rejected,
}

fn authorization_url(address: &str) -> Option<Url> {
    let url = Url::parse(address).ok()?;
    let nonce = url.path().strip_prefix("/passkey/")?.strip_suffix('/')?;
    let good = url.scheme() == "http"
        && url.host_str() == Some("localhost")
        && url.port().is_some()
        && url.port() != Some(0)
        && url.username().is_empty()
        && url.password().is_none()
        && url.query().is_none()
        && url.fragment().is_none()
        && nonce.len() == 32
        && nonce.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        && url.as_str() == address;
    good.then_some(url)
}

trait PasskeyIo {
    fn operation<T: DeserializeOwned>(
        &self,
        conn: &Conn,
        op: &str,
        input: Value,
        admit: impl FnOnce() -> bool,
    ) -> Result<T, &'static str>;

    fn open_browser(&self, url: Url) -> Result<Arc<AtomicBool>, &'static str>;
}

struct Native;

impl PasskeyIo for Native {
    fn operation<T: DeserializeOwned>(
        &self,
        conn: &Conn,
        op: &str,
        input: Value,
        admit: impl FnOnce() -> bool,
    ) -> Result<T, &'static str> {
        account_browser::operation_if(conn, op, input, admit).ok_or("expired")?.map_err(|error| match error {
            CallError::Local => "local",
            CallError::Engine => "engine",
            CallError::Rejected(code) => match code.as_str() {
                "conflict" => "conflict",
                "not_allowed_now" => "changed",
                "missing" => "missing",
                "auth_required" => "proof",
                "not_found" => "unavailable",
                "denied" => "local",
                _ => "engine",
            },
        })
    }

    fn open_browser(&self, url: Url) -> Result<Arc<AtomicBool>, &'static str> {
        open_browser(url)
    }
}

impl WindowAttempt {
    fn cancel(&self, io: &impl PasskeyIo) {
        let _: Result<ResultState, _> =
            io.operation(self.owner.conn(), "account.passkey_cancel", json!({ "attempt": self.id }), || true);
    }
}

impl Passkeys {
    fn setup(
        &self,
        engine: &Engine,
        conn: &Arc<Conn>,
        window: &WindowTicket,
        io: &impl PasskeyIo,
    ) -> Result<ResultState, &'static str> {
        let current = || engine.while_connected(conn, || window.is_current()) == Some(true);
        let setup = io.operation(conn, "account.passkey_status", json!({}), current);
        if current() { Ok(ResultState::Setup { setup: setup? }) } else { Err("expired") }
    }

    fn start(
        &self,
        active: &Active<'_>,
        intent: Intent,
        io: &impl PasskeyIo,
    ) -> Result<ResultState, &'static str> {
        let result = self.begin(active, intent, io);
        if result.is_err() {
            active.ticket.retire();
        }
        result
    }

    fn begin(
        &self,
        active: &Active<'_>,
        intent: Intent,
        io: &impl PasskeyIo,
    ) -> Result<ResultState, &'static str> {
        let mut current = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if !active.is_current() {
            return Err("expired");
        }
        // A fresh Start can reach the worker before deferred cleanup.
        if current.as_ref().is_some_and(|open| {
            !open.owner.is_current() || !Arc::ptr_eq(active.ticket.conn(), open.owner.conn())
        }) && let Some(old) = current.take()
        {
            old.owner.retire();
            old.cancel(io);
        }
        if current.is_some() {
            return Err("conflict");
        }

        let input = serde_json::to_value(intent).map_err(|_| "engine")?;
        let reply =
            io.operation(active.ticket.conn(), "account.passkey_begin", input, || active.is_current());
        let Browser { attempt: id, authorization } = match reply {
            Ok(reply) => reply,
            Err(reason) => return Err(if active.is_current() { reason } else { "expired" }),
        };
        let mut open = WindowAttempt { owner: active.ticket.clone(), id, launch_failed: None };
        // The short gates cover the actual launch. Begin's HTTP wait is outside them.
        let result = active
            .while_current(|| {
                open.launch_failed = authorization
                    .map(|address| {
                        authorization_url(&address).ok_or("browser").and_then(|url| io.open_browser(url))
                    })
                    .transpose()?;
                Ok(ResultState::Started { browser: open.launch_failed.is_some() })
            })
            .unwrap_or(Err("expired"));
        if result.is_ok() && active.is_current() {
            *current = Some(open);
            result
        } else {
            open.cancel(io);
            if active.is_current() { result } else { Err("expired") }
        }
    }

    fn finish(&self, active: &Active<'_>, io: &impl PasskeyIo) -> Result<ResultState, &'static str> {
        let mut current = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let Some(open) = current.as_ref().filter(|open| open.owner.matches(&active.ticket)) else {
            return Ok(ResultState::Expired);
        };
        let failed = open.launch_failed.as_ref().is_some_and(|flag| flag.load(Ordering::Acquire));
        let op = if failed { "account.passkey_cancel" } else { "account.passkey_finish" };
        let result =
            io.operation(open.owner.conn(), op, json!({ "attempt": open.id }), || active.is_current());
        match result {
            Ok(ResultState::Waiting) if active.is_current() => Ok(ResultState::Waiting),
            Ok(result) if !matches!(result, ResultState::Waiting) => {
                *current = None;
                let still_current =
                    active.engine.while_connected(active.ticket.conn(), || active.ticket.retire());
                if still_current != Some(true) {
                    active.ticket.retire();
                    return Ok(ResultState::Expired);
                }
                if failed { Err("browser") } else { Ok(result) }
            }
            Err(reason) if active.is_current() => Err(reason),
            _ => {
                active.ticket.retire();
                if let Some(open) = current.take() {
                    open.cancel(io);
                }
                Ok(ResultState::Expired)
            }
        }
    }

    fn cleanup(&self, matches: impl FnOnce(&WindowAttempt) -> bool, io: &impl PasskeyIo) {
        let mut current = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if current.as_ref().is_some_and(matches)
            && let Some(open) = current.take()
        {
            open.cancel(io);
        }
    }
}

impl Resource for WindowLifetime {}

fn lifetime(window: &Window) -> Arc<WindowLifetime> {
    // Tauri window equality uses the label. Its resource table belongs to the
    // actual window, even if another window later has the same label.
    let mut resources = window.resources_table();
    let existing =
        resources.names().find(|(_, name)| name == std::any::type_name::<WindowLifetime>()).map(|(id, _)| id);
    if let Some(existing) = existing {
        return resources.get(existing).expect("passkey window lifetime");
    }
    let lifetime = Arc::new(WindowLifetime::default());
    resources.add_arc(lifetime.clone());
    lifetime
}

// Capture the lifetime at IPC dispatch, before Tauri queues async command work.
pub fn invoke_handler(next: impl Fn(Invoke<Wry>) -> bool) -> impl Fn(Invoke<Wry>) -> bool {
    move |invoke| {
        if invoke.message.command() != "desktop_account_passkey" {
            return next(invoke);
        }
        invoke_passkey(invoke);
        true
    }
}

fn invoke_passkey(Invoke { message, resolver, .. }: Invoke<Wry>) {
    let view = message.webview_ref();
    let window = view.window();
    if !cfg!(desktop) || crate::dock::is_dock(view.label()) || view.label() != window.label() {
        resolver.reject("unavailable");
        return;
    }
    let ticket = lifetime(&window).ticket();
    if !view.url().is_ok_and(|url| crate::permissions::local(view.label(), &url)) {
        resolver.reject("local");
        return;
    }
    let Some(ticket) = ticket else {
        resolver.reject("expired");
        return;
    };
    let InvokeBody::Json(body) = message.payload() else {
        resolver.reject("engine");
        return;
    };
    let Ok(Args { address, token, request }) = Args::deserialize(body) else {
        resolver.reject("engine");
        return;
    };
    let engine = window.state::<Arc<Engine>>().inner().clone();
    let passkeys = window.state::<Arc<Passkeys>>().inner().clone();

    // Register and invalidate at IPC dispatch, before waiting for the worker or a server ID.
    if let Request::Cancel { attempt } = request {
        let Some(cancelled) = ticket.cancel(&attempt) else {
            resolver.resolve(ResultState::Expired);
            return;
        };
        drop(tauri::async_runtime::spawn_blocking(move || {
            passkeys.cleanup(|open| open.owner.matches(&cancelled), &Native);
        }));
        resolver.resolve(ResultState::Cancelled);
        return;
    }
    if let Request::Finish { attempt } = request {
        let Some(attempt) = ticket.find(&attempt) else {
            resolver.resolve(ResultState::Expired);
            return;
        };
        respond(resolver, move || passkeys.finish(&Active { engine: &engine, ticket: attempt }, &Native));
        return;
    }
    let Some(conn) = engine.connection() else {
        resolver.reject("engine");
        return;
    };
    if address != conn.url || token != conn.token || !local_engine(&address) {
        resolver.reject("local");
        return;
    }
    match request {
        Request::Setup => respond(resolver, move || passkeys.setup(&engine, &conn, &ticket, &Native)),
        Request::Start { attempt, intent } => {
            let attempt = engine
                .while_connected(&conn, || ticket.start(attempt, conn.clone()))
                .unwrap_or(Err("expired"));
            match attempt {
                Ok(attempt) => respond(resolver, move || {
                    passkeys.start(&Active { engine: &engine, ticket: attempt }, intent, &Native)
                }),
                Err(reason) => resolver.reject(reason),
            }
        }
        Request::Finish { .. } | Request::Cancel { .. } => unreachable!(),
    }
}

fn respond(
    resolver: tauri::ipc::InvokeResolver<Wry>,
    work: impl FnOnce() -> Result<ResultState, &'static str> + Send + 'static,
) {
    resolver.respond_async(async move {
        tauri::async_runtime::spawn_blocking(work)
            .await
            .map_err(|_| InvokeError::from("engine"))?
            .map_err(InvokeError::from)
    });
}

pub fn reopen_window(window: &Window) {
    lifetime(window).reopen();
}

pub fn close_window(window: &Window) {
    let Some(closed) = lifetime(window).close_opening() else { return };
    let passkeys = window.state::<Arc<Passkeys>>().inner().clone();
    drop(tauri::async_runtime::spawn_blocking(move || {
        passkeys.cleanup(|open| open.owner.window.matches(&closed), &Native);
    }));
}

#[cfg(test)]
mod tests;
