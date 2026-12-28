//! Gemini Interactions API, without storing anything at Google (`store: false`).

use super::wire::*;
use crate::prices::{Seller, Tokens};
use crate::runtime::{Capabilities, Effort, ModelInfo};
use chausar_kernel::Secret;
use reqwest::header::{HeaderMap, HeaderValue};
use serde_json::{Value, json};

pub struct Gemini;

impl Wire for Gemini {
    fn seller(&self) -> Option<Seller> {
        Some(Seller::Google)
    }
    fn headers(&self, key: Option<&Secret>) -> HeaderMap {
        let mut h = HeaderMap::new();
        if let Some(Ok(mut v)) = key.map(|k| HeaderValue::from_str(k.expose())) {
            v.set_sensitive(true);
            h.insert("x-goog-api-key", v);
        }
        h
    }
    fn path(&self) -> &'static str {
        "/v1beta/interactions?alt=sse"
    }
    fn past(&self, from_agent: bool, text: &str) -> Value {
        let kind = if from_agent { "model_output" } else { "user_input" };
        json!({ "type": kind, "content": [{ "type": "text", "text": text }] })
    }
    fn user(&self, parts: &[Part]) -> Value {
        let content: Vec<Value> = parts
            .iter()
            .map(|p| match p {
                Part::Text(t) => json!({ "type": "text", "text": t }),
                Part::Image { mime, data } => json!({ "type": "image", "mime_type": mime, "data": data }),
                Part::Pdf { data, .. } => {
                    json!({ "type": "document", "mime_type": "application/pdf", "data": data })
                }
            })
            .collect();
        json!({ "type": "user_input", "content": content })
    }
    fn voice(&self, data: &str) -> Option<Value> {
        Some(json!({"type":"audio","mime_type":"audio/wav","data":data}))
    }
    fn results(&self, done: &[Done]) -> Vec<Value> {
        done.iter()
            .map(|d| {
                json!({
                    "type": "function_result", "call_id": d.id, "name": d.name,
                    "result": [{ "type": "text", "text": d.text }]
                })
            })
            .collect()
    }
    fn body(&self, a: &Ask) -> Value {
        let mut b = json!({ "model": a.model, "input": a.talk, "stream": true, "store": false });
        if !a.system.is_empty() {
            b["system_instruction"] = a.system.as_str().into();
        }
        if !a.tools.is_empty() {
            b["tools"] = a
                .tools
                .iter()
                .map(|t| json!({ "type": "function", "name": t.name, "description": t.description, "parameters": t.schema }))
                .collect();
            if !a.may_call {
                b["generation_config"]["tool_choice"] = "none".into();
            }
        }
        if a.info.as_ref().is_some_and(|i| i.capabilities.reasoning) {
            if a.has(Extra::Summary) {
                b["generation_config"]["thinking_summaries"] = "auto".into();
            }
            if let Some(e) = a.effort.filter(|_| a.has(Extra::Effort)) {
                let name = match e {
                    Effort::Minimal | Effort::Low => "low",
                    Effort::Medium => "medium",
                    Effort::High | Effort::Max => "high",
                };
                b["generation_config"]["thinking_level"] = name.into();
            }
        }
        if let Some(f) = a.format.as_ref().filter(|_| a.has(Extra::Format)) {
            b["response_format"] = json!({ "type": "text", "mime_type": "application/json", "schema": f });
        }
        b
    }
    fn reader(&self) -> Box<dyn Reader> {
        Box::new(Read::default())
    }
    fn models_path(&self, after: Option<&Value>) -> Option<String> {
        match after {
            None => Some("/v1beta/models?pageSize=1000".into()),
            Some(p) => {
                Some(format!("/v1beta/models?pageSize=1000&pageToken={}", p["nextPageToken"].as_str()?))
            }
        }
    }
    fn models(&self, page: &Value) -> Vec<ModelInfo> {
        let not_chat = [
            "embedding",
            "image",
            "tts",
            "live",
            "audio",
            "veo",
            "lyria",
            "imagen",
            "aqa",
            "transcribe",
            "robotics",
            "omni",
            "banana",
        ];
        let list = page["models"].as_array().into_iter().flatten();
        list.filter_map(|m| {
            let id = m["name"].as_str()?.trim_start_matches("models/").to_string();
            let methods = m["supportedGenerationMethods"].as_array();
            let chats =
                methods.is_none_or(|a| a.iter().any(|x| x == "generateContent" || x == "createInteraction"));
            if !chats || not_chat.iter().any(|n| id.contains(n)) {
                return None;
            }
            // Older Gemini catalogues omit modalities. Limit that fallback to known chat models.
            let audio = match m.get("inputModalities") {
                Some(types) => {
                    types.as_array().is_some_and(|a| a.iter().any(|x| x == "AUDIO" || x == "audio"))
                }
                None => matches!(
                    id.as_str(),
                    "gemini-2.0-flash"
                        | "gemini-2.5-flash"
                        | "gemini-2.5-flash-lite"
                        | "gemini-2.5-pro"
                        | "gemini-3-flash-preview"
                        | "gemini-3.1-pro-preview"
                ),
            };
            let thinks = m["thinking"] == true;
            Some(ModelInfo {
                name: m["displayName"].as_str().unwrap_or(&id).into(),
                description: m["description"].as_str().map(Into::into),
                id,
                context_window: m["inputTokenLimit"].as_u64(),
                max_output: m["outputTokenLimit"].as_u64(),
                efforts: if thinks { vec![Effort::Low, Effort::Medium, Effort::High] } else { vec![] },
                hosted: None,
                is_default: false,
                capabilities: Capabilities {
                    tools: true,
                    images: true,
                    audio,
                    files: true,
                    reasoning: thinks,
                    steer: true,
                    structured: true,
                    ..Capabilities::default()
                },
            })
        })
        .collect()
    }
}

#[derive(Default)]
struct Read {
    steps: Vec<(u64, Value, String)>,
    reply: Reply,
    finished: bool,
}
impl Reader for Read {
    fn on(&mut self, d: &Value) -> Result<Vec<Piece>, Complaint> {
        let at = d["index"].as_u64().unwrap_or(0);
        match d["event_type"].as_str().unwrap_or_default() {
            "step.start" => self.steps.push((at, d["step"].clone(), String::new())),
            "step.delta" => {
                let Some((_, step, raw)) = self.steps.iter_mut().find(|s| s.0 == at) else {
                    return Ok(vec![]);
                };
                let x = &d["delta"];
                // A signature can come alone or together with other content.
                if let Some(s) = x["signature"].as_str() {
                    step["signature"] = s.into();
                }
                match x["type"].as_str().unwrap_or_default() {
                    "text" => {
                        let text = x["text"].as_str().unwrap_or_default().to_string();
                        add_text(step, "content", &text);
                        push(&mut self.reply.texts, at as usize, &text);
                        return Ok(vec![Piece::Text { part: at as usize, text }]);
                    }
                    "thought_summary" => {
                        let text = x["content"]["text"].as_str().unwrap_or_default().to_string();
                        add_text(step, "summary", &text);
                        return Ok(vec![Piece::Thinking { text }]);
                    }
                    "arguments_delta" => *raw += x["arguments"].as_str().unwrap_or_default(),
                    _ => {}
                }
            }
            "step.stop" => {
                if let Some((_, step, raw)) = self.steps.iter_mut().find(|s| s.0 == at)
                    && step["type"] == "function_call"
                {
                    // Short arguments can arrive whole with the start of the step.
                    let whole = step["arguments"].as_object().is_some_and(|o| !o.is_empty());
                    let args =
                        if raw.is_empty() && whole { Ok(step["arguments"].clone()) } else { args(raw) };
                    step["arguments"] = args.clone().unwrap_or_else(|bad| json!({ "INVALID_JSON": bad }));
                    let s = |k: &str| step[k].as_str().unwrap_or_default().to_string();
                    self.reply.calls.push(Call { id: s("id"), name: s("name"), args });
                }
            }
            "interaction.completed" => {
                let i = &d["interaction"];
                let n = |k: &str| i["usage"][k].as_u64().unwrap_or(0);
                let cached = n("total_cached_tokens");
                self.reply.tokens = Tokens {
                    fresh: (n("total_input_tokens") + n("total_tool_use_tokens")).saturating_sub(cached),
                    cached,
                    written: 0,
                    output: n("total_output_tokens") + n("total_thought_tokens"),
                };
                self.reply.model = i["model"].as_str().map(Into::into);
                self.reply.other_tier = !matches!(i["service_tier"].as_str(), None | Some("standard"));
                match i["status"].as_str() {
                    Some("failed" | "cancelled") => return Err(complaint(i)),
                    Some("incomplete") => self.reply.stop = Stop::Cut,
                    _ => {}
                }
                self.finished = true;
            }
            "error" => return Err(complaint(d)),
            _ => {}
        }
        Ok(vec![])
    }
    fn finish(&mut self) -> Option<Reply> {
        if !self.finished {
            return None;
        }
        let mut r = std::mem::take(&mut self.reply);
        r.native = self.steps.drain(..).map(|s| s.1).collect();
        Some(r)
    }
}
/// Add to the last text in a list of content, so the step reads as if it had come in one piece.
fn add_text(step: &mut Value, key: &str, more: &str) {
    if !step[key].is_array() {
        step[key] = json!([]);
    }
    let Some(list) = step[key].as_array_mut() else { return };
    match list.last_mut().filter(|l| l["type"] == "text") {
        Some(l) => l["text"] = format!("{}{more}", l["text"].as_str().unwrap_or_default()).into(),
        None => list.push(json!({ "type": "text", "text": more })),
    }
}
