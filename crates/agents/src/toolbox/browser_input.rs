//! Normalize a few forms models use for existing browser tool fields. The canonical input
//! goes through the same facts, policy, approval, and browser checks as a correctly written call.

use chausar_kernel::{Error, Result};
use serde_json::{Map, Value, json};

type Fields = Map<String, Value>;

pub(super) fn repair(tool: &str, input: Value) -> Result<Value> {
    if !matches!(tool, "browser.tab" | "browser.snapshot" | "browser.wait" | "browser.click" | "browser.type")
    {
        return Ok(input);
    }
    let Value::Object(mut fields) = input else { return Err(wrapper()) };
    if fields.contains_key("arguments") {
        if fields.len() != 2 || fields.get("name").and_then(Value::as_str) != Some(tool) {
            return Err(wrapper());
        }
        let Some(Value::Object(arguments)) = fields.remove("arguments") else { return Err(wrapper()) };
        fields = arguments;
    }

    alias(&mut fields, "tab_id", "tab")?;
    alias(&mut fields, "tabId", "tab")?;
    field(&fields, "tab", |v| v.as_str().is_some_and(|s| !s.trim().is_empty()))?;
    // The typed handlers decode scalar values after policy. Catch malformed values here
    // so a partially repaired input cannot create an approval that could never run.
    match tool {
        "browser.snapshot" => {
            optional(&fields, "since", Value::is_string)?;
            flag(&fields, "full")?;
        }
        "browser.wait" => {
            alias(&mut fields, "timeoutMs", "timeout_ms")?;
            for key in ["text", "gone", "url"] {
                optional(&fields, key, Value::is_string)?;
            }
            optional(&fields, "timeout_ms", Value::is_u64)?;
            flag(&fields, "idle")?;
        }
        "browser.click" | "browser.type" => {
            let click = tool == "browser.click";
            element(&mut fields, click)?;
            if click {
                flag(&fields, "double")?;
                flag(&fields, "right")?;
            } else {
                alias(&mut fields, "replace", "clear")?;
                field(&fields, "text", Value::is_string)?;
                flag(&fields, "clear")?;
                flag(&fields, "submit")?;
            }
        }
        _ => {}
    }
    Ok(Value::Object(fields))
}

fn element(fields: &mut Fields, click: bool) -> Result<()> {
    let present = |key| fields.get(key).is_some_and(|v| !v.is_null());
    let (reference, target) = (present("ref"), present("target"));
    if click && (present("x") || present("y")) {
        if reference || target || !(present("x") && present("y")) {
            return Err(need_target(click));
        }
        field(fields, "x", Value::is_number)?;
        return field(fields, "y", Value::is_number);
    }
    if reference == target {
        return Err(need_target(click));
    }

    let raw = if target {
        let value = &fields["target"];
        if let Some(object) = value.as_object() {
            if object.len() == 2
                && object.get("role").and_then(Value::as_str).is_some_and(|s| !s.trim().is_empty())
                && object.get("name").is_some_and(Value::is_string)
            {
                return Ok(());
            }
            object.get("ref").filter(|_| object.len() == 1).unwrap_or(value)
        } else {
            value
        }
    } else {
        &fields["ref"]
    };
    let spelling = raw.as_str().unwrap_or_default();
    let Some(reference) = snapshot_ref(spelling) else {
        return Err(Error::invalid("Use the element ref from the latest browser snapshot.")
            .data(json!({"field": if target { "target" } else { "ref" }})));
    };
    // Keep an already canonical request intact, including explicit nulls bound to an approval.
    if target || spelling != reference {
        let reference = Value::String(reference.into());
        if target {
            fields.remove("target");
        }
        fields.insert("ref".into(), reference);
    }
    Ok(())
}

fn snapshot_ref(text: &str) -> Option<&str> {
    let text = text.trim();
    let reference = text.strip_prefix('[').and_then(|s| s.strip_suffix(']')).unwrap_or(text);
    let digits = reference.strip_prefix('e')?;
    (!digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())).then_some(reference)
}

fn alias(fields: &mut Fields, from: &str, to: &str) -> Result<()> {
    if let Some(value) = fields.remove(from) {
        if fields.contains_key(to) {
            return Err(Error::invalid(format!("Supply {to} only. Remove {from}."))
                .data(json!({"field": to, "alias": from})));
        }
        fields.insert(to.into(), value);
    }
    Ok(())
}

fn field(fields: &Fields, key: &str, valid: fn(&Value) -> bool) -> Result<()> {
    if fields.get(key).is_some_and(valid) { Ok(()) } else { Err(invalid_field(key)) }
}

fn optional(fields: &Fields, key: &str, valid: fn(&Value) -> bool) -> Result<()> {
    if fields.get(key).is_none_or(|v| v.is_null() || valid(v)) { Ok(()) } else { Err(invalid_field(key)) }
}

fn flag(fields: &Fields, key: &str) -> Result<()> {
    if fields.contains_key(key) { field(fields, key, Value::is_boolean) } else { Ok(()) }
}

fn invalid_field(key: &str) -> Error {
    Error::invalid(format!("Check the browser tool's {key} field.")).data(json!({"field": key}))
}

fn wrapper() -> Error {
    Error::invalid("Send the browser tool's arguments as an object with the fields from its description.")
        .data(json!({"field": "arguments"}))
}

fn need_target(click: bool) -> Error {
    if click {
        Error::invalid("Give one browser click target using a ref, a role and name, or both x and y.")
    } else {
        Error::invalid("Give one browser typing target using a ref or a role and name.")
    }
}
