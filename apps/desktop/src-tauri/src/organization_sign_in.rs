//! Only an installed window can open the organization's browser. The bundled local engine
//! holds the verifier and installs the account session after that same window comes back.
use crate::engine::{Conn, Engine};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::process::Stdio;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::time::Duration;
use tauri::{Manager, Url, WebviewWindow};

#[derive(Default)]
pub struct SignIn(Mutex<Option<WindowAttempt>>);

struct WindowAttempt {
    window: String,
    engine: Conn,
    id: String,
    launch_failed: Arc<AtomicBool>,
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Request {
    Setup,
    Start { domain: String },
    Finish { attempt: String },
    Cancel { attempt: String },
}

#[derive(Deserialize)]
struct Setup {
    domain: Option<String>,
}

#[derive(Deserialize)]
struct Browser {
    attempt: String,
    authorization: String,
}

#[derive(Deserialize, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum ResultState {
    Setup { domain: Option<String> },
    Started { attempt: String },
    Waiting,
    Checking,
    SignedIn,
    Cancelled,
    Expired,
    Rejected,
    Failed,
}

fn local_engine(address: &str) -> bool {
    Url::parse(address).is_ok_and(|url| {
        url.scheme() == "http"
            && matches!(url.host_str(), Some("127.0.0.1" | "[::1]"))
            && url.path() == "/"
            && url.username().is_empty()
            && url.password().is_none()
            && url.query().is_none()
            && url.fragment().is_none()
    })
}

fn authorization_url(address: &str, domain: &str) -> Option<Url> {
    if address.len() > 4096 {
        return None;
    }
    let url = Url::parse(address).ok()?;
    if url.scheme() != "https"
        || url.host_str() != Some("accounts.google.com")
        || url.port().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.path() != "/o/oauth2/v2/auth"
        || url.fragment().is_some()
    {
        return None;
    }
    let redirect = {
        let pairs = url.query_pairs().collect::<Vec<_>>();
        let only = |name: &str| {
            let mut found = pairs.iter().filter(|(key, _)| key == name);
            let (_, value) = found.next()?;
            found.next().is_none().then_some(value.as_ref())
        };
        let nonce = |value: &str| {
            value.len() == 43 && value.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
        };
        if pairs.len() != 9
            || only("hd") != Some(domain)
            || only("client_id").is_none_or(|id| !id.ends_with(".apps.googleusercontent.com"))
            || only("response_type") != Some("code")
            || only("scope") != Some("openid email")
            || only("code_challenge_method") != Some("S256")
            || only("prompt") != Some("select_account")
            || !only("state").is_some_and(nonce)
            || !only("code_challenge").is_some_and(nonce)
        {
            return None;
        }
        Url::parse(only("redirect_uri")?).ok()?
    };
    (redirect.scheme() == "http"
        && redirect.host_str() == Some("127.0.0.1")
        && redirect.port().is_some()
        && redirect.path() == "/organization/callback"
        && redirect.username().is_empty()
        && redirect.password().is_none()
        && redirect.query().is_none()
        && redirect.fragment().is_none())
    .then_some(url)
}

fn operation<T: DeserializeOwned>(engine: &Conn, op: &str, input: Value) -> Result<T, &'static str> {
    if !local_engine(&engine.url) {
        return Err("local");
    }
    let agent = ureq::Agent::config_builder()
        .proxy(None)
        .max_redirects(0)
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(5)))
        .build()
        .new_agent();
    let mut response = agent
        .post(format!("{}/api/op/{op}", engine.url.trim_end_matches('/')))
        .header("authorization", format!("Bearer {}", engine.token))
        .send_json(input)
        .map_err(|_| "engine")?;
    let body: Value = response.body_mut().with_config().limit(16_384).read_json().map_err(|_| "engine")?;
    if let Some(value) = body.get("ok") {
        return serde_json::from_value(value.clone()).map_err(|_| "engine");
    }
    Err(match body["error"]["code"].as_str() {
        Some("conflict") => "busy",
        Some("not_allowed_now") => "changed",
        Some("missing") => "setup",
        Some("not_found") => "unavailable",
        Some("denied" | "auth_required") => "local",
        _ => "engine",
    })
}

fn cancel(attempt: &WindowAttempt) -> Result<ResultState, &'static str> {
    operation(&attempt.engine, "account.organization_cancel", json!({ "attempt": attempt.id }))
}

fn open_browser(url: Url) -> Result<Arc<AtomicBool>, &'static str> {
    let mut child = crate::outside_command(url.as_str())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "browser")?;
    let failed = Arc::new(AtomicBool::new(false));
    let result = failed.clone();
    std::thread::spawn(move || {
        let status = child.wait();
        // Explorer may return a nonzero status after handing the URL to the browser.
        if !cfg!(windows) && !status.is_ok_and(|status| status.success()) {
            result.store(true, Ordering::Release);
        }
    });
    Ok(failed)
}

impl SignIn {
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
                let setup: Setup = operation(&engine, "account.organization_status", json!({}))?;
                Ok(ResultState::Setup { domain: setup.domain })
            }
            Request::Start { domain } => {
                let Browser { attempt: id, authorization } =
                    operation(&engine, "account.organization_begin", json!({ "domain": domain }))?;
                let mut attempt =
                    WindowAttempt { window: label.into(), engine, id, launch_failed: Default::default() };
                let launch =
                    authorization_url(&authorization, &domain).ok_or("browser").and_then(open_browser);
                match launch {
                    Ok(failed) => attempt.launch_failed = failed,
                    Err(e) => {
                        let _ = cancel(&attempt);
                        return Err(e);
                    }
                }
                let result = ResultState::Started { attempt: attempt.id.clone() };
                *current = Some(attempt);
                Ok(result)
            }
            Request::Finish { attempt } | Request::Cancel { attempt } => {
                let Some(open) =
                    current.as_ref().filter(|a| a.window == label && a.engine == engine && a.id == attempt)
                else {
                    return Ok(ResultState::Expired);
                };
                let result = if open.launch_failed.load(Ordering::Acquire) {
                    let outcome = cancel(open)?;
                    *current = None;
                    return if matches!(outcome, ResultState::SignedIn) {
                        Ok(outcome)
                    } else {
                        Err("browser")
                    };
                } else if cancelling {
                    cancel(open)?
                } else {
                    operation(&engine, "account.organization_finish", json!({ "attempt": attempt }))?
                };
                if !matches!(result, ResultState::Waiting | ResultState::Checking) {
                    *current = None;
                }
                Ok(result)
            }
        }
    }
}

#[tauri::command]
pub async fn desktop_organization_sign_in(
    window: WebviewWindow,
    address: String,
    request: Request,
) -> Result<ResultState, &'static str> {
    if !cfg!(desktop) || window.label() == "compact" {
        return Err("unavailable");
    }
    let engine = window.state::<Arc<Engine>>().inner().clone();
    let sign_in = window.state::<Arc<SignIn>>().inner().clone();
    let label = window.label().to_owned();
    tauri::async_runtime::spawn_blocking(move || sign_in.handle(&engine, &label, &address, request))
        .await
        .map_err(|_| "engine")?
}

pub fn close_window(app: &tauri::AppHandle, label: &str) {
    let sign_in = app.state::<Arc<SignIn>>().inner().clone();
    let label = label.to_owned();
    drop(tauri::async_runtime::spawn_blocking(move || {
        let mut current = sign_in.0.lock().unwrap_or_else(|e| e.into_inner());
        if current.as_ref().is_some_and(|a| a.window == label)
            && let Some(attempt) = current.take()
        {
            let _ = cancel(&attempt);
        }
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_google_authorization_with_the_loopback_return_can_open() {
        let domain = "office.example.test";
        let mut authorization = Url::parse("https://accounts.google.com/o/oauth2/v2/auth").unwrap();
        authorization
            .query_pairs_mut()
            .append_pair("redirect_uri", "http://127.0.0.1:4545/organization/callback")
            .append_pair("response_type", "code")
            .append_pair("scope", "openid email")
            .append_pair("hd", domain)
            .append_pair("client_id", "test.apps.googleusercontent.com")
            .append_pair("prompt", "select_account")
            .append_pair("state", &"x".repeat(43))
            .append_pair("code_challenge", &"y".repeat(43))
            .append_pair("code_challenge_method", "S256");
        let valid = authorization.to_string();
        assert!(authorization_url(&valid, domain).is_some());
        assert!(authorization_url(&valid, "other.example.test").is_none());
        for rejected in [
            valid.replace("accounts.google.com", "example.test"),
            valid.replace("accounts.google.com", "accounts.google.com@example.test"),
            valid.replace("https://", "http://"),
            valid.replace("127.0.0.1", "example.test"),
            valid.replace("%2Fcallback", "%2Fother"),
            valid.replace("=S256", "=plain"),
            format!("{valid}&redirect_uri=https://example.test/"),
            format!("{valid}#redirect_uri=https://example.test/"),
        ] {
            assert!(authorization_url(&rejected, domain).is_none());
        }
        assert!(local_engine("http://127.0.0.1:4545"));
        assert!(!local_engine("http://127.0.0.1.example.test:4545"));
        assert!(!local_engine("http://127.0.0.1:4545/other"));
    }
}
