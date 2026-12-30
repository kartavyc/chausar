//! Turning HTTP outcomes into errors people and agents can act on.
//!
//! The important distinction is whether a request may have reached the other side: a refused
//! connection did not, a timeout or a dropped connection after sending might have. Sends use that
//! to decide between `failed` and `uncertain` receipts.

use chausar_kernel::{Code, Error, Result};
use serde_json::{Value, json};

/// `data.sent` is false when we know nothing reached the other side.
pub fn transport(service: &str, e: reqwest::Error) -> Error {
    if e.is_connect() {
        return Error::new(Code::Unavailable, format!("Could not reach {service}."))
            .recovery("Check the internet connection, then try again.")
            .data(json!({ "sent": false }))
            .detail(e);
    }
    if e.is_builder() {
        return Error::invalid(format!("That request to {service} is not well formed.")).detail(e);
    }
    if e.is_timeout() {
        return Error::new(Code::Timeout, format!("{service} did not answer in time."))
            .recovery("Try again in a moment.")
            .data(json!({ "sent": "unknown" }))
            .detail(e);
    }
    Error::new(Code::Unavailable, format!("The connection to {service} dropped."))
        .recovery("Try again in a moment.")
        .data(json!({ "sent": "unknown" }))
        .detail(e)
}

/// Pull a short human message out of a provider's error body.
pub fn provider_message(body: &str) -> Option<String> {
    let v: Value = serde_json::from_str(body).ok()?;
    let pick = |v: &Value| -> Option<String> {
        for path in [
            "/error/message",
            "/error_description",
            "/message",
            "/description",
            "/error/description",
            "/errors/0/message",
            "/error",
        ] {
            if let Some(s) = v.pointer(path).and_then(Value::as_str) {
                return Some(s.to_string());
            }
        }
        None
    };
    pick(&v).map(|s| s.chars().take(200).collect())
}

/// Map a non-success status to an error. `retry_after` is seconds, if the service said.
pub fn status(service: &str, connector: &str, code: u16, body: &str, retry_after: Option<u64>) -> Error {
    let said = provider_message(body);
    let with = |m: String| match &said {
        Some(s) => format!("{m} {service} said: {s}"),
        None => m,
    };
    let e = match code {
        400 | 422 => Error::invalid(with(format!("{service} did not accept that request.")))
            .recovery("Correct the request and try again."),
        401 => Error::new(Code::AuthRequired, format!("{service} needs you to sign in again."))
            .recovery("Open Connections and repair this connection.")
            .data(json!({ "connector": connector })),
        402 => Error::new(Code::BudgetExceeded, with(format!("{service} says the account is out of credit.")))
            .recovery("Add credit or raise the limit in the provider's dashboard. Treat this as an outage, not an empty result.")
            .data(json!({ "connector": connector })),
        403 => Error::new(Code::Denied, with(format!("{service} refused: this connection is not allowed to do that.")))
            .recovery("Reconnect with the permission this needs, or ask the account's admin.")
            .data(json!({ "connector": connector })),
        404 | 410 => Error::new(Code::NotFound, with(format!("{service} could not find that."))),
        409 => Error::conflict(with(format!("{service} reports a conflict."))),
        429 => Error::new(Code::RateLimited, format!("{service} asked us to slow down."))
            .recovery(match retry_after {
                Some(s) => format!("Try again in {s} seconds."),
                None => "Try again in a minute.".into(),
            })
            .data(json!({ "retry_after": retry_after, "connector": connector })),
        503 if connector != "github" => Error::unavailable(format!("{service} is unavailable right now."))
            .recovery("Try again later.")
            .data(json!({ "sent": false })),
        _ => Error::unavailable(format!("{service} had a problem ({code})."))
            .recovery("Try again later.")
            .data(json!({ "sent": "unknown" })),
    };
    e.detail(format!("{service} HTTP {code}: {}", body.chars().take(500).collect::<String>()))
}

/// Whether a failed send might still have happened on the other side.
pub fn maybe_happened(e: &Error) -> bool {
    match e.code {
        Code::Timeout | Code::Uncertain => true,
        Code::Unavailable => {
            e.data.as_ref().and_then(|d| d.get("sent")).and_then(Value::as_bool) != Some(false)
        }
        _ => false,
    }
}

/// Read a response: JSON on success, a mapped error otherwise.
pub async fn read(service: &str, connector: &str, r: reqwest::Response) -> Result<Value> {
    let code = r.status().as_u16();
    let retry = r
        .headers()
        .get("retry-after")
        .and_then(|h| h.to_str().ok())
        .and_then(|s| s.trim().parse::<u64>().ok());
    let body = r.text().await.map_err(|e| transport(service, e))?;
    if !(200..300).contains(&code) {
        return Err(status(service, connector, code, &body, retry));
    }
    if body.trim().is_empty() {
        return Ok(Value::Null);
    }
    serde_json::from_str(&body).or_else(|_| Ok(Value::String(body)))
}
