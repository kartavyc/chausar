//! A bounded, data-only subset of MCP form fields. Suggestions and answers
//! must pass the same checks. Only the owner's reviewed answer leaves Chausar.
use super::*;
use rmcp::model::ElicitationSchema;
use std::collections::BTreeMap;

const MAX_NUMBER: f64 = 9_007_199_254_740_991.0;

#[derive(Clone, Serialize, JsonSchema)]
pub(super) struct McpFormField {
    name: String,
    title: String,
    help: String,
    required: bool,
    kind: McpFieldKind,
    choices: Vec<String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    choice_titles: BTreeMap<String, String>,
    min: Option<f64>,
    max: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    default_value: Option<Value>,
}

#[derive(Clone, Copy, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum McpFieldKind {
    Text,
    Number,
    Integer,
    Choice,
    MultiChoice,
    Boolean,
}

fn plain(s: &str, limit: usize) -> bool {
    s.chars().count() <= limit
        && !s.chars().any(|c| c.is_control() || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
}

// Reject common requests for credentials. This is a guardrail, not a guarantee.
// The review also warns that the external service will receive everything entered.
fn allowed(s: &str) -> bool {
    // Keep vowel signs and other combining marks in Hindi words.
    let folded: String = s
        .chars()
        .filter(|c| c.is_alphanumeric() || ('\u{0900}'..='\u{097f}').contains(c))
        .flat_map(char::to_lowercase)
        .collect();
    ![
        "password",
        "passphrase",
        "passcode",
        "secret",
        "token",
        "apikey",
        "privatekey",
        "bearer",
        "credential",
        "authorization",
        "sessionid",
        "sessioncookie",
        "accesskey",
        "verificationcode",
        "onetimecode",
        "creditcard",
        "debitcard",
        "cardnumber",
        "securitycode",
        "bankaccount",
        "payment",
        "recoverycode",
        "aadhaar",
        "aadhar",
        "pannumber",
        "आधारनंबर",
        "आधारसंख्या",
        "पैननंबर",
        "पासवर्ड",
        "ओटीपी",
    ]
    .iter()
    .any(|word| folded.contains(word) || s.contains(word))
        && !s.split(|c: char| !c.is_alphanumeric()).any(|word| {
            matches!(
                word.to_ascii_lowercase().as_str(),
                "otp" | "pin" | "cvv" | "cvc" | "2fa" | "ssn" | "cookie" | "cookies" | "pan"
            )
        })
        && !s.contains("://")
}

pub(super) fn label(s: &str, limit: usize) -> bool {
    !s.trim().is_empty() && plain(s, limit) && allowed(s)
}

pub(super) fn parse(
    message: &str,
    schema: &ElicitationSchema,
    version: &ProtocolVersion,
) -> Option<Vec<McpFormField>> {
    let modern = version == &ProtocolVersion::V_2025_11_25;
    if !label(message, 600)
        || schema.title.as_deref().is_some_and(|s| !label(s, 120))
        || schema.description.as_deref().is_some_and(|s| !label(s, 600))
        || (!modern && version != &ProtocolVersion::V_2025_06_18)
        || schema.schema.as_deref().is_some_and(|s| {
            !matches!(
                s,
                "https://json-schema.org/draft/2020-12/schema"
                    | "https://json-schema.org/draft/2020-12/schema#"
            )
        })
        || !(1..=8).contains(&schema.properties.len())
    {
        return None;
    }
    let required = schema.required.as_deref().unwrap_or_default();
    if required.iter().any(|k| !schema.properties.contains_key(k)) {
        return None;
    }
    let names: Vec<_> = schema
        .property_order
        .as_ref()
        .map_or_else(|| schema.properties.keys().collect(), |order| order.iter().collect());
    names
        .into_iter()
        .map(|name| {
            let spec = serde_json::to_value(schema.properties.get(name)?).ok()?;
            parse_field(name, &spec, required.contains(name), modern)
        })
        .collect()
}

pub(super) fn safe_name(name: &str) -> bool {
    label(name, 60)
        && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
        && !matches!(name, "__proto__" | "constructor" | "prototype")
        && !super::secret_option(name)
}

fn parse_field(name: &str, spec: &Value, required: bool, modern: bool) -> Option<McpFormField> {
    if !safe_name(name) || spec.get("format").is_some() {
        return None;
    }
    let title = spec["title"].as_str().unwrap_or(name);
    let help = spec["description"].as_str().unwrap_or("");
    if !label(title, 120) || !plain(help, 240) || !allowed(help) {
        return None;
    }
    use McpFieldKind::*;
    let mut field = McpFormField {
        name: name.into(),
        title: title.into(),
        help: help.into(),
        required,
        kind: Boolean,
        choices: vec![],
        choice_titles: BTreeMap::new(),
        min: None,
        max: None,
        default_value: None,
    };
    field.kind = match spec["type"].as_str()? {
        "boolean" => Boolean,
        "string" if spec.get("enum").is_some() || spec.get("oneOf").is_some() => {
            if !modern && spec.get("oneOf").is_some() {
                return None;
            }
            field.set_choices(spec, "oneOf")?;
            Choice
        }
        "array" if modern => {
            field.set_choices(&spec["items"], "anyOf")?;
            let lo = spec["minItems"].as_u64().unwrap_or(0);
            let hi = spec["maxItems"].as_u64().unwrap_or(u64::MAX).min(field.choices.len() as u64);
            if lo > hi {
                return None;
            }
            field.min = Some(lo as f64);
            field.max = Some(hi as f64);
            MultiChoice
        }
        "string" => {
            let lo = spec["minLength"].as_u64().unwrap_or(1).max(1);
            let hi = spec["maxLength"].as_u64().unwrap_or(256).min(256);
            if lo > hi {
                return None;
            }
            field.min = Some(lo as f64);
            field.max = Some(hi as f64);
            Text
        }
        t @ ("number" | "integer") => {
            let lo = spec["minimum"].as_f64().map(|v| v.max(-MAX_NUMBER));
            let hi = spec["maximum"].as_f64().map(|v| v.min(MAX_NUMBER));
            let (a, b) = (lo.unwrap_or(-MAX_NUMBER), hi.unwrap_or(MAX_NUMBER));
            if a > b || (t == "integer" && a.ceil() > b.floor()) {
                return None;
            }
            field.min = lo;
            field.max = hi;
            if t == "integer" { Integer } else { Number }
        }
        _ => return None,
    };
    field.default_value = spec.get("default").filter(|v| field.accepts(v)).cloned();
    Some(field)
}

impl McpFormField {
    fn set_choices(&mut self, spec: &Value, titled_key: &str) -> Option<()> {
        if let Some(items) = spec.get(titled_key) {
            let items = items.as_array()?;
            if !(1..=20).contains(&items.len()) {
                return None;
            }
            for item in items {
                self.add_choice(item["const"].as_str()?, item["title"].as_str()?)?;
            }
        } else {
            let items = spec["enum"].as_array()?;
            if !(1..=20).contains(&items.len()) {
                return None;
            }
            let titles = spec.get("enumNames").and_then(Value::as_array);
            if titles.is_some_and(|names| names.len() != items.len()) {
                return None;
            }
            for (i, item) in items.iter().enumerate() {
                let value = item.as_str()?;
                let title = match titles {
                    Some(names) => names[i].as_str()?,
                    None => value,
                };
                self.add_choice(value, title)?;
            }
        }
        Some(())
    }

    fn add_choice(&mut self, value: &str, title: &str) -> Option<()> {
        if value.trim() != value || !label(value, 100) || !label(title, 120) || self.has_choice(value) {
            return None;
        }
        self.choices.push(value.into());
        if title != value {
            self.choice_titles.insert(value.into(), title.into());
        }
        Some(())
    }

    fn has_choice(&self, value: &str) -> bool {
        self.choices.iter().any(|c| c == value)
    }

    fn accepts(&self, value: &Value) -> bool {
        let within = |n: f64| self.min.is_none_or(|min| n >= min) && self.max.is_none_or(|max| n <= max);
        let choice = |v: &Value| v.as_str().is_some_and(|s| self.has_choice(s));
        use McpFieldKind::*;
        match self.kind {
            Boolean => value.is_boolean(),
            Choice => choice(value),
            MultiChoice => value.as_array().is_some_and(|items| {
                within(items.len() as f64)
                    && items.iter().enumerate().all(|(i, v)| choice(v) && !items[..i].contains(v))
            }),
            Text => value.as_str().is_some_and(|s| label(s, 256) && within(s.chars().count() as f64)),
            Number | Integer => value.as_f64().is_some_and(|n| {
                n.is_finite()
                    && n.abs() <= MAX_NUMBER
                    && within(n)
                    && (!matches!(self.kind, Integer) || n.fract() == 0.0)
            }),
        }
    }
}

pub(super) fn valid(fields: &[McpFormField], values: &Value) -> bool {
    let Some(entries) = values.as_object() else {
        return false;
    };
    entries.keys().all(|k| fields.iter().any(|f| f.name == *k))
        && fields.iter().all(|f| entries.get(&f.name).map_or(!f.required, |v| f.accepts(v)))
}
