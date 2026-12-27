//! JSON Schema to TypeScript, so `JsonSchema` is the only derive a contract type needs.

use serde_json::{Map, Value};
use std::collections::BTreeMap;

pub struct Contracts {
    generator: schemars::SchemaGenerator,
}
impl Default for Contracts {
    fn default() -> Self {
        Self { generator: schemars::generate::SchemaSettings::draft2020_12().into_generator() }
    }
}
impl Contracts {
    pub fn add<T: schemars::JsonSchema>(&mut self) -> Value {
        self.generator.subschema_for::<T>().to_value()
    }
    pub fn definitions(&mut self) -> BTreeMap<String, Value> {
        self.generator.definitions().iter().map(|(k, v)| (k.clone(), v.clone())).collect()
    }
}

/// A standalone schema with its definitions inlined under `$defs`, as tools need.
pub fn standalone<T: schemars::JsonSchema>() -> Value {
    let mut v = schemars::generate::SchemaSettings::draft2020_12()
        .with(|s| s.meta_schema = None)
        .into_generator()
        .into_root_schema_for::<T>()
        .to_value();
    if let Some(o) = v.as_object_mut() {
        o.remove("title");
        if !o.contains_key("type")
            && !o.contains_key("$ref")
            && !o.contains_key("oneOf")
            && !o.contains_key("anyOf")
        {
            o.insert("type".into(), "object".into());
        }
        // MCP clients reject object schemas without `properties`.
        if o.get("type") == Some(&Value::from("object")) && !o.contains_key("properties") {
            o.insert("properties".into(), Value::Object(Map::new()));
        }
        if o.get("type") == Some(&Value::from("null")) {
            o.insert("type".into(), "object".into());
            o.insert("properties".into(), Value::Object(Map::new()));
        }
    }
    v
}

fn key(k: &str) -> String {
    let plain = !k.is_empty()
        && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$')
        && !k.starts_with(|c: char| c.is_ascii_digit());
    if plain { k.into() } else { format!("{k:?}") }
}
fn doc(v: &Value, pad: &str) -> String {
    match v.get("description").and_then(Value::as_str) {
        Some(d) if !d.is_empty() => format!("{pad}/** {} */\n", d.replace("*/", "* /").replace('\n', " ")),
        _ => String::new(),
    }
}

pub fn ts_type(v: &Value, pad: &str) -> String {
    let Some(o) = v.as_object() else { return "unknown".into() };
    if let Some(r) = o.get("$ref").and_then(Value::as_str) {
        return ident(r.rsplit('/').next().unwrap_or("unknown"));
    }
    if let Some(c) = o.get("const") {
        return c.to_string();
    }
    if let Some(e) = o.get("enum").and_then(Value::as_array) {
        return e.iter().map(Value::to_string).collect::<Vec<_>>().join(" | ");
    }
    for k in ["oneOf", "anyOf"] {
        if let Some(list) = o.get(k).and_then(Value::as_array) {
            let mut parts: Vec<String> = list.iter().map(|x| ts_type(x, pad)).collect();
            parts.dedup();
            let union = parts.join(" | ");
            // serde's internally tagged enums keep shared fields beside the union.
            return if o.contains_key("properties") {
                format!("({union}) & {}", object(o, pad))
            } else {
                union
            };
        }
    }
    if let Some(list) = o.get("allOf").and_then(Value::as_array) {
        return list.iter().map(|x| format!("({})", ts_type(x, pad))).collect::<Vec<_>>().join(" & ");
    }
    let one = |t: &str| -> String {
        match t {
            "string" => "string".into(),
            "integer" | "number" => "number".into(),
            "boolean" => "boolean".into(),
            "null" => "null".into(),
            "array" => {
                if let Some(p) = o.get("prefixItems").and_then(Value::as_array) {
                    return format!("[{}]", p.iter().map(|x| ts_type(x, pad)).collect::<Vec<_>>().join(", "));
                }
                let inner = o.get("items").map_or("unknown".into(), |i| ts_type(i, pad));
                if inner.contains('|') || inner.contains('&') {
                    format!("({inner})[]")
                } else {
                    format!("{inner}[]")
                }
            }
            "object" => object(o, pad),
            _ => "unknown".into(),
        }
    };
    match o.get("type") {
        Some(Value::String(t)) => one(t),
        Some(Value::Array(ts)) => {
            ts.iter().filter_map(Value::as_str).map(one).collect::<Vec<_>>().join(" | ")
        }
        _ if o.contains_key("properties") => object(o, pad),
        _ => "unknown".into(),
    }
}
fn object(o: &Map<String, Value>, pad: &str) -> String {
    let inner = format!("{pad}  ");
    let Some(props) = o.get("properties").and_then(Value::as_object).filter(|p| !p.is_empty()) else {
        return match o.get("additionalProperties") {
            Some(Value::Object(a)) => format!("Record<string, {}>", ts_type(&Value::Object(a.clone()), pad)),
            _ => "Record<string, unknown>".into(),
        };
    };
    let required: Vec<&str> = o
        .get("required")
        .and_then(Value::as_array)
        .map(|r| r.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let mut out = String::from("{\n");
    for (k, v) in props {
        let opt = if required.contains(&k.as_str()) { "" } else { "?" };
        out += &format!("{}{inner}{}{opt}: {};\n", doc(v, &inner), key(k), ts_type(v, &inner));
    }
    out + pad + "}"
}
/// The contracts use these of TypeScript's own names. An engine type called the same would hide them
/// in the whole file, so it goes by another name there.
const TAKEN: &[&str] = &["Array", "Promise", "Record"];
pub fn ident(name: &str) -> String {
    let n: String =
        name.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' }).collect();
    if TAKEN.contains(&n.as_str()) { format!("{n}Type") } else { n }
}
pub fn ts_definitions(defs: &BTreeMap<String, Value>) -> String {
    defs.iter()
        .map(|(n, v)| format!("{}export type {} = {};\n\n", doc(v, ""), ident(n), ts_type(v, "")))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_engine_type_never_hides_one_of_typescripts_own() {
        let map = serde_json::json!({"type": "object", "additionalProperties": {"$ref": "#/$defs/Record"}});
        let defs = [("Record".to_string(), serde_json::json!({"type": "string"})), ("Held".to_string(), map)];
        let ts = ts_definitions(&defs.into_iter().collect());
        assert!(ts.contains("export type RecordType = string;"), "{ts}");
        assert!(ts.contains("Record<string, RecordType>"), "{ts}");
    }
}
