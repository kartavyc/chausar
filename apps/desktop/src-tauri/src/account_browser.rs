//! Native HTTP and browser launch for local account ceremonies.
use crate::engine::Conn;
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::process::Stdio;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::Duration;
use tauri::Url;

pub enum CallError {
    Local,
    Engine,
    Rejected(String),
}

pub fn local_engine(address: &str) -> bool {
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

pub fn operation<T: DeserializeOwned>(engine: &Conn, op: &str, input: Value) -> Result<T, CallError> {
    operation_if(engine, op, input, || true).ok_or(CallError::Engine)?
}

pub fn operation_if<T: DeserializeOwned>(
    engine: &Conn,
    op: &str,
    input: Value,
    admit: impl FnOnce() -> bool,
) -> Option<Result<T, CallError>> {
    if !local_engine(&engine.url) {
        return Some(Err(CallError::Local));
    }
    let agent = ureq::Agent::config_builder()
        .proxy(None)
        .max_redirects(0)
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(5)))
        .build()
        .new_agent();
    let request = agent
        .post(format!("{}/api/op/{op}", engine.url.trim_end_matches('/')))
        .header("authorization", format!("Bearer {}", engine.token));
    // Admission is local. Once admitted, this bounded call may already be in flight
    // while the window or connection invalidates the attempt.
    admit().then(|| {
        let mut response = request.send_json(input).map_err(|_| CallError::Engine)?;
        let body: Value =
            response.body_mut().with_config().limit(16_384).read_json().map_err(|_| CallError::Engine)?;
        if let Some(value) = body.get("ok") {
            return serde_json::from_value(value.clone()).map_err(|_| CallError::Engine);
        }
        let code = body["error"]["code"].as_str().ok_or(CallError::Engine)?;
        Err(CallError::Rejected(code.into()))
    })
}

pub fn open_browser(url: Url) -> Result<Arc<AtomicBool>, &'static str> {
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
