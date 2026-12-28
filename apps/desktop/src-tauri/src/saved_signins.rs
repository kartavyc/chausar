//! Private IPC for managing saved sign-ins on this desktop's engine.

mod import;
mod session;

use crate::engine::{Conn, Engine};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
pub(crate) use session::Sessions;
use std::fs::File;
use std::io::Read;
use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use tauri::{
    AppHandle, Emitter, Manager, Webview, Wry,
    ipc::{Invoke, InvokeBody},
};

pub(crate) const COMMAND: &str = "saved_signins";
const RETIRED: &str = "saved-signins-retired";
const MAX_REQUEST: usize = 32 * 1024;
const MAX_REPLY: u64 = 256 * 1024;
const PROOF: &str = "x-chausar-saved-signins";
const SESSION: &str = "x-chausar-saved-signins-session";

#[derive(Clone, Copy, Deserialize, Serialize)]
enum Operation {
    #[serde(rename = "browser.saved_signins_list")]
    List,
    #[serde(rename = "browser.saved_signins_unlock")]
    Unlock,
    #[serde(rename = "browser.saved_signins_lock")]
    Lock,
    #[serde(rename = "browser.saved_signins_create")]
    Create,
    #[serde(rename = "browser.saved_signins_update")]
    Update,
    #[serde(rename = "browser.saved_signins_delete")]
    Delete,
    #[serde(rename = "browser.saved_signins_import")]
    Import,
    #[serde(rename = "browser.saved_signins_contacts_list")]
    ContactsList,
    #[serde(rename = "browser.saved_signins_contacts_unlock")]
    ContactsUnlock,
    #[serde(rename = "browser.saved_signins_contacts_lock")]
    ContactsLock,
    #[serde(rename = "browser.saved_signins_contacts_create")]
    ContactsCreate,
    #[serde(rename = "browser.saved_signins_contacts_update")]
    ContactsUpdate,
    #[serde(rename = "browser.saved_signins_contacts_delete")]
    ContactsDelete,
    #[serde(rename = "browser.saved_signins_contacts_fill")]
    ContactsFill,
}

impl Operation {
    fn allowed(self, trusted: bool, interactive: impl FnOnce() -> bool) -> bool {
        trusted && (matches!(self, Self::Lock | Self::ContactsLock) || interactive())
    }

    fn fields(self) -> Option<&'static [&'static str]> {
        Some(match self {
            Self::List | Self::Unlock | Self::Lock | Self::Import => &["profile"],
            Self::Create => &["profile", "origin", "username", "password"],
            Self::Update => &["profile", "id", "revision", "origin", "username", "password"],
            Self::Delete | Self::ContactsDelete => &["profile", "id", "revision"],
            Self::ContactsList | Self::ContactsUnlock | Self::ContactsLock => &["profile"],
            Self::ContactsCreate | Self::ContactsUpdate => return None,
            Self::ContactsFill => &["profile", "id", "revision", "origin", "tab", "document", "field"],
        })
    }
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Call {
    op: Operation,
    input: Value,
    workspace: Option<String>,
}

impl Call {
    fn parse(body: &Value) -> Option<Self> {
        let call = Self::deserialize(body).ok()?;
        let input = call.input.as_object()?;
        let strings =
            |fields: &[&str]| fields.iter().all(|field| input.get(*field).is_some_and(Value::is_string));
        let valid = if let Some(fields) = call.op.fields() {
            input.len() == fields.len() && strings(fields)
        } else {
            let fields: &[&str] = match call.op {
                Operation::ContactsCreate => &["profile", "origin"],
                Operation::ContactsUpdate => &["profile", "id", "revision", "origin"],
                _ => return None,
            };
            let allowed = [
                "name",
                "email",
                "tel",
                "address-line1",
                "address-line2",
                "address-level2",
                "address-level1",
                "postal-code",
                "country-name",
            ];
            input.len() == fields.len() + 1
                && strings(fields)
                && input.get("fields").and_then(Value::as_object).is_some_and(|values| {
                    !values.is_empty()
                        && values
                            .iter()
                            .all(|(key, value)| allowed.contains(&key.as_str()) && value.is_string())
                })
        };
        let import_scope = !matches!(call.op, Operation::Import)
            || (call.workspace.as_deref().is_some_and(|workspace| !workspace.trim().is_empty())
                && input
                    .get("profile")
                    .and_then(Value::as_str)
                    .is_some_and(|profile| !profile.trim().is_empty()));
        (valid && import_scope).then_some(call)
    }

    fn encode(&self) -> Option<Vec<u8>> {
        let body = serde_json::to_vec(self).ok()?;
        (body.len() <= MAX_REQUEST).then_some(body)
    }
}

fn denied() -> Value {
    error("denied", "Manage saved browser sign-ins in the desktop app on this computer.")
}

fn invalid() -> Value {
    error("invalid_input", "Check the saved sign-in fields and try again.")
}

fn unavailable() -> Value {
    error("unavailable", "Chausar could not complete the saved sign-in request.")
}

fn error(code: &str, message: &str) -> Value {
    json!({ "error": { "code": code, "message": message } })
}

fn trusted(view: &Webview) -> bool {
    cfg!(desktop)
        && view
            .url()
            .is_ok_and(|url| crate::permissions::main_local(view.label(), view.window().label(), &url))
}

fn allowed(view: &Webview, op: Operation) -> bool {
    op.allowed(trusted(view), || {
        let window = view.window();
        window.is_visible().unwrap_or(false) && window.is_focused().unwrap_or(false)
    })
}

fn notify_retirement(app: AppHandle) {
    let dispatch = app.clone();
    // The keeper or supervisor can retire under a lock. Check windows and
    // dispatch the empty event on the main thread, regardless of focus.
    let _ = app.run_on_main_thread(move || {
        for window in dispatch.webview_windows().into_values() {
            if window
                .url()
                .is_ok_and(|url| crate::permissions::main_local(window.label(), window.label(), &url))
            {
                let _ = dispatch.emit_to(window.label(), RETIRED, ());
            }
        }
    });
}

pub(crate) fn dispatch(Invoke { message, resolver, .. }: Invoke<Wry>) {
    let view = message.webview_ref();
    if !trusted(view) {
        resolver.resolve(denied());
        return;
    }
    let InvokeBody::Json(body) = message.payload() else {
        resolver.resolve(invalid());
        return;
    };
    let Some(call) = Call::parse(body) else {
        resolver.resolve(invalid());
        return;
    };
    if !allowed(view, call.op) {
        resolver.resolve(denied());
        return;
    }
    let Some(body) = call.encode() else {
        resolver.resolve(invalid());
        return;
    };
    let engine = view.state::<Arc<Engine>>().inner().clone();
    let Some(conn) = engine.connection() else {
        resolver.resolve(unavailable());
        return;
    };
    let app = view.app_handle().clone();
    let Some(session) =
        engine.while_connected(&conn, || engine.saved_signins.current(move || notify_retirement(app)))
    else {
        resolver.resolve(unavailable());
        return;
    };
    let view = view.clone();
    let op = call.op;
    tauri::async_runtime::spawn(async move {
        let result = tauri::async_runtime::spawn_blocking({
            let (view, engine, conn, session) = (view.clone(), engine.clone(), conn.clone(), session.clone());
            move || {
                if matches!(op, Operation::Import) {
                    return Some(import::run(&call, &view, &engine, &conn, &session));
                }
                let current = || allowed(&view, op) && engine.while_connected(&conn, || ()).is_some();
                session.post(&engine.home, &conn, &body, current)
            }
        })
        .await
        .ok()
        .flatten();

        // Focus and the current attachment must still admit the response when
        // the IPC reply is actually dispatched, after the worker has finished.
        let main_view = view.clone();
        let main_resolver = resolver.clone();
        if view
            .run_on_main_thread(move || {
                if !allowed(&main_view, op) {
                    main_resolver.resolve(denied());
                    return;
                }
                if engine
                    .while_connected(&conn, || {
                        main_resolver.clone().resolve(session.response(result));
                    })
                    .is_none()
                {
                    main_resolver.resolve(denied());
                }
            })
            .is_err()
        {
            resolver.resolve(unavailable());
        }
    });
}

// The CLI publishes this identity after the listener and its direct proof are ready.
// Require the current home record to match the desktop's admitted connection.
#[derive(Deserialize, PartialEq, Eq)]
struct Listener {
    pid: u32,
    addr: SocketAddr,
    url: String,
    version: String,
    started_at: i64,
}

impl Listener {
    fn read(home: &Path) -> Option<Self> {
        serde_json::from_slice(&read_small(home, "engine.json", 16 * 1024)?).ok()
    }

    fn endpoint(&self, conn: &Conn) -> Option<String> {
        let origin = format!("http://{}", self.addr);
        (self.addr.ip().is_loopback()
            && self.addr.port() != 0
            && self.pid != 0
            && self.pid == conn.pid
            && self.url == conn.url
            && self.version == conn.version
            && origin == self.url.strip_suffix('/').unwrap_or(&self.url))
        .then(|| format!("{origin}/saved-signins"))
    }
}

fn read_small(home: &Path, name: &str, limit: u64) -> Option<Vec<u8>> {
    let path = home.join(name);
    if !path.symlink_metadata().ok()?.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    File::open(path).ok()?.take(limit + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 <= limit).then_some(bytes)
}

fn proof(bytes: &[u8]) -> Option<&str> {
    let token = std::str::from_utf8(bytes).ok()?;
    (bytes.len() == 64 && bytes.iter().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(b)))
        .then_some(token)
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .proxy(None)
        .max_redirects(0)
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(5)))
        .build()
        .new_agent()
}

fn request(
    agent: &ureq::Agent,
    method: session::Method,
    endpoint: &str,
    owner: &str,
    direct: &str,
    session: Option<&str>,
) -> ureq::RequestBuilder<ureq::typestate::WithBody> {
    let request = match method {
        session::Method::Attach => agent.put(endpoint),
        session::Method::Detach => agent.delete(endpoint).force_send_body(),
        session::Method::Call => agent.post(endpoint),
    }
    .header("authorization", format!("Bearer {owner}"))
    .header(PROOF, direct)
    .header("content-type", "application/json");
    if let Some(session) = session { request.header(SESSION, session) } else { request }
}

fn reply(status: u16, body: Value) -> Option<Value> {
    let envelope = body.as_object()?;
    if envelope.len() != 1 {
        return None;
    }
    match status {
        200..=299 if envelope.contains_key("ok") => Some(body),
        400..=599 if envelope.get("error").is_some_and(Value::is_object) => Some(body),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
