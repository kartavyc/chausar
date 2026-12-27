//! Structured answers. Providers that can follow a schema only accept a strict dialect, others only
//! follow instructions, and any of them can get it wrong, so every answer is checked here against
//! the schema the caller really asked for.

use serde_json::{Map, Value, json};

/// Rewrite a schema into the strict dialect OpenAI-style structured output accepts: every property
/// listed as required (optional ones may be null) and nothing undeclared. `None` when the shape
/// cannot be expressed that way, such as free-form maps; use `instruct` then.
pub fn strict(schema: &Value) -> Option<Value> {
    let mut out = tighten(schema)?;
    for defs in ["$defs", "definitions"] {
        if let Some(Value::Object(d)) = schema.get(defs) {
            let fixed: Option<Map<String, Value>> =
                d.iter().map(|(k, v)| Some((k.clone(), tighten(v)?))).collect();
            out[defs] = Value::Object(fixed?);
        }
    }
    (out["type"] == "object").then_some(out)
}

const KEPT: &[&str] = &[
    "type",
    "enum",
    "anyOf",
    "$ref",
    "items",
    "description",
    "pattern",
    "minimum",
    "maximum",
    "multipleOf",
    "minItems",
    "maxItems",
];
const FORMATS: &[&str] =
    &["date-time", "time", "date", "duration", "email", "hostname", "ipv4", "ipv6", "uuid"];

fn tighten(s: &Value) -> Option<Value> {
    let o = s.as_object()?;
    if let Some(all) = o.get("allOf").and_then(Value::as_array) {
        // `allOf` with one entry is how generators attach a description to a reference.
        return if all.len() == 1 { tighten(&all[0]) } else { None };
    }
    let mut out = Map::new();
    for (k, v) in o {
        match k.as_str() {
            "anyOf" | "oneOf" => {
                let options: Option<Vec<Value>> = v.as_array()?.iter().map(tighten).collect();
                out.insert("anyOf".into(), options?.into());
            }
            "const" => {
                out.insert("enum".into(), json!([v]));
            }
            "items" => {
                out.insert(k.clone(), tighten(v)?);
            }
            "format" if v.as_str().is_some_and(|f| FORMATS.contains(&f)) => {
                out.insert(k.clone(), v.clone());
            }
            k if KEPT.contains(&k) => {
                out.insert(k.into(), v.clone());
            }
            _ => {}
        }
    }
    let is = |t: &str| types(o).contains(&t);
    if is("object") || o.contains_key("properties") {
        let props = o.get("properties").and_then(Value::as_object)?;
        if o.get("additionalProperties").is_some_and(|a| a.is_object() || a == &Value::Bool(true)) {
            return None;
        }
        let needed = required(o);
        let mut fixed = Map::new();
        for (name, p) in props {
            let p = tighten(p)?;
            fixed.insert(name.clone(), if needed.contains(&name.as_str()) { p } else { or_null(p) });
        }
        out.entry("type").or_insert("object".into());
        out.insert("required".into(), props.keys().cloned().collect::<Vec<_>>().into());
        out.insert("properties".into(), Value::Object(fixed));
        out.insert("additionalProperties".into(), false.into());
    }
    if is("array") && !out.contains_key("items") {
        return None;
    }
    // A schema that allows anything cannot be strict.
    (out.contains_key("type")
        || out.contains_key("anyOf")
        || out.contains_key("$ref")
        || out.contains_key("enum"))
    .then_some(Value::Object(out))
}
fn types(o: &Map<String, Value>) -> Vec<&str> {
    match o.get("type") {
        Some(Value::String(s)) => vec![s],
        Some(Value::Array(a)) => a.iter().filter_map(Value::as_str).collect(),
        _ => vec![],
    }
}
fn required(o: &Map<String, Value>) -> Vec<&str> {
    o.get("required").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).collect()
}
fn or_null(mut p: Value) -> Value {
    if let Some(Value::Array(e)) = p.get_mut("enum")
        && !e.contains(&Value::Null)
    {
        e.push(Value::Null);
    }
    match p.get("type").cloned() {
        Some(Value::String(t)) if t != "null" => p["type"] = json!([t, "null"]),
        Some(Value::Array(mut a)) if !a.contains(&json!("null")) => {
            a.push("null".into());
            p["type"] = a.into();
        }
        Some(_) => {}
        None if p.get("enum").is_some() => {}
        None => {
            let mut options = match p.get("anyOf") {
                Some(Value::Array(a)) => a.clone(),
                _ => vec![p.clone()],
            };
            if !options.iter().any(|o| o["type"] == "null") {
                options.push(json!({ "type": "null" }));
            }
            p = json!({ "anyOf": options });
        }
    }
    p
}

/// Words that make a model without schema support answer in the right shape.
pub fn instruct(schema: &Value) -> String {
    format!(
        "Your final message must be one JSON value that matches this JSON Schema, with no other text, no explanation and no code fence:\n{schema}"
    )
}

/// The answer in `text` if it is there and really matches.
pub fn answer(text: &str, schema: &Value) -> Result<Value, String> {
    let mut v = extract(text).ok_or("the answer is not JSON")?;
    drop_nulls(&mut v, schema, schema);
    check(&v, schema)?;
    Ok(v)
}

/// Find JSON in a message: all of it, a fenced block, or the first complete object or list.
fn extract(text: &str) -> Option<Value> {
    if let Ok(v) = serde_json::from_str(text.trim()) {
        return Some(v);
    }
    for block in text.split("```").skip(1).step_by(2) {
        let body = block.split_once('\n').map_or(block, |(first, rest)| {
            if first.trim().chars().all(|c| c.is_ascii_alphanumeric()) { rest } else { block }
        });
        if let Ok(v) = serde_json::from_str(body.trim()) {
            return Some(v);
        }
    }
    text.char_indices()
        .filter(|(_, c)| matches!(c, '{' | '['))
        .take(50)
        .find_map(|(i, _)| serde_json::Deserializer::from_str(&text[i..]).into_iter::<Value>().next()?.ok())
}

fn resolve<'a>(s: &'a Value, root: &'a Value) -> &'a Value {
    let mut s = s;
    for _ in 0..32 {
        match s.get("$ref").and_then(Value::as_str).and_then(|r| r.strip_prefix('#')) {
            Some("") => return root,
            Some(p) => match root.pointer(p) {
                Some(t) => s = t,
                None => return &Value::Null,
            },
            None => break,
        }
    }
    s
}
/// Strict dialects force models to write null for what they leave out. Undo that.
fn drop_nulls(v: &mut Value, s: &Value, root: &Value) {
    let s = resolve(s, root);
    if let (Value::Object(o), Some(props)) = (&mut *v, s.get("properties").and_then(Value::as_object)) {
        let needed = s.as_object().map(required).unwrap_or_default();
        o.retain(|k, x| {
            !(x.is_null()
                && !needed.contains(&k.as_str())
                && props.get(k).is_some_and(|p| verify(x, p, root, "").is_err()))
        });
        for (k, x) in o.iter_mut() {
            if let Some(p) = props.get(k) {
                drop_nulls(x, p, root);
            }
        }
    }
    if let (Value::Array(a), Some(items)) = (&mut *v, s.get("items")) {
        a.iter_mut().for_each(|x| drop_nulls(x, items, root));
    }
    for key in ["anyOf", "oneOf", "allOf"] {
        for option in s.get(key).and_then(Value::as_array).into_iter().flatten() {
            let mut copy = v.clone();
            drop_nulls(&mut copy, option, root);
            if verify(&copy, option, root, "").is_ok() {
                *v = copy;
                break;
            }
        }
    }
}

/// Check the parts of JSON Schema that schemars and people actually write. Says where it failed.
pub fn check(v: &Value, schema: &Value) -> Result<(), String> {
    verify(v, schema, schema, "")
}
fn verify(v: &Value, s: &Value, root: &Value, at: &str) -> Result<(), String> {
    let s = resolve(s, root);
    let place = || if at.is_empty() { "the answer".to_string() } else { at.to_string() };
    let o = match s {
        Value::Bool(false) => return Err(format!("{} is not allowed", place())),
        Value::Object(o) => o,
        _ => return Ok(()),
    };
    let allowed = types(o);
    if !allowed.is_empty() && !allowed.iter().any(|t| is_type(v, t)) {
        return Err(format!("{} should be {}", place(), allowed.join(" or ")));
    }
    if let Some(Value::Array(e)) = o.get("enum")
        && !e.contains(v)
    {
        return Err(format!("{} should be one of {}", place(), Value::from(e.clone())));
    }
    if let Some(c) = o.get("const")
        && c != v
    {
        return Err(format!("{} should be {c}", place()));
    }
    let bound = |k: &str| o.get(k).and_then(Value::as_f64);
    if let Some(n) = v.as_f64()
        && (bound("minimum").is_some_and(|m| n < m) || bound("maximum").is_some_and(|m| n > m))
    {
        return Err(format!("{} is out of range", place()));
    }
    let size = match v {
        Value::String(t) => Some((t.chars().count(), "minLength", "maxLength")),
        Value::Array(a) => Some((a.len(), "minItems", "maxItems")),
        _ => None,
    };
    if let Some((n, min, max)) = size
        && (bound(min).is_some_and(|m| (n as f64) < m) || bound(max).is_some_and(|m| n as f64 > m))
    {
        return Err(format!("{} has the wrong length", place()));
    }
    if let Value::Object(x) = v {
        for k in required(o) {
            if !x.contains_key(k) {
                return Err(format!("{} is missing {k}", place()));
            }
        }
        let props = o.get("properties").and_then(Value::as_object);
        for (k, x) in x {
            let here = format!("{at}/{k}");
            match (props.and_then(|p| p.get(k)), o.get("additionalProperties")) {
                (Some(p), _) => verify(x, p, root, &here)?,
                (None, Some(Value::Bool(false))) => return Err(format!("{here} is not expected")),
                (None, Some(extra)) => verify(x, extra, root, &here)?,
                _ => {}
            }
        }
    }
    if let (Value::Array(a), Some(items)) = (v, o.get("items")) {
        for (i, x) in a.iter().enumerate() {
            verify(x, items, root, &format!("{at}/{i}"))?;
        }
    }
    for part in o.get("allOf").and_then(Value::as_array).into_iter().flatten() {
        verify(v, part, root, at)?;
    }
    for key in ["anyOf", "oneOf"] {
        if let Some(Value::Array(options)) = o.get(key)
            && !options.iter().any(|p| verify(v, p, root, at).is_ok())
        {
            return Err(format!("{} matches none of the allowed shapes", place()));
        }
    }
    Ok(())
}
fn is_type(v: &Value, t: &str) -> bool {
    match t {
        "object" => v.is_object(),
        "array" => v.is_array(),
        "string" => v.is_string(),
        "boolean" => v.is_boolean(),
        "null" => v.is_null(),
        "integer" => v.is_i64() || v.is_u64() || v.as_f64().is_some_and(|f| f.fract() == 0.0),
        "number" => v.is_number(),
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use schemars::JsonSchema;
    use serde::{Deserialize, Serialize};

    #[derive(Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
    #[serde(rename_all = "snake_case")]
    enum Mood {
        Good,
        Bad,
    }
    #[derive(Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
    struct Inner {
        n: u32,
        mood: Option<Mood>,
    }
    #[derive(Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
    struct Outer {
        title: String,
        #[serde(default)]
        tags: Vec<String>,
        note: Option<String>,
        inner: Option<Inner>,
    }
    fn outer() -> Value {
        serde_json::to_value(schemars::schema_for!(Outer)).unwrap()
    }

    fn assert_strict(s: &Value) {
        match s {
            Value::Object(o) => {
                if let Some(p) = o.get("properties").and_then(Value::as_object) {
                    assert_eq!(o["additionalProperties"], false);
                    assert_eq!(o["required"].as_array().unwrap().len(), p.len());
                }
                for banned in ["default", "oneOf", "allOf", "title", "$schema", "const"] {
                    assert!(o.get(banned).is_none_or(|v| v.is_object()), "{banned} in {s}");
                }
                o.values().for_each(assert_strict);
            }
            Value::Array(a) => a.iter().for_each(assert_strict),
            _ => {}
        }
    }

    #[test]
    fn strict_rewrites_generated_schemas_and_answers_come_back_whole() {
        let schema = outer();
        let s = strict(&schema).expect("expressible");
        assert_strict(&s);
        // What a strict provider sends: null for everything left out.
        let text = r#"{"title":"A","tags":[],"note":null,"inner":{"n":3,"mood":null}}"#;
        let v = answer(text, &schema).unwrap();
        let o: Outer = serde_json::from_value(v).unwrap();
        assert_eq!(o.inner, Some(Inner { n: 3, mood: None }));
    }
    #[test]
    fn free_maps_cannot_be_strict() {
        assert!(strict(&json!({"type":"object","properties":{"m":{"type":"object","additionalProperties":{"type":"string"}}}})).is_none());
        assert!(strict(&json!({"type":"array","items":{"type":"string"}})).is_none());
        assert!(strict(&json!({"type":"object","properties":{"any":true}})).is_none());
    }
    #[test]
    fn optional_null_is_dropped_only_when_null_is_not_allowed() {
        let schema =
            json!({"type":"object","properties":{"a":{"type":"string"},"b":{"type":["string","null"]}}});
        assert_eq!(answer(r#"{"a":null,"b":null}"#, &schema).unwrap(), json!({"b":null}));
    }
    #[test]
    fn finds_json_in_chatter_and_rejects_the_wrong_shape() {
        let schema = json!({"type":"object","properties":{"n":{"type":"integer","maximum":5}},"required":["n"],"additionalProperties":false});
        assert_eq!(answer("Here you go:\n```json\n{\"n\": 2}\n```\nDone.", &schema).unwrap()["n"], 2);
        assert_eq!(answer("Sure {not json} then {\"n\": 3} ok", &schema).unwrap()["n"], 3);
        assert!(answer("{\"n\": 9}", &schema).unwrap_err().contains("out of range"));
        assert!(answer("{\"n\": 1, \"x\": 1}", &schema).unwrap_err().contains("/x"));
        assert!(answer("{}", &schema).unwrap_err().contains("missing n"));
        assert!(answer("no", &schema).is_err());
    }
}
