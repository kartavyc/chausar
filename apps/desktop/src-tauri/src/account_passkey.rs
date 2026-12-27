//! The system browser receives a ceremony URL. An attempt can be settled only
//! by its requesting window against the same local engine connection.
mod lifecycle;

use crate::account_browser::{self, CallError, local_engine, open_browser};
use crate::engine::{Conn, Engine};
use lifecycle::{AttemptSlot, WindowLifetime, WindowTicket};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use tauri::{
    Manager, Resource, Url, Window, Wry,
    ipc::{Invoke, InvokeBody, InvokeError},
};

#[derive(Default)]
pub struct Passkeys(AttemptSlot<WindowAttempt>);

#[derive(Clone)]
struct WindowAttempt {
    engine: Conn,
    id: String,
    launch_failed: Option<Arc<AtomicBool>>,
}

#[derive(Deserialize)]
struct Args {
    address: String,
    request: Request,
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Request {
    Setup,
    Start { intent: Intent },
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
    Started { attempt: String, browser: bool },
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

fn operation<T: DeserializeOwned>(engine: &Conn, op: &str, input: Value) -> Result<T, &'static str> {
    account_browser::operation(engine, op, input).map_err(|error| match error {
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

impl WindowAttempt {
    fn matches(&self, engine: &Conn, attempt: &str) -> bool {
        &self.engine == engine && self.id == attempt
    }

    fn cancel(&self) -> Result<ResultState, &'static str> {
        operation(&self.engine, "account.passkey_cancel", json!({ "attempt": self.id }))
    }
}

impl Passkeys {
    fn handle(
        &self,
        engine: &Engine,
        window: &WindowTicket,
        address: &str,
        request: Request,
    ) -> Result<ResultState, &'static str> {
        let engine = engine.conn().ok_or("engine")?;
        if address != engine.url || !local_engine(address) {
            return Err("local");
        }
        let settling = matches!(&request, Request::Cancel { .. } | Request::Finish { .. });
        let expired = if settling { Ok(ResultState::Expired) } else { Err("expired") };
        let cancelling = matches!(&request, Request::Cancel { .. });
        let reply = self.0.run(
            window,
            |attempt| {
                let _ = attempt.cancel();
            },
            |current| match request {
                Request::Setup => {
                    let setup = operation(&engine, "account.passkey_status", json!({}))?;
                    Ok(ResultState::Setup { setup })
                }
                Request::Start { intent } => {
                    let input = serde_json::to_value(intent).map_err(|_| "engine")?;
                    if !window.is_current() {
                        return Err("expired");
                    }
                    let Browser { attempt: id, authorization } =
                        operation(&engine, "account.passkey_begin", input)?;
                    let mut open = WindowAttempt { engine, id, launch_failed: None };
                    // Begin may return after close. Publish and launch together under the
                    // window gate so close can only precede or follow the browser handoff.
                    let result = window
                        .while_current(|| {
                            open.launch_failed = authorization
                                .map(|address| {
                                    authorization_url(&address).ok_or("browser").and_then(open_browser)
                                })
                                .transpose()?;
                            let result = ResultState::Started {
                                attempt: open.id.clone(),
                                browser: open.launch_failed.is_some(),
                            };
                            *current = Some((window.clone(), open.clone()));
                            Ok(result)
                        })
                        .unwrap_or(Err("expired"));
                    if result.is_err() {
                        let _ = open.cancel();
                    }
                    result
                }
                Request::Finish { attempt } | Request::Cancel { attempt } => {
                    let Some((_, open)) = current
                        .as_ref()
                        .filter(|(owner, open)| owner.matches(window) && open.matches(&engine, &attempt))
                    else {
                        return Ok(ResultState::Expired);
                    };
                    let failed = open.launch_failed.as_ref().is_some_and(|f| f.load(Ordering::Acquire));
                    let op = if cancelling || failed {
                        "account.passkey_cancel"
                    } else {
                        "account.passkey_finish"
                    };
                    let input = json!({ "attempt": attempt });
                    // This is the admission point for settlement. A call already in
                    // flight may finish while the window closes.
                    if !window.is_current() {
                        return Ok(ResultState::Expired);
                    }
                    let result = operation(&engine, op, input)?;
                    if !matches!(result, ResultState::Waiting) {
                        *current = None;
                    }
                    if failed && !cancelling { Err("browser") } else { Ok(result) }
                }
            },
        );
        if window.is_current() { reply.unwrap_or(expired) } else { expired }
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
    if !cfg!(desktop) || view.label() == "compact" || view.label() != window.label() {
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
    let Ok(Args { address, request }) = Args::deserialize(body) else {
        resolver.reject("engine");
        return;
    };
    let engine = window.state::<Arc<Engine>>().inner().clone();
    let passkeys = window.state::<Arc<Passkeys>>().inner().clone();
    resolver.respond_async(async move {
        tauri::async_runtime::spawn_blocking(move || passkeys.handle(&engine, &ticket, &address, request))
            .await
            .map_err(|_| InvokeError::from("engine"))?
            .map_err(InvokeError::from)
    });
}

pub fn reopen_window(window: &Window) {
    lifetime(window).reopen();
}

pub fn close_window(window: &Window) {
    let Some(closed) = lifetime(window).close() else { return };
    let passkeys = window.state::<Arc<Passkeys>>().inner().clone();
    drop(tauri::async_runtime::spawn_blocking(move || {
        passkeys.0.cleanup(&closed, |attempt| {
            let _ = attempt.cancel();
        });
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_exact_loopback_browser_url_can_open() {
        let suffix = "passkey/0123456789abcdef0123456789abcdef/";
        assert!(authorization_url(&format!("http://localhost:43123/{suffix}")).is_some());
        for root in [
            "https://localhost:43123",
            "http://localhost",
            "http://127.0.0.1:43123",
            "http://other.localhost:43123",
            "http://user@localhost:43123",
            "http://localhost:0",
            "http://localhost:80",
            "http://LOCALHOST:43123",
        ] {
            assert!(authorization_url(&format!("{root}/{suffix}")).is_none(), "{root}");
        }
        let url = format!("http://localhost:43123/{suffix}");
        for bad in [format!("{url}?auth=none"), format!("{url}#fragment"), url.trim_end_matches('/').into()] {
            assert!(authorization_url(&bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn settling_an_attempt_requires_the_same_id_and_engine() {
        let mut engine = Conn {
            url: "http://127.0.0.1:1234".into(),
            token: "synthetic".into(),
            version: "test".into(),
            pid: 12,
        };
        let attempt = WindowAttempt { engine: engine.clone(), id: "test".into(), launch_failed: None };
        assert!(attempt.matches(&engine, "test"));
        assert!(!attempt.matches(&engine, "different"));
        engine.pid += 1;
        assert!(!attempt.matches(&engine, "test"));
    }
}
