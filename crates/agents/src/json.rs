//! Getting a JSON answer that fits a schema out of a model's reply.

use serde_json::Value;

/// The structured answer, or why the reply does not contain one.
pub fn fit(data: Option<Value>, text: &str, schema: &Value) -> Result<Value, String> {
    let v = match data {
        Some(v) => v,
        None => find(text).ok_or("there was no JSON in it")?,
    };
    check(&v, schema, schema, "")?;
    Ok(v)
}
/// The last complete JSON object or list in a reply, with or without a code fence.
pub fn find(text: &str) -> Option<Value> {
    let t = text.trim();
    if let Ok(v) = serde_json::from_str::<Value>(t)
        && (v.is_object() || v.is_array())
    {
        return Some(v);
    }
    let mut found = None;
    let mut at = 0;
    while let Some(i) = t[at..].find(['{', '[']) {
        let start = at + i;
        let mut s = serde_json::Deserializer::from_str(&t[start..]).into_iter::<Value>();
        match s.next() {
            Some(Ok(v)) => {
                at = start + s.byte_offset().max(1);
                found = Some(v);
            }
            _ => at = start + 1,
        }
    }
    found
}

/// The parts of JSON Schema that matter for model answers: types, required fields, enums, limits,
/// unions and local references. Anything else is accepted rather than guessed at.
fn check(v: &Value, s: &Value, root: &Value, at: &str) -> Result<(), String> {
    let place =
        || if at.is_empty() { "the answer".to_string() } else { at.trim_start_matches('/').to_string() };
    if let Some(r) = s["$ref"].as_str() {
        return match r.strip_prefix('#').and_then(|p| root.pointer(p)) {
            Some(s) => check(v, s, root, at),
            None => Ok(()),
        };
    }
    for all in s["allOf"].as_array().into_iter().flatten() {
        check(v, all, root, at)?;
    }
    for key in ["anyOf", "oneOf"] {
        if let Some(any) = s[key].as_array() {
            let mut why = String::new();
            if !any.iter().any(|s| check(v, s, root, at).map_err(|e| why = e).is_ok()) {
                return Err(why);
            }
        }
    }
    if let Some(list) = s["enum"].as_array()
        && !list.contains(v)
    {
        return Err(format!("{} must be one of {}", place(), Value::from(list.clone())));
    }
    if let Some(c) = s.get("const")
        && c != v
    {
        return Err(format!("{} must be {c}", place()));
    }
    let is = |t: &str| match t {
        "object" => v.is_object(),
        "array" => v.is_array(),
        "string" => v.is_string(),
        "boolean" => v.is_boolean(),
        "null" => v.is_null(),
        "integer" => v.is_i64() || v.is_u64() || v.as_f64().is_some_and(|n| n.fract() == 0.0),
        "number" => v.is_number(),
        _ => true,
    };
    let types: Vec<&str> = match &s["type"] {
        Value::String(t) => vec![t],
        Value::Array(a) => a.iter().filter_map(Value::as_str).collect(),
        _ => vec![],
    };
    if !types.is_empty() && !types.iter().any(|t| is(t)) {
        return Err(format!("{} must be {}", place(), types.join(" or ")));
    }
    if let Some(o) = v.as_object() {
        for r in s["required"].as_array().into_iter().flatten().filter_map(Value::as_str) {
            if !o.contains_key(r) {
                return Err(format!("{} needs \"{r}\"", place()));
            }
        }
        for (key, x) in o {
            match s["properties"].get(key) {
                Some(p) => check(x, p, root, &format!("{at}/{key}"))?,
                None if s["additionalProperties"] == Value::Bool(false) => {
                    return Err(format!("{} has an unknown field \"{key}\"", place()));
                }
                None if s["additionalProperties"].is_object() => {
                    check(x, &s["additionalProperties"], root, &format!("{at}/{key}"))?
                }
                None => {}
            }
        }
    }
    if let Some(a) = v.as_array() {
        if s["minItems"].as_u64().is_some_and(|n| (a.len() as u64) < n)
            || s["maxItems"].as_u64().is_some_and(|n| a.len() as u64 > n)
        {
            return Err(format!("{} has the wrong number of items", place()));
        }
        if s["items"].is_object() {
            for (n, x) in a.iter().enumerate() {
                check(x, &s["items"], root, &format!("{at}/{n}"))?;
            }
        }
    }
    if let Some(n) = v.as_f64()
        && (s["minimum"].as_f64().is_some_and(|m| n < m) || s["maximum"].as_f64().is_some_and(|m| n > m))
    {
        return Err(format!("{} is out of range", place()));
    }
    if let Some(t) = v.as_str()
        && s["minLength"].as_u64().is_some_and(|m| (t.chars().count() as u64) < m)
    {
        return Err(format!("{} is too short", place()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn finds_the_answer_in_ordinary_replies() {
        assert_eq!(find("Sure:\n```json\n{\"a\": 1}\n```\nDone."), Some(json!({"a": 1})));
        assert_eq!(find("first {\"a\": 1} then {\"b\": [2]}"), Some(json!({"b": [2]})));
        assert_eq!(find("nothing { here"), None);
        assert_eq!(find("हिंदी {\"क\": \"ख\"}"), Some(json!({"क": "ख"})));
    }
    #[test]
    fn checks_what_the_schema_says() {
        let s = json!({"type": "object", "required": ["n"], "additionalProperties": false, "properties": {"n": {"type": "integer", "minimum": 1}, "k": {"$ref": "#/$defs/k"}}, "$defs": {"k": {"enum": ["a", "b"]}}});
        assert!(fit(None, "{\"n\": 2, \"k\": \"a\"}", &s).is_ok());
        for bad in
            ["{}", "{\"n\": 0}", "{\"n\": \"2\"}", "{\"n\": 2, \"k\": \"c\"}", "{\"n\": 2, \"x\": 1}", "[]"]
        {
            assert!(fit(None, bad, &s).is_err(), "{bad}");
        }
    }
}
