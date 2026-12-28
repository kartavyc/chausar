//! Private IPC for managing explicitly entered sign-ins on this desktop's engine.

use crate::engine::{Conn, Engine};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::fs::File;
use std::io::Read;
use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use tauri::{
    Manager, Webview, Wry,
    ipc::{Invoke, InvokeBody},
};

pub(crate) const COMMAND: &str = "saved_signins";
const MAX_REQUEST: usize = 32 * 1024;
const MAX_REPLY: u64 = 256 * 1024;
const PROOF: &str = "x-chausar-saved-signins";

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
}

impl Operation {
    fn allowed(self, trusted: bool, interactive: impl FnOnce() -> bool) -> bool {
        trusted && (matches!(self, Self::Lock) || interactive())
    }

    fn fields(self) -> &'static [&'static str] {
        match self {
            Self::List | Self::Unlock | Self::Lock => &["profile"],
            Self::Create => &["profile", "origin", "username", "password"],
            Self::Update => &["profile", "id", "revision", "origin", "username", "password"],
            Self::Delete => &["profile", "id", "revision"],
        }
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
        let fields = call.op.fields();
        (input.len() == fields.len()
            && fields.iter().all(|field| input.get(*field).is_some_and(Value::is_string)))
        .then_some(call)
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
    let engine = view.state::<Arc<Engine>>().inner().clone();
    let Some(conn) = engine.connection() else {
        resolver.resolve(unavailable());
        return;
    };
    let view = view.clone();
    resolver.respond_async(async move {
        let reply = tauri::async_runtime::spawn_blocking(move || {
            let current = || allowed(&view, call.op) && engine.while_connected(&conn, || ()).is_some();
            let Some(body) = call.encode() else { return invalid() };
            if !current() {
                return denied();
            }
            let reply = post(&engine.home, &conn, &body, &current);
            if current() { reply.unwrap_or_else(unavailable) } else { denied() }
        })
        .await;
        Ok(reply.unwrap_or_else(|_| unavailable()))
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
    endpoint: &str,
    owner: &str,
    direct: &str,
) -> ureq::RequestBuilder<ureq::typestate::WithBody> {
    agent
        .post(endpoint)
        .header("authorization", format!("Bearer {owner}"))
        .header(PROOF, direct)
        .header("content-type", "application/json")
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

fn post(home: &Path, conn: &Conn, body: &[u8], admit: impl FnOnce() -> bool) -> Option<Value> {
    let listener = Listener::read(home)?;
    let endpoint = listener.endpoint(conn)?;
    let token = read_small(home, "saved-signins.token", 64)?;
    let direct = proof(&token)?;
    let agent = agent();
    let request = request(&agent, &endpoint, &conn.token, direct);
    if Listener::read(home).as_ref() != Some(&listener) || !admit() {
        return None;
    }
    let mut response = request.send(body).ok()?;
    let status = response.status();
    if status.is_redirection() {
        return None;
    }
    let body = response.body_mut().with_config().limit(MAX_REPLY).read_json().ok()?;
    if Listener::read(home).as_ref() != Some(&listener) {
        return None;
    }
    reply(status.as_u16(), body)
}

#[cfg(test)]
mod tests;
