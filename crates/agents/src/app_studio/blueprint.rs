//! Validate the declarative format before writing model output or restoring a file.
use super::history::MAX_BLUEPRINT;
use chausar_kernel::{Code, Error, Result};
use serde_json::Value;
use std::{collections::HashSet, sync::LazyLock};

fn invalid() -> Error {
    Error::invalid("The app change does not contain a valid declarative blueprint.")
        .recovery("Check the app controls and try a smaller change.")
}

fn text(v: &Value) -> bool {
    v.as_str().is_some_and(|s| !s.trim().is_empty())
}

fn scalar(v: &Value) -> bool {
    v.is_string() || v.is_boolean() || v.is_number()
}

fn id(s: &str, max: usize, hyphens: bool) -> bool {
    !s.is_empty()
        && s.len() <= max
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || (hyphens && b == b'-'))
}

fn state_key(key: &str) -> bool {
    id(key, 40, false)
        && !matches!(
            key,
            "__proto__"
                | "prototype"
                | "constructor"
                | "toString"
                | "valueOf"
                | "toLocaleString"
                | "isPrototypeOf"
                | "hasOwnProperty"
                | "propertyIsEnumerable"
                | "__defineGetter__"
                | "__defineSetter__"
                | "__lookupGetter__"
                | "__lookupSetter__"
        )
}

fn state(v: &Value) -> bool {
    v.as_object().is_some_and(|state| {
        state.iter().all(|(key, value)| {
            state_key(key)
                && (scalar(value)
                    || value.as_array().is_some_and(|list| {
                        let mut ids = HashSet::new();
                        list.len() <= 100
                            && list.iter().enumerate().all(|(i, item)| {
                                let key = item["id"]
                                    .as_str()
                                    .map(str::trim)
                                    .filter(|s| !s.is_empty())
                                    .map_or_else(|| format!("item_{}", i + 1), str::to_owned);
                                item["label"].is_string() && ids.insert(key)
                            })
                    }))
        })
    })
}

fn block(v: &Value) -> bool {
    if ["stateKey", "filterKey", "addToListKey", "factorKey", "rushKey", "discountKey"]
        .iter()
        .any(|k| v.get(*k).is_some_and(|field| !field.as_str().is_some_and(state_key)))
    {
        return false;
    }
    let label = text(&v["label"]);
    let field = label && text(&v["stateKey"]);
    match v["type"].as_str() {
        Some("note") => v["text"].is_string(),
        Some("metric") => {
            field
                && v.get("aggregation").is_none_or(|agg| {
                    matches!(
                        agg.as_str(),
                        Some("value" | "list_total" | "list_done" | "list_open" | "multiply" | "quote_total")
                    )
                })
        }
        Some("counter") => {
            field
                && v.get("step").is_none_or(|n| n.as_f64().is_some_and(|step| step > 0.0))
                && v["min"].as_f64().unwrap_or(f64::NEG_INFINITY)
                    <= v["max"].as_f64().unwrap_or(f64::INFINITY)
        }
        Some("text_input" | "toggle" | "checklist") => field,
        Some("choice") => {
            field
                && v["options"].as_array().is_some_and(|options| {
                    !options.is_empty()
                        && options.iter().all(|opt| opt["value"].is_string() && opt["label"].is_string())
                })
        }
        Some("action_button") => match v["action"].as_str() {
            Some("reset_state") => label,
            Some("increment" | "clear_done") => field,
            Some("set_state") => field && scalar(&v["value"]),
            _ => false,
        },
        _ => false,
    }
}

pub(super) fn check(v: &Value) -> bool {
    text(&v["name"])
        && v["steps"].as_array().is_some_and(|steps| {
            steps.len() <= 50
                && steps.iter().all(|step| {
                    step["blockId"].as_str().is_some_and(|s| id(s, 48, true))
                        && match step["kind"].as_str() {
                            Some("toggle" | "press_action") => true,
                            Some("increment" | "decrement") => step
                                .get("times")
                                .is_none_or(|v| v.as_u64().is_some_and(|n| (1..=20).contains(&n))),
                            Some("type") => step["text"].is_string(),
                            Some("choose") => step["value"].is_string(),
                            Some("add_item") => text(&step["label"]),
                            Some("toggle_item") => step["index"].is_u64(),
                            Some("press_key") => {
                                matches!(step["key"].as_str(), Some("Enter" | "ArrowUp" | "ArrowDown"))
                            }
                            _ => false,
                        }
                })
        })
        && v["assertions"].as_array().is_some_and(|assertions| {
            assertions.len() <= 50
                && assertions.iter().all(|a| match a["kind"].as_str() {
                    Some("state_equals") => {
                        a["stateKey"].as_str().is_some_and(state_key) && scalar(&a["expected"])
                    }
                    Some("list_length" | "list_done_count") => {
                        a["stateKey"].as_str().is_some_and(state_key) && a["expected"].is_u64()
                    }
                    Some("metric_equals") => {
                        a["blockId"].as_str().is_some_and(|s| id(s, 48, true)) && a["expected"].is_string()
                    }
                    _ => false,
                })
        })
}

pub(super) fn parse(raw: &str) -> Result<Value> {
    if raw.len() as u64 > MAX_BLUEPRINT {
        return Err(invalid());
    }
    let v: Value = serde_json::from_str(raw).map_err(|_| invalid())?;
    let mut ids = HashSet::new();
    if v["schemaVersion"].as_u64() != Some(1)
        || !text(&v["title"])
        || !matches!(v["accent"].as_str(), None | Some("jade" | "ink" | "amber" | "slate"))
        || !v.get("initialState").is_none_or(state)
        || !v["blocks"].as_array().is_some_and(|blocks| {
            blocks.len() <= 40
                && blocks.iter().all(|b| {
                    b["id"].as_str().is_some_and(|name| id(name, 48, true) && ids.insert(name)) && block(b)
                })
        })
        || !v.get("checks").is_none_or(|checks| {
            checks.as_array().is_some_and(|checks| {
                let mut names = HashSet::new();
                checks.len() <= 20
                    && checks.iter().enumerate().all(|(i, c)| {
                        let name = c["id"]
                            .as_str()
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map_or_else(|| format!("check_{}", i + 1), str::to_owned);
                        state_key(&name.replace('-', "_")) && names.insert(name) && check(c)
                    })
            })
        })
    {
        return Err(invalid());
    }
    Ok(v)
}

static SECRET: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(r"(?i)\b(sk-[a-z0-9_-]{16,}|gh[pousr]_[a-z0-9]{20,}|AIza[0-9a-z_-]{20,}|Bearer\s+[a-z0-9._-]{16,})\b|-----BEGIN [A-Z ]*PRIVATE KEY-----")
        .expect("valid App Studio secret patterns")
});

pub(super) fn check_model_input(blueprint: &str, request: &str) -> Result<()> {
    if SECRET.is_match(blueprint) || SECRET.is_match(request) {
        return Err(Error::new(Code::Denied, "This app change contains text that looks like a secret.")
            .recovery("Remove keys or tokens from the app and request before using AI."));
    }
    Ok(())
}

pub(super) fn from_model(raw: &str) -> Result<String> {
    let text = raw.trim();
    let text = text
        .strip_prefix("```json\n")
        .or_else(|| text.strip_prefix("```\n"))
        .and_then(|body| body.strip_suffix("```"))
        .unwrap_or(text)
        .trim();
    if text.len() as u64 <= MAX_BLUEPRINT
        && serde_json::from_str::<Value>(text).is_ok_and(|v| v["refused"] == Value::Bool(true))
    {
        return Err(Error::new(Code::NotAllowedNow, "The model declined to change this app."));
    }
    check_model_input(text, "")?;
    Ok(serde_json::to_string_pretty(&parse(text)?)? + "\n")
}
