//! Anthropic Messages API, version 2026-10-21.

use super::wire::*;
use crate::manage::prompt_cache::CacheMode;
use crate::prices::{Seller, Tokens};
use crate::runtime::{Capabilities, Effort, ModelInfo};
use chausar_kernel::Secret;
use reqwest::header::{HeaderMap, HeaderValue};
use serde_json::{Map, Value, json};

pub enum Anthropic {
    Native,
    /// The owner provides the full API root, including any version prefix.
    Custom,
}
const VERSION: &str = "2026-10-21";
/// Room to answer. Streaming, so a high ceiling costs nothing unless it is used.
const ROOM: u64 = 64_000;

impl Wire for Anthropic {
    fn seller(&self) -> Option<Seller> {
        Some(Seller::Anthropic)
    }
    fn headers(&self, key: Option<&Secret>) -> HeaderMap {
        let mut h = HeaderMap::new();
        h.insert("anthropic-version", HeaderValue::from_static(VERSION));
        if let Some(Ok(mut v)) = key.map(|k| HeaderValue::from_str(k.expose())) {
            v.set_sensitive(true);
            h.insert("x-api-key", v);
        }
        h
    }
    fn path(&self) -> &'static str {
        match self {
            Self::Native => "/v1/messages",
            Self::Custom => "/messages",
        }
    }
    fn past(&self, from_agent: bool, text: &str) -> Value {
        json!({ "role": if from_agent { "assistant" } else { "user" }, "content": [{ "type": "text", "text": text }] })
    }
    fn user(&self, parts: &[Part]) -> Value {
        let source = |mime: &str, data: &str| json!({ "type": "base64", "media_type": mime, "data": data });
        let content: Vec<Value> = parts
            .iter()
            .map(|p| match p {
                Part::Text(t) => json!({ "type": "text", "text": t }),
                Part::Image { mime, data } => json!({ "type": "image", "source": source(mime, data) }),
                Part::Pdf { name, data } => {
                    json!({ "type": "document", "title": name, "source": source("application/pdf", data) })
                }
            })
            .collect();
        json!({ "role": "user", "content": content })
    }
    /// All results of one round go in one message, or the model stops calling tools in parallel.
    fn results(&self, done: &[Done]) -> Vec<Value> {
        let content: Vec<Value> = done
            .iter()
            .map(|d| json!({ "type": "tool_result", "tool_use_id": d.id, "content": d.text, "is_error": !d.ok }))
            .collect();
        vec![json!({ "role": "user", "content": content })]
    }
    fn body(&self, a: &Ask) -> Value {
        let caps = a.info.as_ref();
        let room = caps.and_then(|i| i.max_output).map_or(ROOM / 2, |m| m.min(ROOM));
        let mut b = json!({
            "model": a.model,
            "max_tokens": room,
            "stream": true,
            "messages": a.talk,
        });
        if !a.system.is_empty() {
            b["system"] = json!([{ "type": "text", "text": a.system }]);
        }
        let cache = match a.cache {
            CacheMode::Default => Some(json!({ "type": "ephemeral" })),
            CacheMode::OneHour => Some(json!({ "type": "ephemeral", "ttl": "1h" })),
            CacheMode::NoRequest => None,
        };
        if let Some(cache) = cache {
            if !a.system.is_empty() {
                b["system"][0]["cache_control"] = cache.clone();
            }
            b["cache_control"] = cache;
        }
        if !a.tools.is_empty() {
            b["tools"] = a
                .tools
                .iter()
                .map(|t| {
                    let mut v =
                        json!({ "name": t.name, "description": t.description, "input_schema": t.schema });
                    if a.official {
                        v["eager_input_streaming"] = true.into();
                    }
                    v
                })
                .collect();
            if !a.may_call {
                b["tool_choice"] = json!({ "type": "none" });
            }
        }
        if a.has(Extra::Summary) && caps.is_some_and(|i| i.capabilities.reasoning) {
            b["thinking"] = json!({ "type": "adaptive", "display": "summarized" });
        }
        let mut out = Map::new();
        if let (Some(e), true) = (a.effort, a.has(Extra::Effort))
            && let Some(near) = caps.and_then(|i| nearest(&i.efforts, e))
        {
            let name = match near {
                Effort::Minimal | Effort::Low => "low",
                Effort::Medium => "medium",
                Effort::High => "high",
                Effort::Max => "max",
            };
            out.insert("effort".into(), name.into());
        }
        if let Some(f) = a.format.as_ref().filter(|_| a.has(Extra::Format)) {
            out.insert("format".into(), json!({ "type": "json_schema", "schema": plain(f) }));
        }
        if !out.is_empty() {
            b["output_config"] = Value::Object(out);
        }
        b
    }
    fn reader(&self) -> Box<dyn Reader> {
        Box::new(Read::default())
    }
    fn models_path(&self, after: Option<&Value>) -> Option<String> {
        match after {
            None => Some("/v1/models?limit=1000".into()),
            Some(p) if p["has_more"] == true => {
                Some(format!("/v1/models?limit=1000&after_id={}", p["last_id"].as_str()?))
            }
            Some(_) => None,
        }
    }
    fn models(&self, page: &Value) -> Vec<ModelInfo> {
        let list = page["data"].as_array().into_iter().flatten();
        list.filter_map(|m| {
            let id = m["id"].as_str()?.to_string();
            let can = |v: &Value| v["supported"] == true;
            let c = &m["capabilities"];
            let efforts = if can(&c["effort"]) {
                [
                    ("low", Effort::Low),
                    ("medium", Effort::Medium),
                    ("high", Effort::High),
                    ("max", Effort::Max),
                ]
                .into_iter()
                .filter(|(n, _)| can(&c["effort"][n]))
                .map(|(_, e)| e)
                .collect()
            } else {
                vec![]
            };
            Some(ModelInfo {
                name: m["display_name"].as_str().unwrap_or(&id).into(),
                id,
                description: None,
                context_window: m["max_input_tokens"].as_u64(),
                max_output: m["max_tokens"].as_u64(),
                efforts,
                hosted: None,
                is_default: false,
                capabilities: Capabilities {
                    tools: true,
                    images: can(&c["image_input"]),
                    files: true,
                    reasoning: can(&c["thinking"]["types"]["adaptive"]),
                    steer: true,
                    structured: can(&c["structured_outputs"]),
                    ..Capabilities::default()
                },
            })
        })
        .collect()
    }
}

pub fn nearest(have: &[Effort], want: Effort) -> Option<Effort> {
    have.iter().copied().min_by_key(|e| ((*e as i32 - want as i32).abs(), *e as i32))
}
/// Limits this API rejects in a schema. The answer is checked against the real schema anyway.
fn plain(s: &Value) -> Value {
    match s {
        Value::Object(o) => {
            let names = o.get("properties").is_none();
            let drop = ["minimum", "maximum", "multipleOf", "minItems", "maxItems", "pattern"];
            let keep = o.iter().filter(|(k, v)| !(drop.contains(&k.as_str()) && (!names || !v.is_object())));
            Value::Object(keep.map(|(k, v)| (k.clone(), plain(v))).collect())
        }
        Value::Array(a) => a.iter().map(plain).collect(),
        v => v.clone(),
    }
}

#[derive(Default)]
struct Read {
    blocks: Vec<(u64, Value, String)>,
    reply: Reply,
    finished: bool,
}
impl Read {
    fn usage(&mut self, u: &Value) {
        let n = |k: &str, old: u64| u[k].as_u64().unwrap_or(old);
        let t = self.reply.tokens;
        self.reply.tokens = Tokens {
            fresh: n("input_tokens", t.fresh),
            cached: n("cache_read_input_tokens", t.cached),
            written: n("cache_creation_input_tokens", t.written),
            output: n("output_tokens", t.output),
        };
    }
}
impl Reader for Read {
    fn on(&mut self, d: &Value) -> Result<Vec<Piece>, Complaint> {
        let at = d["index"].as_u64().unwrap_or(0);
        match d["type"].as_str().unwrap_or_default() {
            "message_start" => {
                self.reply.model = d["message"]["model"].as_str().map(Into::into);
                self.usage(&d["message"]["usage"]);
            }
            "content_block_start" => self.blocks.push((at, d["content_block"].clone(), String::new())),
            "content_block_delta" => {
                let Some((_, block, raw)) = self.blocks.iter_mut().find(|b| b.0 == at) else {
                    return Ok(vec![]);
                };
                let x = &d["delta"];
                let mut add = |k: &str| {
                    let more = x[k].as_str().unwrap_or_default();
                    let old = block[k].as_str().unwrap_or_default();
                    block[k] = format!("{old}{more}").into();
                    more.to_string()
                };
                match x["type"].as_str().unwrap_or_default() {
                    "text_delta" => {
                        let text = add("text");
                        push(&mut self.reply.texts, 0, &text);
                        return Ok(vec![Piece::Text { part: 0, text }]);
                    }
                    "thinking_delta" => return Ok(vec![Piece::Thinking { text: add("thinking") }]),
                    "signature_delta" => {
                        add("signature");
                    }
                    "input_json_delta" => *raw += x["partial_json"].as_str().unwrap_or_default(),
                    _ => {}
                }
            }
            "content_block_stop" => {
                if let Some((_, block, raw)) = self.blocks.iter_mut().find(|b| b.0 == at)
                    && block["type"] == "tool_use"
                {
                    let args = args(raw);
                    // The conversation must hold an object here even when the model wrote nonsense.
                    block["input"] = args.clone().unwrap_or_else(|bad| json!({ "INVALID_JSON": bad }));
                    let s = |k: &str| block[k].as_str().unwrap_or_default().to_string();
                    self.reply.calls.push(Call { id: s("id"), name: s("name"), args });
                }
                if self.blocks.iter().any(|b| b.0 == at && b.1["type"] == "thinking") {
                    return Ok(vec![Piece::Thinking { text: "\n\n".into() }]);
                }
            }
            "message_delta" => {
                self.usage(&d["usage"]);
                self.reply.stop = match d["delta"]["stop_reason"].as_str() {
                    Some("max_tokens") => Stop::Cut,
                    Some("refusal") => Stop::Refused,
                    Some("model_context_window_exceeded") => Stop::ContextFull,
                    Some("pause_turn") => Stop::Paused,
                    _ => Stop::Done,
                };
            }
            "message_stop" => self.finished = true,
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
        // An empty text block would be rejected when it is sent back.
        let content: Vec<Value> = self
            .blocks
            .drain(..)
            .map(|b| b.1)
            .filter(|b| !(b["type"] == "text" && b["text"] == ""))
            .collect();
        if !content.is_empty() {
            r.native.push(json!({ "role": "assistant", "content": content }));
        }
        Some(r)
    }
}
