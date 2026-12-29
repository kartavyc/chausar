//! What a program says it can do, and the models and thinking levels it offers.

use crate::runtime::{Capabilities, Effort, ModelInfo};
use serde_json::Value;

/// An option by what it is for.
pub fn option<'a>(options: &'a Value, category: &str) -> Option<&'a Value> {
    options.as_array()?.iter().find(|o| o["category"] == category && o["options"].is_array())
}
/// The values of an option, which may come in groups.
fn values(o: &Value) -> Vec<&Value> {
    let all = o["options"].as_array().into_iter().flatten();
    all.flat_map(|v| v["options"].as_array().map_or_else(|| vec![v], |g| g.iter().collect())).collect()
}
pub fn level(o: &Value, effort: Effort) -> Option<String> {
    let names: &[&str] = match effort {
        Effort::Minimal => &["minimal", "none", "off", "low"],
        Effort::Low => &["low", "minimal"],
        Effort::Medium => &["medium", "default"],
        Effort::High => &["high"],
        Effort::Max => &["max", "xhigh", "high"],
    };
    let given = values(o);
    names.iter().find(|n| given.iter().any(|v| v["value"] == **n)).map(|n| n.to_string())
}
/// A way of working in which a program only looks, or asks before every change, if it has one.
/// Returns the option that sets it, when it is an option, and the value.
pub fn quiet(about: &Value) -> Option<(Option<String>, String)> {
    // Ids can be addresses, such as `https://.../session-modes#plan`.
    let calm = |id: &str| {
        let last = id.rsplit(['#', '/']).next().unwrap_or(id).to_ascii_lowercase().replace(['_', ' '], "-");
        ["plan", "read-only", "readonly", "ask"].iter().position(|m| *m == last)
    };
    let best = |ids: Vec<&Value>, key: &str| {
        let all = ids.into_iter().filter_map(|v| v[key].as_str());
        all.filter_map(|id| Some((calm(id)?, id.to_string()))).min().map(|(_, id)| id)
    };
    if let Some(o) = option(&about["configOptions"], "mode")
        && let Some(id) = best(values(o), "value")
    {
        return Some((o["id"].as_str().map(Into::into), id));
    }
    let modes = about["modes"]["availableModes"].as_array()?;
    best(modes.iter().collect(), "id").map(|id| (None, id))
}
/// How a session it kept is opened again, if it can be. `session/load` repeats the past first.
pub fn reopening(hello: &Value) -> Option<&'static str> {
    let can = &hello["agentCapabilities"];
    if can["sessionCapabilities"]["resume"].is_object() {
        return Some("session/resume");
    }
    (can["loadSession"] == true).then_some("session/load")
}
pub fn deletes(hello: &Value) -> bool {
    hello["agentCapabilities"]["sessionCapabilities"]["delete"].is_object()
}
pub fn can(hello: &Value) -> Capabilities {
    let c = &hello["agentCapabilities"];
    Capabilities {
        tools: c["mcpCapabilities"]["http"] == true,
        images: c["promptCapabilities"]["image"] == true,
        files: true,
        audio: c["promptCapabilities"]["audio"] == true,
        reasoning: true,
        steer: false,
        sessions: c["loadSession"] == true || c["sessionCapabilities"]["resume"].is_object(),
        compact: false,
        structured: false,
        executes: true,
    }
}
pub fn models(about: &Value, hello: &Value) -> Vec<ModelInfo> {
    let capabilities = can(hello);
    // A session's thinking choices belong to the currently selected model.
    let mut efforts = vec![];
    if let Some(levels) = option(&about["configOptions"], "thought_level") {
        let levels = values(levels);
        for (name, effort) in [
            ("minimal", Effort::Minimal),
            ("low", Effort::Low),
            ("medium", Effort::Medium),
            ("high", Effort::High),
            ("xhigh", Effort::Max),
            ("max", Effort::Max),
        ] {
            if levels.iter().any(|v| v["value"] == name) && !efforts.contains(&effort) {
                efforts.push(effort);
            }
        }
    }
    let model = |id: &str, item: &Value, is_default: bool, only: bool| ModelInfo {
        id: id.into(),
        name: item["name"].as_str().filter(|s| !s.trim().is_empty()).unwrap_or(id).into(),
        description: item["description"].as_str().map(Into::into),
        context_window: item["contextWindow"].as_u64().filter(|v| *v > 0),
        max_output: item["maxOutputTokens"].as_u64().filter(|v| *v > 0),
        efforts: if is_default { efforts.clone() } else { vec![] },
        hosted: None,
        is_default,
        // The handshake describes the program as a whole. With a choice of
        // models it cannot by itself establish which ones accept recordings.
        capabilities: Capabilities {
            images: capabilities.images
                && item
                    .get("inputModalities")
                    .is_none_or(|types| types.as_array().is_some_and(|a| a.iter().any(|x| x == "image"))),
            audio: capabilities.audio
                && crate::VoiceAttachment::named_model(id)
                && item
                    .get("inputModalities")
                    .map_or(only, |types| types.as_array().is_some_and(|a| a.iter().any(|x| x == "audio"))),
            ..capabilities.clone()
        },
    };
    if let Some(o) = option(&about["configOptions"], "model") {
        let all = values(o);
        return all
            .iter()
            .map(|v| {
                model(
                    v["value"].as_str().unwrap_or_default(),
                    v,
                    v["value"] == o["currentValue"],
                    all.len() == 1,
                )
            })
            .collect();
    }
    // How it was done before session options existed.
    let m = &about["models"];
    let Some(all) = m["availableModels"].as_array() else { return vec![] };
    all.iter()
        .map(|v| {
            model(
                v["modelId"].as_str().unwrap_or_default(),
                v,
                v["modelId"] == m["currentModelId"],
                all.len() == 1,
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_current_model_inherits_thinking_choices_and_explicit_input_limits_win() {
        let hello = json!({"agentCapabilities":{"promptCapabilities":{"image": true}}});
        let choices = json!({"configOptions":[
            {"category":"model","currentValue":"text","options":[
                {"value":"text","inputModalities":["text"],"contextWindow":10000,"maxOutputTokens":1200},
                {"value":"camera","inputModalities":["image","text"],"contextWindow":0}]},
            {"category":"thought_level","options":[{"value":"low"},{"group":"more","options":[
                {"value":"xhigh"},{"value":"max"},{"value":"unknown"}]}]}
        ]});
        let models = models(&choices, &hello);
        assert_eq!(models[0].efforts, [Effort::Low, Effort::Max]);
        assert!(!models[0].capabilities.images);
        assert_eq!((models[0].context_window, models[0].max_output), (Some(10000), Some(1200)));
        assert!(models[1].efforts.is_empty());
        assert!(models[1].capabilities.images);
        assert_eq!(models[1].context_window, None);
    }
}
