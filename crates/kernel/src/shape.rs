//! Input must come as named fields. Serde also accepts a structure as a plain list
//! (`["agt_1", "autonomous"]`), but everything that judges a call before it runs reads fields by
//! name: it would find none, and the call would be judged by its label alone. So a list is refused
//! wherever the operation's schema does not expect one, at any depth.

use crate::{Code, Error, Result};
use serde_json::Value;

pub(crate) fn check(schema: &Value, input: &Value) -> Result<()> {
    if !matches!(input, Value::Object(_) | Value::Null) {
        return Err(refuse(""));
    }
    walk(schema, schema, input, "", 0).map_err(|at| refuse(&at))?;
    unknown(schema, input)
}

/// A field the operation does not know is refused by name, before anything is asked: what the
/// owner reads and what a yes is tied to are made from the fields the operation knows, so an
/// unknown one could only carry what nobody reads (safety review six, finding 52). A schema that
/// takes any field (a map, or free JSON) takes them.
fn unknown(schema: &Value, input: &Value) -> Result<()> {
    let Some(m) = input.as_object() else { return Ok(()) };
    let Some(known) = fields(schema) else { return Ok(()) };
    let mut extra: Vec<&str> = m.keys().map(String::as_str).filter(|k| !known.contains(*k)).collect();
    if extra.is_empty() {
        return Ok(());
    }
    extra.sort();
    let names = extra.iter().map(|k| format!("\"{k}\"")).collect::<Vec<_>>().join(", ");
    let said = if extra.len() == 1 {
        format!("This operation has no field {names}.")
    } else {
        format!("This operation has no fields {names}.")
    };
    Err(Error::new(Code::InvalidInput, said)
        .recovery("Use only the fields in the tool's description.")
        .data(serde_json::json!({"unknown_fields": extra})))
}

/// Every field name the schema's top level knows, in any of its forms; `None` when it takes any
/// field: a map, or an operation that declares no fields at all.
pub(crate) fn fields(schema: &Value) -> Option<std::collections::BTreeSet<String>> {
    fn gather(
        root: &Value,
        s: &Value,
        depth: u8,
        known: &mut std::collections::BTreeSet<String>,
        open: &mut bool,
        seen: &mut bool,
    ) {
        let mut all = vec![];
        parts(root, s, depth, &mut all);
        for p in all {
            // An operation that declares no fields at all takes free JSON (a bare `Value`).
            if let Some(props) = p.get("properties").and_then(Value::as_object).filter(|p| !p.is_empty()) {
                *seen = true;
                known.extend(props.keys().cloned());
            }
            match p.get("additionalProperties") {
                None | Some(Value::Bool(false)) => {}
                Some(_) => *open = true,
            }
            for choice in ["anyOf", "oneOf"] {
                for x in p.get(choice).and_then(Value::as_array).into_iter().flatten() {
                    if depth < 16 {
                        gather(root, x, depth + 1, known, open, seen);
                    }
                }
            }
        }
    }
    let (mut known, mut open, mut seen) = (std::collections::BTreeSet::new(), false, false);
    gather(schema, schema, 0, &mut known, &mut open, &mut seen);
    (seen && !open).then_some(known)
}

fn refuse(at: &str) -> Error {
    let place = if at.is_empty() { String::new() } else { format!(" ({})", at.trim_start_matches('.')) };
    Error::new(Code::InvalidInput, format!("Send this as named fields, not as a list{place}."))
        .recovery("Use an object with the field names from the tool's description.")
}

/// `Err` names the place of a list the schema does not expect. Anything else that does not fit is
/// left to the operation, which says it better.
fn walk(root: &Value, schema: &Value, v: &Value, at: &str, depth: u8) -> std::result::Result<(), String> {
    if !matches!(v, Value::Array(_) | Value::Object(_)) {
        return Ok(());
    }
    let Some(s) = schema.as_object() else { return Ok(()) };
    if depth > 64 {
        return Err(at.to_string());
    }
    let target = s.get("$ref").and_then(Value::as_str).and_then(|r| r.strip_prefix('#'));
    if let Some(target) = target.and_then(|p| root.pointer(p)) {
        walk(root, target, v, at, depth + 1)?;
    }
    for part in s.get("allOf").and_then(Value::as_array).into_iter().flatten() {
        walk(root, part, v, at, depth + 1)?;
    }
    for choice in ["anyOf", "oneOf"] {
        let Some(list) = s.get(choice).and_then(Value::as_array).filter(|l| !l.is_empty()) else { continue };
        let mut first = None;
        let fits = forms(root, list, v).iter().any(|x| match walk(root, x, v, at, depth + 1) {
            Ok(()) => true,
            Err(e) => {
                first.get_or_insert(e);
                false
            }
        });
        // An object no form takes is the operation's to explain; a list no form takes is refused.
        if !fits && (first.is_some() || v.is_array()) {
            return Err(first.unwrap_or_else(|| at.to_string()));
        }
    }
    match v {
        Value::Array(items) => {
            if !takes(s, "array") {
                return Err(at.to_string());
            }
            let fixed = s.get("prefixItems").and_then(Value::as_array);
            for (i, x) in items.iter().enumerate() {
                if let Some(of) = fixed.and_then(|f| f.get(i)).or_else(|| s.get("items")) {
                    walk(root, of, x, &format!("{at}.{i}"), depth + 1)?;
                }
            }
        }
        Value::Object(m) => {
            let props = s.get("properties").and_then(Value::as_object);
            for (k, x) in m {
                if let Some(of) = props.and_then(|p| p.get(k)).or_else(|| s.get("additionalProperties")) {
                    walk(root, of, x, &format!("{at}.{k}"), depth + 1)?;
                }
            }
        }
        _ => {}
    }
    Ok(())
}

/// Whether a schema's own type allows this kind. With no type given, named fields mean a structure
/// and anything else says nothing.
fn takes(s: &serde_json::Map<String, Value>, kind: &str) -> bool {
    match s.get("type") {
        Some(Value::String(x)) => x == kind,
        Some(Value::Array(xs)) => xs.iter().any(|x| x == kind),
        _ => !(kind == "array" && s.contains_key("properties")),
    }
}

/// A schema with what it refers to or is made of.
fn parts<'a>(
    root: &'a Value,
    schema: &'a Value,
    depth: u8,
    out: &mut Vec<&'a serde_json::Map<String, Value>>,
) {
    let Some(s) = schema.as_object().filter(|_| depth < 16) else { return };
    out.push(s);
    let target = s.get("$ref").and_then(Value::as_str).and_then(|r| r.strip_prefix('#'));
    for x in target
        .and_then(|p| root.pointer(p))
        .into_iter()
        .chain(s.get("allOf").and_then(Value::as_array).into_iter().flatten())
    {
        parts(root, x, depth + 1, out);
    }
}

/// The forms this value could really be. A form that does not know a field says nothing about it, so
/// without this a list hidden in one form's field would pass as another form's unknown field.
fn forms<'a>(root: &'a Value, list: &'a [Value], v: &Value) -> Vec<&'a Value> {
    let typed = |x: &Value, t: &str| {
        let mut all = vec![];
        parts(root, x, 0, &mut all);
        all.into_iter().all(|p| takes(p, t))
    };
    let Some(m) = v.as_object() else { return list.iter().filter(|x| typed(x, "array")).collect() };
    let field = |x: &'a Value, k: &str| {
        let mut all = vec![];
        parts(root, x, 0, &mut all);
        all.into_iter().find_map(|p| p.get("properties")?.get(k))
    };
    let mut could: Vec<&Value> = list
        .iter()
        .filter(|x| {
            let mut all = vec![];
            parts(root, x, 0, &mut all);
            let missing = all.iter().filter_map(|p| p.get("required")?.as_array()).flatten();
            let missing = missing.filter_map(Value::as_str).any(|k| !m.contains_key(k));
            let another =
                m.iter().any(|(k, y)| field(x, k).and_then(|f| f.get("const")).is_some_and(|c| c != y));
            !missing && !another && typed(x, "object")
        })
        .collect();
    for (k, _) in m.iter().filter(|(_, y)| y.is_array() || y.is_object()) {
        if could.iter().any(|x| field(x, k).is_some()) {
            could.retain(|x| field(x, k).is_some());
        }
    }
    could
}

#[cfg(test)]
mod tests {
    use super::*;
    use schemars::JsonSchema;
    use serde_json::json;

    #[derive(JsonSchema)]
    #[allow(dead_code)]
    struct Who {
        name: String,
        tags: Vec<String>,
    }
    #[derive(JsonSchema)]
    #[serde(tag = "kind", rename_all = "snake_case")]
    #[allow(dead_code)]
    enum Step {
        Call { who: Who },
        Wait { days: u32 },
    }
    #[derive(JsonSchema)]
    #[serde(untagged)]
    #[allow(dead_code)]
    enum OneOrMany {
        One(Who),
        Many(Vec<Who>),
    }
    #[derive(JsonSchema)]
    #[serde(untagged)]
    #[allow(dead_code)]
    enum Either {
        Named { who: Who },
        Loose { days: Option<u32> },
    }
    #[derive(JsonSchema)]
    #[serde(tag = "kind", rename_all = "snake_case")]
    #[allow(dead_code)]
    enum Wrapped {
        Person(Who),
        Nobody,
    }
    #[derive(JsonSchema)]
    #[allow(dead_code)]
    struct In {
        who: Who,
        loose: Option<Either>,
        wrapped: Option<Wrapped>,
        maybe: Option<Who>,
        list: Vec<Who>,
        steps: Vec<Step>,
        either: Option<OneOrMany>,
        pair: Option<(u32, u32)>,
        free: Value,
    }

    #[test]
    fn a_list_is_taken_only_where_one_belongs() {
        let s = serde_json::to_value(schemars::schema_for!(In)).unwrap();
        let who = json!({"name": "a", "tags": ["x", "y"]});
        let good = json!({"who": who, "maybe": null, "list": [who], "steps": [{"kind": "call", "who": who}],
            "either": [who], "pair": [1, 2], "loose": {"days": 2},
            "wrapped": {"kind": "person", "name": "a", "tags": ["x"]}, "free": [[1], {"a": [2]}]});
        check(&s, &good).unwrap();
        check(&s, &Value::Null).unwrap();
        let hidden = json!(["a", ["x"]]);
        for (bad, at) in [
            (json!(["a"]), "list."),
            (json!("a"), "list."),
            (json!({"who": hidden}), "(who)"),
            (json!({"maybe": hidden}), "(maybe)"),
            (json!({"list": [who, hidden]}), "(list.1)"),
            (json!({"steps": [{"kind": "call", "who": hidden}]}), "(steps.0.who)"),
            (json!({"steps": [["call", who]]}), "(steps.0)"),
            (json!({"steps": [{"kind": "call", "who": [["name", "a"]]}]}), "(steps.0.who)"),
            (json!({"loose": {"who": hidden, "days": 1}}), "(loose.who)"),
            (json!({"wrapped": {"kind": "person", "name": "a", "tags": [["x"]]}}), "(wrapped.tags.0)"),
            (json!({"wrapped": ["person", "a"]}), "(wrapped)"),
            (json!({"either": [hidden]}), "(either"),
        ] {
            let e = check(&s, &bad).expect_err(&bad.to_string());
            assert_eq!(e.code, Code::InvalidInput);
            assert!(e.message.contains(at), "{bad}: {}", e.message);
        }
    }
}
