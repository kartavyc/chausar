//! What a client key can use up: a place among the owner's keys, and requests in a rolling minute.
//! The hourly limit in `client_requests` is separate. It counts work accepted for an agent, across
//! keys, while this counts every request one key makes, including reads.

use axum::http::{HeaderValue, header};
use axum::response::Response;
use chausar_kernel::rusqlite::Connection;
use chausar_kernel::{Code, Error, Kernel, Result};
use serde_json::json;
use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Both kinds of key, in every workspace of this engine.
pub(super) const MAX_KEYS: u32 = 50;
pub(super) const PER_MINUTE: u32 = 60;
const WINDOW: Duration = Duration::from_secs(60);

/// A key whose member lost access still holds its place until the owner revokes it.
pub(super) fn in_use(db: &Connection) -> Result<u32> {
    Ok(db.query_row("SELECT count(*) FROM model_client_keys WHERE revoked_at IS NULL", [], |r| r.get(0))?)
}

/// Call in the transaction that adds the key, so two requests cannot share the last place.
pub(super) fn check_place(db: &Connection) -> Result<()> {
    if in_use(db)? >= MAX_KEYS {
        return Err(Error::conflict("You have reached the limit for client keys.")
            .recovery("Revoke a client key you no longer use, then create another."));
    }
    Ok(())
}

/// Recent requests by key ID. Never holds the credential or its hash.
#[derive(Default)]
pub(crate) struct KeyRequests(Mutex<HashMap<String, VecDeque<Instant>>>);

impl KeyRequests {
    /// A refused request does not extend the wait. `Err` says how long until the next place.
    fn spend(&self, key: &str, now: Instant) -> std::result::Result<(), Duration> {
        let mut keys = self.0.lock().unwrap_or_else(|p| p.into_inner());
        let age = |at: &Instant| now.saturating_duration_since(*at);
        keys.retain(|_, seen| {
            seen.retain(|at| age(at) < WINDOW);
            !seen.is_empty()
        });
        let seen = keys.entry(key.to_owned()).or_default();
        if seen.len() >= PER_MINUTE as usize {
            return Err(seen.front().map_or(WINDOW, |at| WINDOW.saturating_sub(age(at))));
        }
        seen.push_back(now);
        Ok(())
    }
}

/// Count one request by a key that has already been verified.
pub(super) fn admit(k: &Kernel, key: &str) -> Result<()> {
    let requests =
        k.ext::<KeyRequests>().ok_or_else(|| Error::internal("client key requests cannot be counted"))?;
    requests.spend(key, Instant::now()).map_err(|wait| {
        let secs = wait.as_secs() + u64::from(wait.subsec_nanos() > 0);
        Error::new(Code::RateLimited, "This client key has made too many requests.")
            .recovery("Wait a minute and try again.")
            .data(json!({ "retry_after_secs": secs }))
    })
}

pub(crate) fn retry_after(e: &Error) -> Option<HeaderValue> {
    e.data.as_ref()?.get("retry_after_secs")?.as_u64().map(HeaderValue::from)
}

pub(crate) fn with_retry_after(e: &Error, mut response: Response) -> Response {
    if let Some(wait) = retry_after(e) {
        response.headers_mut().insert(header::RETRY_AFTER, wait);
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_key_has_its_own_rolling_minute_and_refusals_do_not_extend_it() {
        let requests = KeyRequests::default();
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        requests.spend("mkey_a", start).unwrap();
        for _ in 1..PER_MINUTE {
            requests.spend("mkey_a", at(30_000)).unwrap();
        }
        assert_eq!(requests.spend("mkey_a", at(30_000)), Err(Duration::from_secs(30)));
        assert_eq!(requests.spend("mkey_a", at(59_999)), Err(Duration::from_millis(1)));
        requests.spend("mkey_b", at(59_999)).unwrap();
        // Only the first request has left the window, so only one place opens.
        requests.spend("mkey_a", at(60_000)).unwrap();
        assert_eq!(requests.spend("mkey_a", at(60_000)), Err(Duration::from_secs(30)));
        requests.spend("mkey_b", at(130_000)).unwrap();
        assert_eq!(requests.0.lock().unwrap().len(), 1, "idle keys are forgotten");
    }
}
