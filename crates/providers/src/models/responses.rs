//! OpenAI Responses API, without storing anything at OpenAI (`store: false`).

use super::wire::*;
use crate::prices::{Seller, Tokens};
use crate::runtime::{Capabilities, Effort, ModelInfo};
use chausar_kernel::Secret;
use reqwest::header::{AUTHORIZATION, HeaderMap, HeaderValue};
use serde_json::{Value, json};

pub struct Responses;

pub fn bearer(key: Option<&Secret>) -> HeaderMap {
    let mut h = HeaderMap::new();
    if let Some(Ok(mut v)) = key.map(|k| HeaderValue::from_str(&format!("Bearer {}", k.expose()))) {
        v.set_sensitive(true);
        h.insert(AUTHORIZATION, v);
    }
    h
}
/// The name for an effort. `top` is off once a model has turned down its highest name.
pub fn effort(e: Effort, top: bool) -> &'static str {
    match e {
        Effort::Minimal | Effort::Low => "low",
        Effort::Medium => "medium",
        Effort::Max if top => "xhigh",
        Effort::High | Effort::Max => "high",
    }
}
/// The API lists models without saying what they can do, so this goes by family. A wrong guess is
/// corrected when the request is turned down.
fn reasons(model: &str) -> bool {
    let m = model.rsplit('/').next().unwrap_or(model);
    ["gpt-5", "gpt-6", "o1", "o3", "o4"].iter().any(|p| m.starts_with(p)) && !m.contains("chat")
}

impl Wire for Responses {
    fn seller(&self) -> Option<Seller> {
        Some(Seller::OpenAi)
    }
    fn headers(&self, key: Option<&Secret>) -> HeaderMap {
        bearer(key)
    }
    fn path(&self) -> &'static str {
        "/responses"
    }
    fn past(&self, from_agent: bool, text: &str) -> Value {
        let (role, kind) = if from_agent { ("assistant", "output_text") } else { ("user", "input_text") };
        json!({ "type": "message", "role": role, "content": [{ "type": kind, "text": text }] })
    }
    fn user(&self, parts: &[Part]) -> Value {
        let content: Vec<Value> = parts
            .iter()
            .map(|p| match p {
                Part::Text(t) => json!({ "type": "input_text", "text": t }),
                Part::Image { mime, data } => {
                    json!({ "type": "input_image", "image_url": format!("data:{mime};base64,{data}") })
                }
                Part::Pdf { name, data } => json!({
                    "type": "input_file", "filename": name,
                    "file_data": format!("data:application/pdf;base64,{data}")
                }),
            })
            .collect();
        json!({ "type": "message", "role": "user", "content": content })
    }
    fn results(&self, done: &[Done]) -> Vec<Value> {
        done.iter()
            .map(|d| json!({ "type": "function_call_output", "call_id": d.id, "output": d.text }))
            .collect()
    }
    fn body(&self, a: &Ask) -> Value {
        // As the first message rather than `instructions`: that is what the prompt cache can reuse.
        let mut input = vec![];
        if !a.system.is_empty() {
            input.push(json!({
                "type": "message", "role": "developer",
                "content": [{ "type": "input_text", "text": a.system }]
            }));
        }
        input.extend(a.talk.iter().cloned());
        let mut b = json!({ "model": a.model, "input": input, "stream": true, "store": false });
        if let Some(limit) = a.review_output_limit {
            b["max_output_tokens"] = limit.into();
            b["service_tier"] = "default".into();
        }
        if !a.tools.is_empty() {
            b["tools"] = a
                .tools
                .iter()
                .map(|t| {
                    json!({
                        "type": "function", "name": t.name, "description": t.description,
                        "parameters": t.schema, "strict": false
                    })
                })
                .collect();
            b["parallel_tool_calls"] = true.into();
            if !a.may_call {
                b["tool_choice"] = "none".into();
            }
        }
        if reasons(&a.model) {
            b["include"] = json!(["reasoning.encrypted_content"]);
            if let Some(e) = a.effort.filter(|_| a.has(Extra::Effort)) {
                b["reasoning"]["effort"] = effort(e, a.has(Extra::TopEffort)).into();
            }
            if a.has(Extra::Summary) {
                b["reasoning"]["summary"] = "auto".into();
            }
        }
        if let Some(f) = a.format.as_ref().filter(|_| a.has(Extra::Format)) {
            b["text"]["format"] =
                json!({ "type": "json_schema", "name": "answer", "strict": true, "schema": f });
        }
        b
    }
    fn reader(&self) -> Box<dyn Reader> {
        Box::new(Read::default())
    }
    fn models_path(&self, after: Option<&Value>) -> Option<String> {
        after.is_none().then(|| "/models".into())
    }
    fn models(&self, page: &Value) -> Vec<ModelInfo> {
        let not_chat = [
            "embedding",
            "whisper",
            "tts",
            "dall-e",
            "image",
            "moderation",
            "realtime",
            "audio",
            "transcribe",
            "sora",
            "babbage",
            "davinci",
            "instruct",
            "search",
        ];
        let mut all: Vec<&Value> = page["data"].as_array().into_iter().flatten().collect();
        all.sort_by_key(|m| std::cmp::Reverse(m["created"].as_i64().unwrap_or(0)));
        all.into_iter()
            .filter_map(|m| m["id"].as_str())
            .filter(|id| !not_chat.iter().any(|n| id.contains(n)))
            .map(|id| ModelInfo {
                id: id.into(),
                name: id.into(),
                description: None,
                context_window: None,
                max_output: None,
                efforts: if reasons(id) {
                    vec![Effort::Low, Effort::Medium, Effort::High, Effort::Max]
                } else {
                    vec![]
                },
                hosted: None,
                is_default: false,
                capabilities: Capabilities {
                    tools: true,
                    images: true,
                    files: true,
                    reasoning: reasons(id),
                    steer: true,
                    structured: true,
                    ..Capabilities::default()
                },
            })
            .collect()
    }
}

#[derive(Default)]
struct Read {
    reply: Reply,
    finished: bool,
}
impl Reader for Read {
    fn on(&mut self, d: &Value) -> Result<Vec<Piece>, Complaint> {
        let part = d["output_index"].as_u64().unwrap_or(0) as usize;
        let text = d["delta"].as_str().unwrap_or_default().to_string();
        match d["type"].as_str().unwrap_or_default() {
            "response.output_text.delta" => {
                push(&mut self.reply.texts, part, &text);
                return Ok(vec![Piece::Text { part, text }]);
            }
            "response.reasoning_summary_text.delta" => return Ok(vec![Piece::Thinking { text }]),
            "response.reasoning_summary_part.done" => {
                return Ok(vec![Piece::Thinking { text: "\n\n".into() }]);
            }
            "response.output_item.done" => {
                let i = &d["item"];
                if i["type"] == "function_call" {
                    let s = |k: &str| i[k].as_str().unwrap_or_default().to_string();
                    self.reply.calls.push(Call {
                        id: s("call_id"),
                        name: s("name"),
                        args: args(&s("arguments")),
                    });
                }
                if i["type"] == "message"
                    && i["content"].as_array().is_some_and(|c| c.iter().any(|c| c["type"] == "refusal"))
                {
                    self.reply.stop = Stop::Refused;
                }
                self.reply.native.push(i.clone());
            }
            "response.completed" | "response.incomplete" => {
                let r = &d["response"];
                let u = &r["usage"];
                let n = |v: &Value| v.as_u64().unwrap_or(0);
                let (cached, written) = (
                    n(&u["input_tokens_details"]["cached_tokens"]),
                    n(&u["input_tokens_details"]["cache_write_tokens"]),
                );
                self.reply.tokens = Tokens {
                    fresh: n(&u["input_tokens"]).saturating_sub(cached + written),
                    cached,
                    written,
                    output: n(&u["output_tokens"]),
                };
                self.reply.model = r["model"].as_str().map(Into::into);
                self.reply.other_tier =
                    !matches!(r["service_tier"].as_str(), None | Some("default" | "standard" | "auto"));
                match r["incomplete_details"]["reason"].as_str() {
                    Some("content_filter") => self.reply.stop = Stop::Refused,
                    Some(_) => self.reply.stop = Stop::Cut,
                    None => {}
                }
                self.finished = true;
            }
            "response.failed" => return Err(complaint(&d["response"])),
            "error" => return Err(complaint(d)),
            _ => {}
        }
        Ok(vec![])
    }
    fn finish(&mut self) -> Option<Reply> {
        self.finished.then(|| std::mem::take(&mut self.reply))
    }
}
