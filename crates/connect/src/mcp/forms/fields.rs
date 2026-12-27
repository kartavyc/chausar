//! A strict data-only subset of MCP form fields. Never open a URL, render a
//! remote template, supply a default, or serialize a field the owner didn't see.
use super::*;

#[derive(Clone, Serialize, JsonSchema)]
pub(super) struct McpFormField {
    name: String,
    title: String,
    help: String,
    required: bool,
    kind: McpFieldKind,
    choices: Vec<String>,
    min: Option<f64>,
    max: Option<f64>,
}

#[derive(Clone, Copy, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum McpFieldKind {
    Text,
    Number,
    Integer,
    Choice,
    Boolean,
}

fn plain(s: &str, limit: usize) -> bool {
    s.chars().count() <= limit
        && !s.chars().any(|c| c.is_control() || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
}

// Reject common requests for credentials. This is a guardrail, not a guarantee.
// The review also warns that the external service will receive everything entered.
fn allowed(s: &str) -> bool {
    let folded: String = s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect();
    ![
        "password",
        "passphrase",
        "passcode",
        "secret",
        "token",
        "apikey",
        "privatekey",
        "bearer",
        "verificationcode",
        "onetimecode",
        "creditcard",
        "debitcard",
        "cardnumber",
        "securitycode",
        "bankaccount",
        "payment",
        "recoverycode",
        "पासवर्ड",
        "ओटीपी",
    ]
    .iter()
    .any(|word| folded.contains(word) || s.contains(word))
        && !s.split(|c: char| !c.is_alphanumeric()).any(|word| {
            matches!(word.to_ascii_lowercase().as_str(), "otp" | "pin" | "cvv" | "cvc" | "2fa" | "ssn")
        })
        && !s.contains("://")
}

fn label(s: &str, limit: usize) -> bool {
    !s.trim().is_empty() && plain(s, limit) && allowed(s)
}

pub(super) fn parse(message: &str, schema: &Value) -> Option<Vec<McpFormField>> {
    if !label(message, 600) || schema["type"] != "object" {
        return None;
    }
    let properties = schema["properties"].as_object()?;
    if !(1..=8).contains(&properties.len()) {
        return None;
    }
    let required = schema.get("required").and_then(Value::as_array);
    if required.is_some_and(|items| {
        items.iter().any(|k| !k.as_str().is_some_and(|key| properties.contains_key(key)))
    }) {
        return None;
    }
    properties
        .iter()
        .map(|(name, spec)| {
            if !label(name, 60)
                || !name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
                || matches!(name.as_str(), "__proto__" | "constructor" | "prototype")
                || spec.get("format").is_some()
                || spec.get("oneOf").is_some()
            {
                return None;
            }
            let title = spec["title"].as_str().unwrap_or(name);
            let help = spec["description"].as_str().unwrap_or("");
            if !label(title, 120) || !plain(help, 240) || !allowed(help) {
                return None;
            }
            let required = required.is_some_and(|items| items.iter().any(|item| item == name));
            use McpFieldKind::*;
            let (kind, choices, min, max) = match spec["type"].as_str()? {
                "boolean" => (Boolean, vec![], None, None),
                "string" if spec.get("enum").is_some() => {
                    let items = spec["enum"].as_array()?;
                    if !(1..=20).contains(&items.len()) {
                        return None;
                    }
                    let choices = items
                        .iter()
                        .map(|v| v.as_str().filter(|s| s.trim() == *s && label(s, 100)).map(str::to_owned))
                        .collect::<Option<Vec<_>>>()?;
                    (Choice, choices, None, None)
                }
                "string" => {
                    let lo = spec["minLength"].as_u64().unwrap_or(1).max(1);
                    let hi = spec["maxLength"].as_u64().unwrap_or(256).min(256);
                    if lo > hi {
                        return None;
                    }
                    (Text, vec![], Some(lo as f64), Some(hi as f64))
                }
                t @ ("number" | "integer") => {
                    let lo = spec["minimum"].as_f64();
                    let hi = spec["maximum"].as_f64();
                    if matches!((lo,hi),(Some(a),Some(b)) if a>b || (t=="integer" && a.ceil()>b.floor())) {
                        return None;
                    }
                    (if t == "integer" { Integer } else { Number }, vec![], lo, hi)
                }
                _ => return None,
            };
            Some(McpFormField {
                name: name.clone(),
                title: title.into(),
                help: help.into(),
                required,
                kind,
                choices,
                min,
                max,
            })
        })
        .collect()
}

pub(super) fn valid(fields: &[McpFormField], values: &Value) -> bool {
    let Some(entries) = values.as_object() else {
        return false;
    };
    !entries.is_empty()
        && entries.keys().all(|k| fields.iter().any(|f| f.name == *k))
        && fields.iter().all(|f| {
            let Some(v) = entries.get(&f.name) else {
                return !f.required;
            };
            let within = |n: f64| f.min.is_none_or(|min| n >= min) && f.max.is_none_or(|max| n <= max);
            use McpFieldKind::*;
            match f.kind {
                Boolean => v.is_boolean(),
                Choice => v.as_str().is_some_and(|s| f.choices.iter().any(|c| c == s)),
                Text => v.as_str().is_some_and(|s| label(s, 256) && within(s.chars().count() as f64)),
                Number | Integer => v.as_f64().is_some_and(|n| {
                    n.is_finite()
                        && n.abs() <= 9_007_199_254_740_991.0
                        && within(n)
                        && (!matches!(f.kind, Integer) || n.fract() == 0.0)
                }),
            }
        })
}
