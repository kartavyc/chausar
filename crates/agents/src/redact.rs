//! Takes keys, tokens and passwords out of what is kept about a step. The same rules as the log
//! files, plus command-line flags and named JSON fields, which steps are full of.

use regex::Regex;
use serde_json::Value;
use std::sync::LazyLock;

const GONE: &str = "[redacted]";

static FIELD: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)(token|secret|password|passwd|pwd|passcode|api[_-]?key|authorization|cookie|private[_-]?key)$",
    )
    .expect("valid field pattern")
});

/// Reject likely credentials and direction controls before sharing an owner's words with other agents.
pub(crate) fn safe_to_share(text: &str) -> bool {
    static PRIVATE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?i)PRIVATE KEY-----|(?:token|secret|password|passwd|pwd|passcode|api[ _-]?key|authorization|cookie|private[ _-]?key)["']?\s*(?:[:=]|\sis\s)\s*\S+|\b(?:sk-|gh[pousr]_|github_pat_|xox[baprs]-|AIza|AKIA|ASIA|ya29\.)[A-Za-z0-9_-]{10,}|://[^/\s:]+:[^/\s@]+@"#).unwrap()
    });
    !text.chars().any(|ch| matches!(ch, '\0'|'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
        && !PRIVATE.is_match(text)
        && crate::redact::text(text) == text
}

pub use chausar_kernel::redact::text;

pub fn value(v: &Value) -> Value {
    match v {
        Value::String(s) => Value::String(text(s)),
        Value::Array(a) => a.iter().map(value).collect(),
        Value::Object(o) => Value::Object(
            o.iter()
                .map(|(k, v)| {
                    let hide = (FIELD.is_match(k) || chausar_kernel::shown::secret_field(k))
                        && !matches!(v, Value::Null | Value::Bool(_));
                    (k.clone(), if hide { Value::String(GONE.into()) } else { value(v) })
                })
                .collect(),
        ),
        v => v.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn nested_private_fields_cannot_show_up_in_a_saved_step() {
        let masked = value(&json!({"credentials": [{"label":"private-marker"}],
            "verificationCode": "private-marker", "card_number":"private-marker",
            "passcode": 1234, "card_title":"public label"}));
        assert!(!masked.to_string().contains("private-marker"));
        assert_eq!(masked["card_title"], "public label");
        assert_eq!(masked["passcode"], GONE);
    }

    #[test]
    fn secrets_go_and_ordinary_words_stay() {
        for (t, gone) in [
            ("Run: curl -H 'Authorization: Bearer abcdef123456789'", "abcdef123456789"),
            ("Run: deploy --api-key hunter2 --to staging", "hunter2"),
            ("Open https://example.net/in?token=hunter2&page=2", "hunter2"),
            ("password=hunter2", "hunter2"),
            ("Use sk-live-abcdefghijklmnop", "abcdefghijklmnop"),
        ] {
            let out = text(t);
            assert!(!out.contains(gone) && out.contains(GONE), "{out}");
        }
        for t in
            ["Look through overdue invoices", "Send a note to asha@example.net", "Used 1200 tokens: fine"]
        {
            assert_eq!(text(t), t);
        }
        let v =
            json!({ "to": "asha", "login": { "password": "hunter2", "pin_token": 4412 }, "max_tokens": 50 });
        assert_eq!(
            value(&v),
            json!({ "to": "asha", "login": { "password": GONE, "pin_token": GONE }, "max_tokens": 50 })
        );
    }
}
