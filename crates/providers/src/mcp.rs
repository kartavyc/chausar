//! Tool results: back from MCP into the value Chausar's operation returned, and down to a size a
//! model can take.

use serde_json::{Value, json};

/// `structuredContent` if the server sent it, else the text, parsed when it is JSON.
pub fn unpack(result: &Value) -> Value {
    if let Some(v) = result.get("structuredContent").filter(|v| !v.is_null()) {
        return v.clone();
    }
    let blocks = result["content"].as_array().map(Vec::as_slice).unwrap_or_default();
    let text: Vec<&str> = blocks.iter().filter_map(|b| b["text"].as_str()).collect();
    if text.is_empty() {
        return if blocks.is_empty() { Value::Null } else { json!({ "content": blocks.len() }) };
    }
    let text = text.join("\n");
    match serde_json::from_str::<Value>(&text) {
        Ok(v) if v.is_object() || v.is_array() => v,
        _ => Value::String(text),
    }
}
/// Keep the start and the end of long output; that is where the meaning usually is.
pub fn cut(s: &str, limit: usize) -> String {
    if s.len() <= limit {
        return s.into();
    }
    let edge = |mut i: usize| {
        while !s.is_char_boundary(i) {
            i -= 1;
        }
        i
    };
    let (a, b) = (edge(limit / 2), edge(s.len() - limit / 2));
    format!("{}\n[... {} characters left out ...]\n{}", &s[..a], b - a, &s[b..])
}
