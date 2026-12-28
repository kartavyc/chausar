//! Remove workspace bindings from the definition being shared, without changing the saved version.
use crate::def::{Definition, InboxAccountFilter};
use crate::{expr, fixed};
use chausar_kernel::{Error, Result};
use serde_json::{Map, Value, json};

// A label can mean something different in another account. The receiving owner
// must also choose the local address and sender again, even for a hand-written file.
pub(crate) fn clear_folders(def: &mut Definition) {
    for node in &mut def.nodes {
        if node.config.get("on").and_then(Value::as_str) == Some("message") {
            if let Some(folder) = node.config.get_mut("folder_id") {
                *folder = json!("");
            }
            if node.config.contains_key("bot_address") {
                node.config.insert("bot_address".into(), json!(""));
                node.config.insert("sender".into(), json!(""));
            }
        }
    }
}

pub(crate) fn clear_accounts(def: &mut Definition) {
    clear_folders(def);
    let settings = &mut def.settings.values;
    // An installed playbook injects all the owner's answers, even into steps that never use them.
    // Its installer will supply its own values for the same expressions in the next workspace.
    if settings.remove("playbook").is_some() {
        settings.remove("params");
    }
    let mut references = vec![];
    for node in &mut def.nodes {
        if node.config.get("on").and_then(Value::as_str) == Some("message")
            && let Some(mailbox) = node.config.get_mut("mailbox").filter(|m| !m.is_null())
        {
            // Omission means all accounts. Keep both fields, even in a malformed draft.
            // clear_fields below preserves fixed references and clears literal selections.
            *mailbox = json!({
                "connection_id": mailbox["connection_id"].as_str().unwrap_or_default(),
                "account_id": mailbox["account_id"].as_str().unwrap_or_default(),
            });
        }
        clear_fields(&mut node.config, &mut references);
    }
    clear_fields(settings, &mut references);
    // A reference to a fixed setting can travel. The actual choice behind it cannot.
    for path in references {
        let mut parts = path.split('.');
        if let Some(target) = parts
            .next()
            .and_then(|key| settings.get_mut(key))
            .and_then(|root| parts.try_fold(root, |v, k| v.get_mut(k)))
        {
            *target = Value::Null;
        }
    }
}

fn selection(key: &str) -> bool {
    matches!(key, "connection_id" | "account_id" | "connection" | "mailbox_id" | "mailbox")
}

// Event filters name the field separately from the account they match.
fn account_filter(fields: &Map<String, Value>) -> bool {
    fields.get("field").and_then(Value::as_str).and_then(|s| s.rsplit('.').next()).is_some_and(selection)
}

fn clear_fields(fields: &mut Map<String, Value>, references: &mut Vec<String>) {
    fn nested(value: &mut Value, references: &mut Vec<String>) {
        match value {
            Value::Object(fields) => clear_fields(fields, references),
            Value::Array(list) => list.iter_mut().for_each(|v| nested(v, references)),
            _ => {}
        }
    }
    let filter = account_filter(fields);
    for (key, value) in fields {
        if (selection(key) || (filter && key == "value")) && !value.is_object() && !value.is_null() {
            if let Some(path) = value.as_str().and_then(expr::plain_path)
                && let Some(rest) = path.strip_prefix("settings.")
            {
                references.push(rest.to_string());
            } else {
                *value = Value::String(String::new());
            }
        } else {
            nested(value, references);
        }
    }
}

/// Only an omitted filter means all folders. In particular, null and a cleared
/// ID in an imported draft require a deliberate choice before publication.
pub(crate) fn check_folder(fields: &Map<String, Value>) -> Result<()> {
    let Some(folder) = fields.get("folder_id") else { return Ok(()) };
    let channel = fields.get("channel").and_then(Value::as_str);
    if folder.as_str().is_none_or(|id| id.trim().is_empty())
        || fields.get("mailbox").is_none_or(|v| !v.is_object())
        || !matches!(channel, None | Some("any_email" | "gmail" | "mail" | "outlook"))
    {
        return Err(Error::invalid("This folder filter is incomplete.")
            .recovery("Choose an email account and a folder or label, or remove the folder filter."));
    }
    Ok(())
}

fn needs_account() -> Error {
    Error::invalid("This step needs an account.").recovery("Choose an account in this workspace.")
}

/// Message starts match exact IDs before any step can run. Bind only fixed settings from
/// this version when publishing, leaving the expressions in the saved definition.
pub(crate) fn bind_mailbox(mailbox: &mut InboxAccountFilter, values: &Map<String, Value>) -> Result<()> {
    for id in [&mut mailbox.connection_id, &mut mailbox.account_id] {
        if expr::is_template(id) {
            *id = fixed::written(id, values).ok_or_else(needs_account)?;
        }
        if id.trim().is_empty() {
            return Err(needs_account());
        }
    }
    Ok(())
}

/// Empty account choices are distinct from omitted, optional fields (which may select automatically).
pub(crate) fn check_accounts(fields: &Map<String, Value>) -> Result<()> {
    if missing_account(fields) {
        return Err(needs_account());
    }
    Ok(())
}

fn missing_account(fields: &Map<String, Value>) -> bool {
    fn missing(value: &Value) -> bool {
        match value {
            Value::Object(fields) => missing_account(fields),
            Value::Array(list) => list.iter().any(missing),
            _ => false,
        }
    }
    let filter = account_filter(fields);
    fields.iter().any(|(k, v)| ((selection(k) || (filter && k == "value")) && v == "") || missing(v))
}
