//! What Claude Code's failures mean.

use super::stream::Story;
use super::{ID, NAME};
use crate::fault;
use chausar_kernel::Error;
use serde_json::{Value, json};

/// What went wrong, in our words. `said` is Claude Code's own text.
pub fn explain(story: &Story, said: &str, result: &Value, model: Option<&str>) -> Error {
    let t = said.to_lowercase();
    let has = |w: &[&str]| w.iter().any(|w| t.contains(w));
    let detail = fault::scrub(said);
    let kind = story.error.as_deref().unwrap_or_default();
    let why = result["terminal_reason"].as_str().unwrap_or_default();
    if result["startup_failure_reason"] == "sandbox_required_unavailable" {
        return Error::missing(
            "sandbox",
            "Claude Code cannot keep its commands inside the work folder on this computer.",
        )
        .recovery("On Linux, install the packages bubblewrap and socat, then try again.")
        .data(json!({ "provider": ID, "need": "sandbox" }))
        .detail(detail);
    }
    if matches!(why, "prompt_too_long" | "blocking_limit" | "rapid_refill_breaker")
        || has(&["prompt is too long", "input is too long"])
    {
        return fault::too_long(ID).detail(detail);
    }
    match kind {
        "authentication_failed" | "oauth_org_not_allowed" | "account_on_hold" => {
            return fault::auth(ID, NAME).detail(detail);
        }
        "billing_error" => return fault::spent(ID, NAME).detail(detail),
        "rate_limit" => return fault::limited(ID, NAME, story.resets_at).detail(detail),
        "model_not_found" => return fault::no_model(ID, NAME, model).detail(detail),
        "overloaded" | "server_error" => return fault::down(ID, NAME).detail(detail),
        "invalid_request" | "max_output_tokens" => return fault::rejected(ID, NAME, detail),
        _ => {}
    }
    if has(&["not logged in", "please run /login", "login expired", "login reached its time limit"]) {
        return fault::auth(ID, NAME).detail(detail);
    }
    if has(&[
        "hit your session limit",
        "hit your weekly limit",
        "hit your opus limit",
        "hit your sonnet limit",
    ]) {
        return fault::limited(ID, NAME, story.resets_at).detail(detail);
    }
    if has(&["unknown option", "unknown argument"]) {
        return too_old().detail(detail);
    }
    match result["api_error_status"].as_u64() {
        Some(401 | 403) => fault::auth(ID, NAME),
        Some(429) => fault::limited(ID, NAME, story.resets_at),
        Some(500..) => fault::down(ID, NAME),
        Some(_) => return fault::rejected(ID, NAME, detail),
        None => fault::lost(ID, NAME),
    }
    .detail(detail)
}

fn too_old() -> Error {
    Error::missing("claude", "This version of Claude Code is too old for Chausar.")
        .recovery("Run \"claude update\" in a terminal, then try again.")
        .data(json!({ "provider": ID, "need": ID }))
}
