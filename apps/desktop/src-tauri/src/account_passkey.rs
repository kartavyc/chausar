//! The system browser receives a ceremony URL. An attempt can be settled only
//! by its requesting window against the same local engine connection.
use crate::account_browser::{self, CallError, local_engine, open_browser};
use crate::engine::{Conn, Engine};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use tauri::{Manager, Url, WebviewWindow};

#[derive(Default)]
pub struct Passkeys(Mutex<Option<WindowAttempt>>);

struct WindowAttempt {
    window: String,
    engine: Conn,
    id: String,
    launch_failed: Option<Arc<AtomicBool>>,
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
    fn belongs_to(&self, window: &str, engine: &Conn, attempt: &str) -> bool {
        self.window == window && &self.engine == engine && self.id == attempt
    }

    fn cancel(&self) -> Result<ResultState, &'static str> {
        operation(&self.engine, "account.passkey_cancel", json!({ "attempt": self.id }))
    }
}

impl Passkeys {
    fn handle(
        &self,
        engine: &Engine,
        label: &str,
        address: &str,
        request: Request,
    ) -> Result<ResultState, &'static str> {
        let engine = engine.conn().ok_or("engine")?;
        if address != engine.url || !local_engine(address) {
            return Err("local");
        }
        let mut current = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let cancelling = matches!(&request, Request::Cancel { .. });
        match request {
            Request::Setup => {
                let setup = operation(&engine, "account.passkey_status", json!({}))?;
                Ok(ResultState::Setup { setup })
            }
            Request::Start { intent } => {
                let Browser { attempt: id, authorization } = operation(
                    &engine,
                    "account.passkey_begin",
                    serde_json::to_value(intent).map_err(|_| "engine")?,
                )?;
                let mut open = WindowAttempt { window: label.into(), engine, id, launch_failed: None };
                if let Some(address) = authorization {
                    match authorization_url(&address).ok_or("browser").and_then(open_browser) {
                        Ok(failed) => open.launch_failed = Some(failed),
                        Err(error) => {
                            let _ = open.cancel();
                            return Err(error);
                        }
                    }
                }
                let result =
                    ResultState::Started { attempt: open.id.clone(), browser: open.launch_failed.is_some() };
                *current = Some(open);
                Ok(result)
            }
            Request::Finish { attempt } | Request::Cancel { attempt } => {
                let Some(open) = current.as_ref().filter(|a| a.belongs_to(label, &engine, &attempt)) else {
                    return Ok(ResultState::Expired);
                };
                let failed = open.launch_failed.as_ref().is_some_and(|f| f.load(Ordering::Acquire));
                let result = if cancelling || failed {
                    open.cancel()
                } else {
                    operation(&engine, "account.passkey_finish", json!({ "attempt": attempt }))
                }?;
                if !matches!(result, ResultState::Waiting) {
                    *current = None;
                }
                if failed && !cancelling { Err("browser") } else { Ok(result) }
            }
        }
    }
}

#[tauri::command]
pub async fn desktop_account_passkey(
    window: WebviewWindow,
    address: String,
    request: Request,
) -> Result<ResultState, &'static str> {
    if !cfg!(desktop)
        || window.label() == "compact"
        || !window.url().is_ok_and(|url| crate::permissions::local(window.label(), &url))
    {
        return Err("unavailable");
    }
    let engine = window.state::<Arc<Engine>>().inner().clone();
    let passkeys = window.state::<Arc<Passkeys>>().inner().clone();
    let label = window.label().to_owned();
    tauri::async_runtime::spawn_blocking(move || passkeys.handle(&engine, &label, &address, request))
        .await
        .map_err(|_| "engine")?
}

pub fn close_window(app: &tauri::AppHandle, label: &str) {
    let passkeys = app.state::<Arc<Passkeys>>().inner().clone();
    let label = label.to_owned();
    drop(tauri::async_runtime::spawn_blocking(move || {
        let mut current = passkeys.0.lock().unwrap_or_else(|e| e.into_inner());
        if current.as_ref().is_some_and(|a| a.window == label)
            && let Some(attempt) = current.take()
        {
            let _ = attempt.cancel();
        }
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
    fn settling_an_attempt_requires_the_same_window_and_engine() {
        let mut engine = Conn {
            url: "http://127.0.0.1:1234".into(),
            token: "synthetic".into(),
            version: "test".into(),
            pid: 12,
        };
        let attempt = WindowAttempt {
            window: "main".into(),
            engine: engine.clone(),
            id: "test".into(),
            launch_failed: None,
        };
        assert!(attempt.belongs_to("main", &engine, "test"));
        assert!(!attempt.belongs_to("main-2", &engine, "test"));
        assert!(!attempt.belongs_to("main", &engine, "different"));
        engine.pid += 1;
        assert!(!attempt.belongs_to("main", &engine, "test"));
    }
}
