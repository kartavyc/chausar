//! Chat Completions and its many relatives: OpenRouter, LM Studio, Ollama and any server that says
//! it is OpenAI-compatible. They differ in how they list models and report reasoning.

use super::responses::{bearer, effort};
use super::wire::*;
use crate::prices::{Seller, Tokens};
use crate::runtime::{Capabilities, Effort, ModelInfo};
use chausar_kernel::Secret;
use reqwest::header::HeaderMap;
use serde_json::{Value, json};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flavour {
    OpenRouter,
    LmStudio,
    Ollama,
    Other,
}
pub struct Chat(pub Flavour);

fn local_model(id: &str, m: &Value) -> crate::runtime::LocalModel {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hash = DefaultHasher::new();
    // Load state and context length change during a first prompt. Pricing, routing
    // and model identity must remain those the person actually selected.
    for field in [
        "id",
        "name",
        "model",
        "digest",
        "type",
        "details",
        "remote_host",
        "remote_model",
        "cloud",
        "price",
        "pricing",
        "cost",
        "capabilities",
        "quantization",
        "arch",
        "compatibility_type",
    ] {
        m[field].hash(&mut hash);
    }
    let tag = id.to_ascii_lowercase();
    crate::runtime::LocalModel {
        cloud: m["cloud"] == true
            || ["remote_host", "remote_model"].iter().any(|f| m[*f].as_str().is_some_and(|s| !s.is_empty()))
            || tag.ends_with(":cloud")
            || tag.ends_with("-cloud")
            || tag.contains(":cloud-"),
        priced: ["price", "pricing", "cost"].iter().any(|f| !m[*f].is_null()),
        loaded: m["state"] == "loaded",
        revision: format!("{:016x}", hash.finish()),
    }
}

impl Wire for Chat {
    fn seller(&self) -> Option<Seller> {
        None
    }
    fn headers(&self, key: Option<&Secret>) -> HeaderMap {
        bearer(key)
    }
    fn path(&self) -> &'static str {
        match self.0 {
            Flavour::LmStudio | Flavour::Ollama => "/v1/chat/completions",
            _ => "/chat/completions",
        }
    }
    fn past(&self, from_agent: bool, text: &str) -> Value {
        json!({ "role": if from_agent { "assistant" } else { "user" }, "content": text })
    }
    fn user(&self, parts: &[Part]) -> Value {
        if let [Part::Text(t)] = parts {
            return json!({ "role": "user", "content": t }); // the form every server takes
        }
        let content: Vec<Value> = parts
            .iter()
            .map(|p| match p {
                Part::Text(t) => json!({ "type": "text", "text": t }),
                Part::Image { mime, data } => {
                    json!({ "type": "image_url", "image_url": { "url": format!("data:{mime};base64,{data}") } })
                }
                Part::Pdf { name, data } => json!({
                    "type": "file",
                    "file": { "filename": name, "file_data": format!("data:application/pdf;base64,{data}") }
                }),
            })
            .collect();
        json!({ "role": "user", "content": content })
    }
    fn voice(&self, data: &str) -> Option<Value> {
        matches!(self.0, Flavour::OpenRouter | Flavour::Other)
            .then(|| json!({"type":"input_audio","input_audio":{"data":data,"format":"wav"}}))
    }
    fn results(&self, done: &[Done]) -> Vec<Value> {
        done.iter().map(|d| json!({ "role": "tool", "tool_call_id": d.id, "content": d.text })).collect()
    }
    fn body(&self, a: &Ask) -> Value {
        let mut messages = vec![];
        if !a.system.is_empty() {
            messages.push(json!({ "role": "system", "content": a.system }));
        }
        messages.extend(a.talk.iter().cloned());
        let mut b = json!({ "model": a.model, "messages": messages, "stream": true });
        if self.0 == Flavour::OpenRouter
            && a.talk.iter().any(|message| {
                message["role"] == "user"
                    && message["content"]
                        .as_array()
                        .is_some_and(|parts| parts.iter().any(|part| part["type"] == "input_audio"))
            })
        {
            b["provider"]["allow_fallbacks"] = false.into();
        }
        if self.0 == Flavour::OpenRouter
            && let Some(tier) = a.service_tier
        {
            b["service_tier"] = tier.wire().into();
        }
        if a.has(Extra::UsageInStream) {
            b["stream_options"] = json!({ "include_usage": true });
        }
        if !a.tools.is_empty() {
            b["tools"] = a
                .tools
                .iter()
                .map(|t| {
                    json!({ "type": "function", "function": {
                        "name": t.name, "description": t.description, "parameters": t.schema
                    } })
                })
                .collect();
            if !a.may_call {
                b["tool_choice"] = "none".into();
            }
        }
        // Only when asked for: many servers turn the whole request down over a field they do not know.
        let reasons = a.info.as_ref().is_none_or(|i| i.capabilities.reasoning);
        if let Some(e) = a.effort.filter(|_| a.has(Extra::Effort) && reasons) {
            let name = effort(e, a.has(Extra::TopEffort));
            match self.0 {
                Flavour::OpenRouter => b["reasoning"] = json!({ "effort": name }),
                _ => b["reasoning_effort"] = name.into(),
            }
        }
        if let Some(f) = a.format.as_ref().filter(|_| a.has(Extra::Format)) {
            b["response_format"] = json!({ "type": "json_schema", "json_schema": { "name": "answer", "strict": true, "schema": f } });
        }
        b
    }
    fn reader(&self) -> Box<dyn Reader> {
        Box::new(Read::default())
    }
    fn models_path(&self, after: Option<&Value>) -> Option<String> {
        let path = match self.0 {
            Flavour::LmStudio => "/api/v0/models",
            Flavour::Ollama => "/api/tags",
            _ => "/models",
        };
        after.is_none().then(|| path.into())
    }
    fn models(&self, page: &Value) -> Vec<ModelInfo> {
        let list = page["data"].as_array().or_else(|| page["models"].as_array());
        list.into_iter().flatten().filter_map(|m| self.model(m)).collect()
    }
}

impl Chat {
    fn model(&self, m: &Value) -> Option<ModelInfo> {
        let id = m["id"].as_str().or_else(|| m["model"].as_str()).or_else(|| m["name"].as_str())?;
        let kind = m["type"].as_str().unwrap_or_default();
        if kind.contains("embedding") || id.contains("embed") {
            return None;
        }
        let has = |v: &Value, what: &str| v.as_array().is_some_and(|a| a.iter().any(|x| x == what));
        let takes = &m["supported_parameters"];
        let (tools, reasoning, structured, images) = match self.0 {
            Flavour::OpenRouter => (
                has(takes, "tools"),
                has(takes, "reasoning"),
                has(takes, "structured_outputs"),
                has(&m["architecture"]["input_modalities"], "image"),
            ),
            Flavour::LmStudio => (has(&m["capabilities"], "tool_use"), false, true, kind == "vlm"),
            // Filled in from /api/show.
            Flavour::Ollama => (
                has(&m["capabilities"], "tools"),
                has(&m["capabilities"], "thinking"),
                true,
                has(&m["capabilities"], "vision"),
            ),
            Flavour::Other => (true, true, true, true), // nothing says otherwise
        };
        let window = ["context_length", "loaded_context_length", "max_context_length", "max_model_len"];
        Some(ModelInfo {
            id: id.into(),
            name: m["name"].as_str().unwrap_or(id).into(),
            description: None,
            context_window: window.iter().find_map(|k| m[*k].as_u64()),
            max_output: m["top_provider"]["max_completion_tokens"].as_u64(),
            efforts: if reasoning { vec![Effort::Low, Effort::Medium, Effort::High] } else { vec![] },
            hosted: matches!(self.0, Flavour::LmStudio | Flavour::Ollama).then(|| local_model(id, m)),
            is_default: m["state"] == "loaded",
            capabilities: Capabilities {
                tools,
                images,
                audio: match self.0 {
                    Flavour::OpenRouter => has(&m["architecture"]["input_modalities"], "audio"),
                    Flavour::Other => has(&m["input_modalities"], "audio"),
                    _ => false,
                },
                files: self.0 == Flavour::OpenRouter,
                reasoning,
                steer: true,
                structured,
                ..Capabilities::default()
            },
        })
    }
}

#[derive(Default)]
struct Read {
    text: String,
    /// Reasoning has to go back under the name it came with.
    reasoning: Option<(&'static str, String)>,
    details: Vec<Value>,
    calls: Vec<(u64, Call, String)>,
    reply: Reply,
    finished: bool,
}
impl Reader for Read {
    fn on(&mut self, d: &Value) -> Result<Vec<Piece>, Complaint> {
        if !d["error"].is_null() {
            return Err(complaint(d));
        }
        if let Some(m) = d["model"].as_str() {
            self.reply.inconsistent_model |= self.reply.model.as_deref().is_some_and(|prior| prior != m);
            self.reply.model.get_or_insert_with(|| m.into());
        }
        let u = &d["usage"];
        if u.is_object() {
            let n = |v: &Value| v.as_u64().unwrap_or(0);
            let details = &u["prompt_tokens_details"];
            let (cached, written) = (n(&details["cached_tokens"]), n(&details["cache_write_tokens"]));
            self.reply.tokens = Tokens {
                fresh: n(&u["prompt_tokens"]).saturating_sub(cached + written),
                cached,
                written,
                output: n(&u["completion_tokens"]),
            };
            self.reply.charged = u["cost"].as_f64().filter(|c| *c >= 0.0).map(|c| (c * 1e6).ceil() as u64);
        }
        let choice = &d["choices"][0];
        let delta = &choice["delta"];
        let mut out = vec![];
        for key in ["reasoning", "reasoning_content"] {
            if let Some(t) = delta[key].as_str().filter(|t| !t.is_empty()) {
                let (_, all) = self.reasoning.get_or_insert((key, String::new()));
                all.push_str(t);
                out.push(Piece::Thinking { text: t.into() });
                break;
            }
        }
        for x in delta["reasoning_details"].as_array().into_iter().flatten() {
            merge(&mut self.details, x);
        }
        if let Some(t) = delta["content"].as_str().filter(|t| !t.is_empty()) {
            self.text += t;
            out.push(Piece::Text { part: 0, text: t.into() });
        }
        for c in delta["tool_calls"].as_array().into_iter().flatten() {
            // Some servers leave the index out and send every call whole.
            let next = self.calls.len() as u64;
            let at = c["index"].as_u64().unwrap_or(next);
            if !self.calls.iter().any(|x| x.0 == at) {
                let fresh = Call { id: String::new(), name: String::new(), args: Ok(Value::Null) };
                self.calls.push((at, fresh, String::new()));
            }
            let Some((_, call, raw)) = self.calls.iter_mut().find(|x| x.0 == at) else { continue };
            if let Some(id) = c["id"].as_str().filter(|s| !s.is_empty()) {
                call.id = id.into();
            }
            if let Some(n) = c["function"]["name"].as_str().filter(|s| !s.is_empty()) {
                call.name = n.into();
            }
            match &c["function"]["arguments"] {
                Value::String(s) => *raw += s,
                Value::Null => {}
                whole => *raw += &whole.to_string(),
            }
        }
        match choice["finish_reason"].as_str() {
            None => {}
            Some("error") => return Err(complaint(choice)),
            Some(why) => {
                self.finished = true;
                self.reply.stop = match why {
                    "length" => Stop::Cut,
                    "content_filter" => Stop::Refused,
                    _ => Stop::Done,
                };
            }
        }
        Ok(out)
    }
    fn finish(&mut self) -> Option<Reply> {
        if !self.finished {
            return None;
        }
        let mut r = std::mem::take(&mut self.reply);
        let mut m = json!({ "role": "assistant", "content": self.text });
        if !self.text.is_empty() {
            r.texts.push((0, std::mem::take(&mut self.text)));
        }
        for (i, (_, mut call, raw)) in self.calls.drain(..).enumerate() {
            if call.id.is_empty() {
                call.id = format!("call_{i}");
            }
            call.args = args(&raw);
            r.calls.push(call);
        }
        if !r.calls.is_empty() {
            m["tool_calls"] = r
                .calls
                .iter()
                .map(|c| {
                    let a = c.args.clone().unwrap_or_else(|bad| json!({ "INVALID_JSON": bad }));
                    json!({ "id": c.id, "type": "function", "function": { "name": c.name, "arguments": a.to_string() } })
                })
                .collect();
        }
        if !self.details.is_empty() {
            m["reasoning_details"] = std::mem::take(&mut self.details).into();
        } else if let Some((key, text)) = self.reasoning.take() {
            m[key] = text.into();
        }
        r.native.push(m);
        Some(r)
    }
}
/// Pieces of one reasoning block arrive one by one and must go back as one.
fn merge(all: &mut Vec<Value>, x: &Value) {
    let same = |o: &Value| o["type"] == x["type"] && o["index"] == x["index"];
    let Some(old) = all.last_mut().filter(|o| same(o)) else { return all.push(x.clone()) };
    for (k, v) in x.as_object().into_iter().flatten() {
        match (k.as_str(), v.as_str(), old[k].as_str()) {
            ("text" | "summary" | "data", Some(more), Some(had)) => old[k] = format!("{had}{more}").into(),
            (_, None, _) if v.is_null() => {}
            _ => old[k] = v.clone(),
        }
    }
}
