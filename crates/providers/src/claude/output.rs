//! A structured turn has exactly one answer, from its matched terminal result.
//! Keep the session and usage on a shape miss. The workflow owns correction,
//! including its limit and the final validation error, not the provider retry loop.

use crate::schema;
use serde_json::Value;

pub(super) fn answer(result: &Value, schema: &Value) -> (String, Option<Value>) {
    let data = if result["subtype"] != "success" || result["is_error"] != false {
        None
    } else if let Some(value) = result.get("structured_output") {
        // An invalid native answer (including null) is authoritative. Never substitute
        // a plausible example extracted from prose alongside it.
        Some(value.clone())
    } else {
        // Older versions can put the answer in result. Accept one complete value,
        // optionally fenced, never a substring of a broken or ambiguous response.
        result["result"].as_str().and_then(legacy)
    };
    let data = data.filter(|v| schema::check(v, schema).is_ok());
    (data.as_ref().map(Value::to_string).unwrap_or_default(), data)
}

fn legacy(text: &str) -> Option<Value> {
    let text = text.trim();
    let body = if let Some(fenced) = text.strip_prefix("```") {
        let (language, body) = fenced.split_once('\n')?;
        if !language.trim().is_empty() && !language.trim().eq_ignore_ascii_case("json") {
            return None;
        }
        body.strip_suffix("```")?
    } else {
        text
    };
    serde_json::from_str(body).ok()
}
