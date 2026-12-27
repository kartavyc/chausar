//! Remove workspace bindings from the definition being shared, without changing the saved version.
use crate::{def::Definition, expr};
use chausar_kernel::{Error, Result};
use serde_json::{Map, Value, json};

pub(crate) fn clear_accounts(def: &mut Definition) {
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
            // Absence means *all* matching accounts. Keep a deliberately unbound selection
            // instead. The editor offers an account picker and validation stops publication.
            *mailbox = json!({"connection_id": "", "account_id": ""});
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

/// Empty account choices are distinct from omitted, optional fields (which may select automatically).
pub(crate) fn check_accounts(fields: &Map<String, Value>) -> Result<()> {
    if missing_account(fields) {
        return Err(
            Error::invalid("This step needs an account.").recovery("Choose an account in this workspace.")
        );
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
