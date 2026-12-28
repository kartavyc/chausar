//! Provider failures in the one error shape the harness understands. `data.reason` is stable and
//! `data.provider` names the provider, so the harness can act and the screen can offer the fix.

use chausar_kernel::{Code, Error, Ms};
use serde_json::{Value, json};

/// Values of `data.reason`.
pub mod reason {
    /// The conversation no longer fits: compact the session or start a new one.
    pub const CONTEXT_FULL: &str = "context_full";
    /// The program or connection died mid-turn. The same session can be resumed.
    pub const LOST: &str = "lost";
    pub const EMPTY_ANSWER: &str = "empty_answer";
    /// The adapter timed out restoring a saved session, before dispatching any input.
    pub const REOPEN_TIMEOUT: &str = "reopen_timeout";
    /// This computer has no internet.
    pub const OFFLINE: &str = "offline";
    /// It has, as far as we can tell, but the service did not pick up.
    pub const UNREACHED: &str = "unreached";
    /// Nobody answers at the address the owner gave for a service that is usually online.
    pub const ADDRESS: &str = "address";
    pub const MODEL: &str = "model";
    pub const PAYMENT_METHOD_REQUIRED: &str = "payment_method_required";
    pub const PLAN_DEPLETED: &str = "plan_depleted";
    pub const REFUSED: &str = "refused";
    /// The owner took the account out of use while it worked.
    pub const REMOVED: &str = "removed";
    /// The provider answered with something we do not understand.
    pub const PROTOCOL: &str = "protocol";
}

fn with(e: Error, provider: &str, reason: Option<&str>) -> Error {
    let mut d = json!({ "provider": provider });
    if let Some(r) = reason {
        d["reason"] = r.into();
    }
    e.data(d)
}

pub fn auth(provider: &str, name: &str) -> Error {
    let e = Error::new(Code::AuthRequired, format!("{name} needs you to sign in."))
        .recovery(format!("Open Settings, AI and sign in to {name}."));
    with(e, provider, None)
}
pub fn bad_key(provider: &str, name: &str) -> Error {
    let e = Error::new(Code::AuthRequired, format!("{name} did not accept the saved key."))
        .recovery(format!("Open Settings, AI and enter a new key for {name}."));
    with(e, provider, None)
}
pub fn limited(provider: &str, name: &str, retry_at: Option<Ms>) -> Error {
    let e = Error::new(Code::RateLimited, format!("{name} has reached its limit for now."))
        .recovery("Wait for the limit to reset, or choose another provider.");
    let mut e = with(e, provider, None);
    if let (Some(at), Some(d)) = (retry_at, e.data.as_mut()) {
        d["retry_at"] = at.into();
    }
    e
}
pub fn spent(provider: &str, name: &str) -> Error {
    let e = Error::new(
        Code::BudgetExceeded,
        format!("Your {name} account is out of credit or over its spending limit."),
    )
    .recovery(format!("Add credit or raise the limit in your {name} account, or choose another provider."));
    with(e, provider, None)
}
pub fn down(provider: &str, name: &str) -> Error {
    let e = Error::unavailable(format!("{name} is not answering right now."))
        .recovery("Try again in a moment, or choose another provider.");
    with(e, provider, None)
}
pub fn answer_timeout() -> Error {
    Error::new(Code::Timeout, "It did not answer in time.").recovery("Try again in a moment.")
}
pub fn empty_answer() -> Error {
    Error::unavailable("It answered, but with nothing in it.")
        .recovery("Try again, or choose another model.")
        .data(json!({"reason": reason::EMPTY_ANSWER}))
}
/// An online service that could not be reached. `offline`: this computer has no internet at all.
pub fn unreached(provider: &str, name: &str, offline: bool) -> Error {
    if offline {
        let e = Error::unavailable(format!(
            "This computer is not connected to the internet, so {name} could not be reached."
        ))
        .recovery("Connect to the internet, then try again.");
        return with(e, provider, Some(reason::OFFLINE));
    }
    let e = Error::unavailable(format!("{name} could not be reached.")).recovery(format!(
        "Check your internet connection. If other sites open, the trouble is with {name}: try again later."
    ));
    with(e, provider, Some(reason::UNREACHED))
}
pub fn wrong_address(provider: &str, name: &str) -> Error {
    let e = Error::unavailable(format!("{name} could not be reached at the address you gave."))
        .recovery("Check the address in Settings, AI, and that the program behind it is running.");
    with(e, provider, Some(reason::ADDRESS))
}
/// A program on this computer or the owner's network.
pub fn not_running(provider: &str, name: &str) -> Error {
    let e = Error::unavailable(format!("{name} is not running."))
        .recovery(format!("Start {name}, then try again."));
    with(e, provider, None)
}
pub fn lost(provider: &str, name: &str) -> Error {
    let e = Error::unavailable(format!("{name} stopped before it finished."))
        .recovery("Try again. The conversation continues where it was.");
    with(e, provider, Some(reason::LOST))
}
pub fn too_long(provider: &str) -> Error {
    let e = Error::invalid("This conversation has become too long for the model.")
        .recovery("Shorten it, or start a new conversation.");
    with(e, provider, Some(reason::CONTEXT_FULL))
}
pub fn no_model(provider: &str, name: &str, model: Option<&str>) -> Error {
    let what = model.map_or("That model".to_string(), |m| format!("The model \"{m}\""));
    let e = Error::new(Code::NotFound, format!("{what} is not available from {name}."))
        .recovery("Choose another model in Settings, AI.");
    let mut e = with(e, provider, Some(reason::MODEL));
    if let (Some(m), Some(d)) = (model, e.data.as_mut()) {
        d["model"] = m.into();
    }
    e
}
pub fn refused(provider: &str, name: &str) -> Error {
    let e = Error::new(Code::Denied, format!("{name} declined to answer this one."))
        .recovery("Rephrase the request.");
    with(e, provider, Some(reason::REFUSED))
}
pub fn protocol(provider: &str, name: &str, detail: impl std::fmt::Display) -> Error {
    let e = Error::unavailable(format!("{name} answered in a way Chausar does not understand."))
        .recovery(format!("Update {name} and Chausar, then try again."))
        .detail(detail);
    with(e, provider, Some(reason::PROTOCOL))
}
pub fn rejected(provider: &str, name: &str, detail: impl std::fmt::Display) -> Error {
    let e = Error::invalid(format!("{name} could not accept this request."))
        .recovery("Try a different model, or a smaller request.")
        .detail(detail);
    with(e, provider, None)
}
pub fn not_installed(provider: &str, name: &str) -> Error {
    let e = Error::new(Code::Missing, format!("{name} is not installed on this computer."))
        .recovery(format!("Install {name}, then press Check again in Settings, AI."));
    let mut e = with(e, provider, None);
    if let Some(d) = e.data.as_mut() {
        d["need"] = provider.into();
    }
    e
}
/// Work that must not use the program's own tools, and a program that cannot be held to it.
pub fn no_restraint(provider: &str, name: &str) -> Error {
    Error::new(
        Code::NotAllowedNow,
        format!("{name} always works with its own tools, so it cannot do work that must not use them."),
    )
    .recovery("Choose Codex, Claude Code or a model by its key for this.")
    .data(json!({ "provider": provider, "need": "no_own_tools" }))
}
/// It did not take the limits it was given, so it could read the owner's own files.
pub fn no_rules(provider: &str, name: &str) -> Error {
    Error::new(
        Code::NotAllowedNow,
        format!("This version of {name} does not keep to the limits Chausar sets."),
    )
    .recovery(format!("Update {name}, then try again."))
    .data(json!({ "provider": provider, "need": "update" }))
}
/// It failed after asking for addresses that nobody allowed it to reach.
pub fn shut_out(provider: &str, name: &str, hosts: &[String]) -> Error {
    let all = hosts.iter().take(5).map(String::as_str).collect::<Vec<_>>().join(", ");
    Error::new(
        Code::NotAllowedNow,
        format!("{name} could not finish. It asked for addresses Chausar does not let it reach: {all}."),
    )
    .recovery(format!("If they belong to {name}, allow them in Settings, AI."))
    .data(json!({ "provider": provider, "need": "hosts", "hosts": hosts }))
}
/// A scoped connection has no grant here. Avoid disclosing which account it is.
pub fn no_access(id: &str) -> Error {
    Error::new(Code::Missing, "This AI connection is not allowed in this workspace.")
        .recovery("Allow it in Settings, AI, or choose another connection.")
        .data(json!({"provider":id,"need":"allowance"}))
}

/// The owner took it out of use in the middle of a turn. `gone`: it cannot come back under this id.
pub fn removed(provider: &str, name: &str, gone: bool) -> Error {
    let code = if gone { Code::NotFound } else { Code::Missing };
    let e = Error::new(code, format!("{name} was taken out of use while it was working on this."));
    let e = if gone {
        e.recovery(
            "Choose another AI in Settings, AI. Start this work again if it does not continue by itself.",
        )
    } else {
        e.recovery("Connect it again or choose another AI in Settings, AI. Start this work again if it does not continue by itself.")
    };
    with(e, provider, Some(reason::REMOVED))
}

/// The same between two turns, when even its name is gone.
pub fn removed_since(provider: &str) -> Error {
    let e = Error::new(Code::NotFound, "The AI account this work was using has been removed.")
        .recovery("Choose another AI, then start this work again.");
    with(e, provider, Some(reason::REMOVED))
}

/// It has tools of its own that Chausar cannot control, and this is a business.
pub fn not_for_work(provider: &str, name: &str, workspace: &str) -> Error {
    Error::new(
        Code::Missing,
        format!(
            "{name} has tools of its own that Chausar cannot control, so it may not work for {workspace} yet."
        ),
    )
    .recovery("Allow it in Settings, AI, or choose Codex, Claude Code or a model by its key.")
    .data(json!({ "provider": provider, "need": "allowance" }))
}
/// Connecting it does something outside Chausar that the owner has to agree to first.
pub fn not_agreed(provider: &str, name: &str, what: &str) -> Error {
    Error::new(Code::NotAllowedNow, what)
        .recovery(format!("Agree to this to connect {name}. Nothing has been sent yet."))
        .data(json!({ "provider": provider, "need": "agreement", "before_connect": what }))
}
pub fn stopped() -> Error {
    Error::new(Code::Cancelled, "Stopped.")
}
/// What to do about a connection that failed, short enough for a button.
pub fn first_step(e: &Error) -> Option<&'static str> {
    match why(e)? {
        reason::OFFLINE => Some("Connect to the internet"),
        reason::UNREACHED => Some("Check your internet connection"),
        reason::ADDRESS => Some("Check the address"),
        _ => None,
    }
}
/// The `data.reason` of an error, if it has one.
pub fn why(e: &Error) -> Option<&str> {
    e.data.as_ref()?.get("reason").and_then(Value::as_str)
}

/// Check for a known key, including the spelling used when it is echoed in a URL.
pub(crate) fn contains_key(text: &str, key: &str) -> bool {
    if text.contains(key) {
        return true;
    }
    if !text.contains('%') {
        return false;
    }
    let mut bytes = text.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    while let [first, rest @ ..] = bytes {
        if let [b'%', high, low, tail @ ..] = bytes
            && let (Some(high), Some(low)) = (char::from(*high).to_digit(16), char::from(*low).to_digit(16))
        {
            decoded.push((high * 16 + low) as u8);
            bytes = tail;
        } else {
            decoded.push(*first);
            bytes = rest;
        }
    }
    decoded.windows(key.len()).any(|part| part == key.as_bytes())
}

/// Remove anything that looks like a credential from text headed for a log or an error detail.
pub fn scrub(text: &str) -> String {
    let secret = |w: &str| {
        let w = w.trim_matches(|c: char| !c.is_ascii_alphanumeric());
        (w.len() >= 16
            && ["sk-", "sk_", "gsk_", "xai-", "AIza", "eyJ", "ghp_", "rt_"].iter().any(|p| w.starts_with(p)))
            || w.len() >= 60 && w.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
    };
    let mut out = String::new();
    let mut after_bearer = false;
    for word in text.split_inclusive(|c: char| c.is_whitespace() || "\"',=&".contains(c)) {
        if secret(word) || (after_bearer && word.trim().len() > 8) {
            out += "[hidden] ";
        } else {
            out += word;
        }
        after_bearer = word.trim().eq_ignore_ascii_case("bearer");
    }
    if out.len() > 2000 {
        let cut = (0..=2000).rev().find(|i| out.is_char_boundary(*i)).unwrap_or(0);
        out.truncate(cut);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{contains_key, scrub};

    #[test]
    fn recognizes_a_key_in_plain_or_percent_encoded_text() {
        let key = "fixture/key+value";
        assert!(contains_key("echo: fixture/key+value", key));
        assert!(contains_key("/fixture%2fkey%2Bvalue/%bad", key));
        assert!(!contains_key("fixture%2Fmodel%2Bvalue", key));
    }

    #[test]
    fn scrub_hides_credentials_only() {
        let s = scrub(
            "401 for Bearer abcdef123456 key=sk-proj-aaaaaaaaaaaaaaaaaaaa at https://api.example.com/v1/models",
        );
        assert!(!s.contains("abcdef123456") && !s.contains("sk-proj"), "{s}");
        assert!(s.contains("https://api.example.com/v1/models"), "{s}");
    }
}
