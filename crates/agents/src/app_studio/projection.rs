//! A link is a new, small document, never an export of the blueprint. Only visible controls
//! introduce shared state. Notes and calculations cannot pull in an unrelated private field.
use super::blueprint;
use chausar_kernel::{Error, Result};
use regex::Regex;
use serde_json::{Value, json};
use std::{collections::HashMap, sync::LazyLock};

fn unsafe_content() -> Error {
    Error::invalid("This app cannot be shared with controls.")
        .recovery("Check for private fields, links, markup or controls that use hidden values.")
}

static PRIVATE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)password|passcode|api[_ -]?key|(?:access|refresh|auth)[_ -]?token|secret|private[_ -]?key|github_pat_|AKIA[A-Z0-9]{16}|xox[baprs]-|https?://|javascript:|[<>]|[\x{202a}-\x{202e}\x{2066}-\x{2069}]").unwrap()
});
static SLOT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\{\{([a-zA-Z0-9_]+)\}\}").unwrap());

fn plain(value: &Value) -> Result<&str> {
    let s = value.as_str().ok_or_else(unsafe_content)?;
    if s.len() > 2048 || PRIVATE.is_match(s) {
        return Err(unsafe_content());
    }
    blueprint::check_model_input(s, "")?;
    Ok(s)
}

fn kind(b: &Value) -> &str {
    b["type"].as_str().unwrap_or_default()
}

// Preserve only the fixed codes used by calculations and filters. Custom option values,
// original ids, state keys and checklist ids can themselves contain private data.
fn option(b: &Value, input: &Value) -> Result<String> {
    let i = b["options"]
        .as_array()
        .and_then(|opts| opts.iter().position(|o| o["value"] == *input))
        .ok_or_else(unsafe_content)?;
    Ok(match input.as_str() {
        Some(code @ ("all" | "done" | "open" | "repeat" | "bulk" | "none")) => code.to_owned(),
        _ => format!("option_{i}"),
    })
}

fn start(b: &Value, source: &Value, value: &Value) -> Result<Value> {
    match kind(b) {
        "counter" if value.is_number() => {
            let n = value.as_f64().ok_or_else(unsafe_content)?;
            if b["min"].as_f64().is_some_and(|v| v > n)
                || b["max"].as_f64().is_some_and(|v| v < n)
                || b["step"].as_f64().is_some_and(|v| v <= 0.0)
            {
                return Err(unsafe_content());
            }
            Ok(value.clone())
        }
        "toggle" if value.is_boolean() => Ok(value.clone()),
        // Never include the owner's saved text, even if another block references this input.
        "text_input" => Ok(json!("")),
        "choice" => Ok(json!(option(b, value)?)),
        "checklist" => {
            let filter = b["filterKey"].as_str().and_then(|k| source[k].as_str());
            let mut rows = Vec::new();
            for row in value.as_array().ok_or_else(unsafe_content)? {
                let done = row["done"].as_bool().unwrap_or(false);
                if matches!((filter, done), (Some("open"), true) | (Some("done"), false)) {
                    continue;
                }
                rows.push(
                    json!({"id":format!("r{}",rows.len()), "label":plain(&row["label"])?, "done":done}),
                );
            }
            Ok(Value::Array(rows))
        }
        _ => Err(unsafe_content()),
    }
}

pub(super) fn project(text: &str) -> Result<Value> {
    let app = blueprint::parse(text)?;
    let blocks = app["blocks"].as_array().ok_or_else(unsafe_content)?;
    let mut fields = HashMap::new();
    let mut state = json!({});
    let source = &app["initialState"];
    for (i, b) in blocks.iter().enumerate() {
        if matches!(kind(b), "note" | "metric" | "action_button") {
            continue;
        }
        let key = plain(&b["stateKey"])?;
        let name = format!("f{i}");
        if fields.insert(key, (name.clone(), b)).is_some() {
            return Err(unsafe_content());
        }
        state[name] = start(b, source, &source[key])?;
    }
    if fields.is_empty() {
        return Err(unsafe_content());
    }
    let mut out = Vec::new();
    for (i, b) in blocks.iter().enumerate() {
        let typ = kind(b);
        let mut control = json!({"id": format!("b{i}"), "type":typ});
        if b.get("label").is_some() {
            control["label"] = json!(plain(&b["label"])?);
        }
        let mut copy_key = |key: &str, required: &str| -> Result<()> {
            let (name, field) = fields.get(plain(&b[key])?).ok_or_else(unsafe_content)?;
            if !required.is_empty() && kind(field) != required {
                return Err(unsafe_content());
            }
            control[key] = json!(name);
            Ok(())
        };
        if typ != "note" && !(typ == "action_button" && b["action"] == "reset_state") {
            copy_key("stateKey", "")?;
        }
        for (block, key, required) in [
            ("metric", "factorKey", "counter"),
            ("metric", "discountKey", "choice"),
            ("metric", "rushKey", "toggle"),
            ("text_input", "addToListKey", "checklist"),
            ("checklist", "filterKey", "choice"),
        ] {
            if typ == block && b.get(key).is_some() {
                copy_key(key, required)?;
            }
        }
        for (block, keys) in [
            ("toggle", &["hint"][..]),
            ("metric", &["prefix", "suffix", "aggregation"]),
            ("checklist", &["emptyText"]),
            ("text_input", &["placeholder", "addLabel"]),
            ("action_button", &["action"]),
        ] {
            if typ == block {
                for &key in keys {
                    if let Some(v) = b.get(key) {
                        control[key] = json!(plain(v)?);
                    }
                }
            }
        }
        for (block, key) in [
            ("counter", "min"),
            ("counter", "max"),
            ("counter", "step"),
            ("metric", "rushBonus"),
            ("action_button", "delta"),
        ] {
            if typ == block
                && let Some(n) = b.get(key)
            {
                if !n.is_number() {
                    return Err(unsafe_content());
                }
                control[key] = n.clone();
            }
        }
        match typ {
            "choice" => {
                let options = b["options"].as_array().ok_or_else(unsafe_content)?;
                if options.len() > 32 {
                    return Err(unsafe_content());
                }
                let mut clean = Vec::new();
                for o in options {
                    let code = option(b, &o["value"])?;
                    if clean.iter().any(|item: &Value| item["value"] == code) {
                        return Err(unsafe_content());
                    }
                    clean.push(json!({"label":plain(&o["label"])?, "value":code}));
                }
                control["options"] = Value::Array(clean);
            }
            "note" => {
                let text = plain(&b["text"])?;
                let mut clean = String::new();
                let mut end = 0;
                for caps in SLOT.captures_iter(text) {
                    let matched = caps.get(0).unwrap();
                    let (name, _) = fields.get(&caps[1]).ok_or_else(unsafe_content)?;
                    clean.push_str(&text[end..matched.start()]);
                    clean.push_str(&format!("{{{{{name}}}}}"));
                    end = matched.end();
                }
                clean.push_str(&text[end..]);
                control["text"] = json!(clean);
            }
            "action_button" if b["action"] != "reset_state" => {
                let (_, field) = fields.get(plain(&b["stateKey"])?).ok_or_else(unsafe_content)?;
                match (b["action"].as_str(), kind(field)) {
                    (Some("clear_done"), "checklist") | (Some("increment"), "counter") => (),
                    (Some("set_state"), "toggle") if b["value"].is_boolean() => {
                        control["value"] = b["value"].clone()
                    }
                    (Some("set_state"), "counter") if b["value"].is_number() => {
                        control["value"] = start(field, source, &b["value"])?;
                    }
                    (Some("set_state"), "choice") => control["value"] = json!(option(field, &b["value"])?),
                    _ => return Err(unsafe_content()),
                }
            }
            _ => (),
        }
        out.push(control);
    }
    let page = json!({
        "schemaVersion":1, "title":plain(&app["title"])?,
        "subtitle":app.get("subtitle").map(plain).transpose()?.unwrap_or_default(),
        "accent":app["accent"].as_str().unwrap_or("jade"),
        "initialState":state, "blocks":out, "checks":[],
    });
    if page.to_string().len() > 64000 {
        return Err(unsafe_content());
    }
    Ok(page)
}
