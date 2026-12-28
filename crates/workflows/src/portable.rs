//! Remove workspace bindings from a definition that is shared or brought in, without changing any
//! saved version.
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

/// What an exported file may carry: no choice of this workspace's accounts.
pub(crate) fn clear_accounts(def: &mut Definition) {
    // An installed playbook injects all the owner's answers, even into steps that never use them.
    // Its installer will supply its own values for the same expressions in the next workspace.
    if def.settings.values.remove("playbook").is_some() {
        def.settings.values.remove("params");
    }
    reset_accounts(def);
}

/// Make every chosen account, mailbox, folder, calendar, phone line and browser profile be chosen
/// again. Import does this too, because an older or hand-written file can arrive with them filled in.
/// Ordinary words, such as recipients, subjects and instructions, are left as written.
pub(crate) fn reset_accounts(def: &mut Definition) {
    clear_folders(def);
    let settings = &mut def.settings.values;
    let mut references = vec![];
    for node in &mut def.nodes {
        // Leave a blocking, repairable choice. Omission would silently follow the agent.
        if let Some(pick) = node.config.get_mut("step_ai") {
            *pick = json!({"provider_id":"", "model":""});
        }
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
        if let Some((keys, input)) = tool_input(&mut node.config) {
            for key in keys {
                if let Some(value) = input.get_mut(*key).filter(|v| !v.is_null()) {
                    clear_value(value, &mut references);
                }
            }
        }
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
    matches!(
        key,
        "connection_id"
            | "account_id"
            | "connection"
            | "mailbox_id"
            | "mailbox"
            | "calendar_id"
            | "calendar_ids"
    )
}

/// Names too ordinary to reset everywhere, with the input of the tool where they pick something of
/// this workspace. Looks through `tools.call` to the tool it really runs.
fn tool_input(config: &mut Map<String, Value>) -> Option<(&'static [&'static str], &mut Map<String, Value>)> {
    let mut tool = config.get("tool")?.as_str()?.to_string();
    let mut input = config.get_mut("input")?;
    while tool == "tools.call" {
        tool = input.get("name")?.as_str()?.to_string();
        input = input.get_mut("input")?;
    }
    let keys: &'static [&'static str] = match tool.split_once('.')?.0 {
        "browser" => &["profile", "profile_id"],
        "phone" => &["line_id"],
        _ => return None,
    };
    Some((keys, input.as_object_mut()?))
}

/// Empty a fixed choice. A reference to a setting stays, and the setting behind it is emptied.
fn clear_value(value: &mut Value, references: &mut Vec<String>) {
    match value.as_str().and_then(expr::plain_path).as_deref().and_then(|p| p.strip_prefix("settings.")) {
        Some(path) => references.push(path.to_string()),
        None => *value = Value::String(String::new()),
    }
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
        if key == "calendar_ids"
            && let Value::Array(list) = value
        {
            // An empty list means every calendar. A chosen list must not turn into that.
            list.iter_mut().for_each(|v| clear_value(v, references));
        } else if (selection(key) || (filter && key == "value")) && !value.is_object() && !value.is_null() {
            clear_value(value, references);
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
/// Given the version's fixed values, a choice that points at an emptied or absent one is empty too,
/// so a tool cannot quietly fall back to whichever account is first.
pub(crate) fn check_accounts(fields: &Map<String, Value>, values: Option<&Map<String, Value>>) -> Result<()> {
    let mut scoped = fields.clone();
    let picked = tool_input(&mut scoped)
        .is_some_and(|(keys, input)| keys.iter().any(|k| input.get(*k).is_some_and(|v| unchosen(v, values))));
    if picked || missing_account(fields, values) {
        return Err(needs_account());
    }
    Ok(())
}

fn unchosen(value: &Value, values: Option<&Map<String, Value>>) -> bool {
    if value == "" {
        return true;
    }
    let Some(values) = values else { return false };
    let Some(path) = value.as_str().and_then(expr::plain_path) else { return false };
    let Some(path) = path.strip_prefix("settings.") else { return false };
    let mut parts = path.split('.');
    parts
        .next()
        .and_then(|key| values.get(key))
        .and_then(|root| parts.try_fold(root, |v, k| v.get(k)))
        .is_none_or(Value::is_null)
}

fn missing_account(fields: &Map<String, Value>, values: Option<&Map<String, Value>>) -> bool {
    fn missing(value: &Value, values: Option<&Map<String, Value>>) -> bool {
        match value {
            Value::Object(fields) => missing_account(fields, values),
            Value::Array(list) => list.iter().any(|v| missing(v, values)),
            _ => false,
        }
    }
    let filter = account_filter(fields);
    fields.iter().any(|(k, v)| {
        // A connection filled from an emptied setting is already refused by `fixed::chosen_later`.
        let behind = values.filter(|_| !fixed::CONNECTION_KEYS.contains(&k.as_str()));
        let chosen = selection(k) || (filter && k == "value");
        let listed =
            k == "calendar_ids" && v.as_array().is_some_and(|l| l.iter().any(|x| unchosen(x, behind)));
        (chosen && unchosen(v, behind)) || listed || missing(v, values)
    })
}
