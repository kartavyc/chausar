//! Older Claude steps kept their prompt in a generic tool. A client must not
//! receive that text even if it never opens the report. Keep the part index.
use crate::types::Part;
use chausar_providers::helper::Report;
use serde_json::json;

pub(super) fn for_reader(parts: &mut [Part]) {
    for (index, part) in parts.iter_mut().enumerate() {
        let Part::Tool { call, name, title, summary, input, output, .. } = part else { continue };
        let legacy = name == "helper"
            && input.as_ref().is_some_and(|v| {
                v.get("prompt").is_some()
                    && (v.get("subagent_type").is_some() || v.get("description").is_some())
            });
        if !legacy && name != "provider_helper" {
            continue;
        }
        if legacy || output.is_some() || summary.is_some() || title != "Provider helper" {
            *call = format!("helper_{index}");
        }
        *name = "provider_helper".into();
        *title = "Provider helper".into();
        *summary = None;
        *output = None;
        *input =
            if legacy { None } else { input.as_ref().and_then(Report::saved).map(|report| json!(report)) };
    }
}
