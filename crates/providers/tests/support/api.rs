//! A model provider on this computer that speaks each provider's documented wire format.
#![allow(dead_code)]

use axum::body::{Body, Bytes};
use axum::extract::{Request, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::{Json, Router};
use chausar_kernel::Secret;
use chausar_providers::models::{Api, Kind};
use futures::StreamExt;
use serde_json::{Value, json};
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};

pub const KEY: &str = "test-key-not-a-real-one";

#[derive(Clone, Debug)]
pub struct Seen {
    pub path: String,
    pub headers: HashMap<String, String>,
    pub body: Value,
}
#[derive(Clone)]
pub enum Say {
    Stream(String),
    /// The connection breaks after this.
    Cut(String),
    /// Nothing more comes, but the connection stays open.
    Hang(String),
    Fail(u16, Vec<(&'static str, String)>, Value),
}
#[derive(Clone, Default)]
pub struct Server {
    pub url: String,
    /// Requests that ask for an answer, in order.
    pub seen: Arc<Mutex<Vec<Seen>>>,
    /// Requests for information, such as the list of models.
    pub asked: Arc<Mutex<Vec<Seen>>>,
    answers: Arc<Mutex<VecDeque<Say>>>,
    /// What to say when the queue is empty.
    always: Arc<Mutex<Option<Say>>>,
    pages: Arc<Mutex<HashMap<String, (u16, Value)>>>,
}
impl Server {
    pub async fn start(answers: Vec<Say>) -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let s = Server { url, answers: Arc::new(Mutex::new(answers.into())), ..Server::default() };
        let app = Router::new().fallback(serve).with_state(s.clone());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        s
    }
    pub fn always(self, say: Say) -> Self {
        *self.always.lock().unwrap() = Some(say);
        self
    }
    pub fn page(self, path: &str, status: u16, body: Value) -> Self {
        self.pages.lock().unwrap().insert(path.into(), (status, body));
        self
    }
    pub fn bodies(&self) -> Vec<Value> {
        self.seen.lock().unwrap().iter().map(|s| s.body.clone()).collect()
    }
    pub fn count(&self) -> usize {
        self.seen.lock().unwrap().len()
    }
    pub fn api(&self, kind: Kind) -> Api {
        Api::new("fixture", "Fixture", kind, &self.url, Arc::new(|| Ok(Some(Secret::new(KEY))))).unwrap()
    }
}

async fn serve(State(s): State<Server>, req: Request) -> Response {
    let path = req.uri().path_and_query().map(|p| p.to_string()).unwrap_or_default();
    let headers = req
        .headers()
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_str().unwrap_or_default().to_string()))
        .collect();
    let method = req.method().clone();
    let bytes = axum::body::to_bytes(req.into_body(), usize::MAX).await.unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    if method == "GET" || path == "/api/show" {
        s.asked.lock().unwrap().push(Seen { path: path.clone(), headers, body: body.clone() });
        let key =
            if path == "/api/show" { format!("{path}:{}", body["model"].as_str().unwrap()) } else { path };
        let page = s.pages.lock().unwrap().get(&key).cloned();
        return match page {
            Some((status, v)) => (StatusCode::from_u16(status).unwrap(), Json(v)).into_response(),
            None => (StatusCode::NOT_FOUND, Json(json!({ "error": "no such page" }))).into_response(),
        };
    }
    s.seen.lock().unwrap().push(Seen { path, headers, body });
    let say = s.answers.lock().unwrap().pop_front().or_else(|| s.always.lock().unwrap().clone());
    match say.expect("the test did not expect another request") {
        Say::Fail(status, headers, v) => {
            let mut r = (StatusCode::from_u16(status).unwrap(), Json(v)).into_response();
            for (k, v) in headers {
                r.headers_mut().insert(k, v.parse().unwrap());
            }
            r
        }
        Say::Stream(t) => stream(t, None),
        Say::Cut(t) => stream(t, Some(false)),
        Say::Hang(t) => stream(t, Some(true)),
    }
}
/// Sent in odd little pieces, so events and even characters are split anywhere.
fn stream(text: String, end: Option<bool>) -> Response {
    let pieces: Vec<_> = text.into_bytes().chunks(11).map(|c| Ok(Bytes::copy_from_slice(c))).collect();
    let body = futures::stream::iter(pieces);
    let body = match end {
        None => Body::from_stream(body),
        Some(true) => Body::from_stream(body.chain(futures::stream::pending::<std::io::Result<Bytes>>())),
        Some(false) => {
            let broken = futures::stream::once(async {
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                Err(std::io::Error::other("cut"))
            });
            Body::from_stream(body.chain(broken))
        }
    };
    ([("content-type", "text/event-stream")], body).into_response()
}
pub fn sse(events: &[Value]) -> String {
    let name = |e: &Value| e["type"].as_str().or(e["event_type"].as_str()).map(str::to_string);
    events
        .iter()
        .map(|e| match name(e) {
            Some(n) => format!("event: {n}\ndata: {e}\n\n"),
            None => format!("data: {e}\n\n"),
        })
        .collect()
}

/// A tool call: id, name on the wire and the arguments exactly as streamed.
pub type Call<'a> = (&'a str, &'a str, &'a str);
/// One reply of a model. Every reply thinks first.
#[derive(Default, Clone)]
pub struct Turn<'a> {
    pub text: &'a str,
    pub calls: Vec<Call<'a>>,
    /// Input tokens: full price, from the cache, written to the cache.
    pub input: [u64; 3],
    pub output: u64,
    /// What the provider calls its reason to stop, when it is not the usual one.
    pub stop: Option<&'a str>,
}
pub fn says(text: &str) -> Turn<'_> {
    Turn { text, input: [200, 1000, 0], output: 10, ..Turn::default() }
}
pub fn calls<'a>(text: &'a str, calls: &[Call<'a>]) -> Turn<'a> {
    Turn { text, calls: calls.to_vec(), input: [600, 400, 0], output: 50, stop: None }
}
fn halves(s: &str) -> [&str; 2] {
    let at = (0..=s.len() / 2).rev().find(|i| s.is_char_boundary(*i)).unwrap();
    [&s[..at], &s[at..]]
}

pub fn speak(kind: Kind, t: &Turn) -> String {
    match kind {
        Kind::OpenAi => openai(t),
        Kind::Anthropic => anthropic(t),
        Kind::Gemini => gemini(t),
        _ => chat(t),
    }
}

fn openai(t: &Turn) -> String {
    let mut e =
        vec![json!({ "type": "response.created", "response": { "id": "resp_1", "status": "in_progress" } })];
    let mut at = 0;
    let mut item = |e: &mut Vec<Value>, item: Value, middle: Vec<Value>| {
        e.push(json!({ "type": "response.output_item.added", "output_index": at, "item": { "id": item["id"], "type": item["type"] } }));
        for mut m in middle {
            m["output_index"] = at.into();
            m["item_id"] = item["id"].clone();
            e.push(m);
        }
        e.push(json!({ "type": "response.output_item.done", "output_index": at, "item": item }));
        at += 1;
    };
    item(
        &mut e,
        json!({ "id": "rs_1", "type": "reasoning", "summary": [{ "type": "summary_text", "text": "Let me see" }], "encrypted_content": "sealed==" }),
        vec![
            json!({ "type": "response.reasoning_summary_text.delta", "summary_index": 0, "delta": "Let me see" }),
        ],
    );
    if !t.text.is_empty() {
        let phase = if t.calls.is_empty() { "final_answer" } else { "commentary" };
        let kind = if t.stop == Some("refusal") { "refusal" } else { "output_text" };
        let part = if kind == "refusal" {
            json!({ "type": kind, "refusal": t.text })
        } else {
            json!({ "type": kind, "text": t.text, "annotations": [] })
        };
        let deltas = if kind == "refusal" {
            vec![]
        } else {
            halves(t.text)
                .map(|d| json!({ "type": "response.output_text.delta", "content_index": 0, "delta": d }))
                .to_vec()
        };
        item(
            &mut e,
            json!({ "id": "msg_1", "type": "message", "role": "assistant", "status": "completed", "phase": phase, "content": [part] }),
            deltas,
        );
    }
    for (id, name, args) in &t.calls {
        let mut d = halves(args)
            .map(|d| json!({ "type": "response.function_call_arguments.delta", "delta": d }))
            .to_vec();
        d.push(json!({ "type": "response.function_call_arguments.done", "arguments": args }));
        item(
            &mut e,
            json!({ "id": format!("fc_{id}"), "type": "function_call", "status": "completed", "call_id": id, "name": name, "arguments": args }),
            d,
        );
    }
    let cut = t.stop == Some("cut");
    let usage = json!({
        "input_tokens": t.input.iter().sum::<u64>(),
        "input_tokens_details": { "cached_tokens": t.input[1], "cache_write_tokens": t.input[2] },
        "output_tokens": t.output, "output_tokens_details": { "reasoning_tokens": 4 }, "total_tokens": 0
    });
    let mut r = json!({ "id": "resp_1", "model": "gpt-6.2-sol", "status": "completed", "service_tier": "default", "usage": usage });
    if cut {
        r["status"] = "incomplete".into();
        r["incomplete_details"] = json!({ "reason": "max_output_tokens" });
    }
    e.push(json!({ "type": if cut { "response.incomplete" } else { "response.completed" }, "response": r }));
    sse(&e)
}

fn anthropic(t: &Turn) -> String {
    let mut e = vec![
        json!({ "type": "message_start", "message": {
            "id": "msg_1", "type": "message", "role": "assistant", "model": "claude-opus-5-5", "content": [],
            "usage": { "input_tokens": t.input[0], "cache_read_input_tokens": t.input[1], "cache_creation_input_tokens": t.input[2], "output_tokens": 1 }
        } }),
        json!({ "type": "ping" }),
    ];
    let mut at = 0;
    let mut block = |e: &mut Vec<Value>, start: Value, deltas: Vec<Value>| {
        e.push(json!({ "type": "content_block_start", "index": at, "content_block": start }));
        e.extend(
            deltas.into_iter().map(|d| json!({ "type": "content_block_delta", "index": at, "delta": d })),
        );
        e.push(json!({ "type": "content_block_stop", "index": at }));
        at += 1;
    };
    block(
        &mut e,
        json!({ "type": "thinking", "thinking": "", "signature": "" }),
        vec![
            json!({ "type": "thinking_delta", "thinking": "Let me see" }),
            json!({ "type": "signature_delta", "signature": "sealed==" }),
        ],
    );
    if !t.text.is_empty() {
        let d = halves(t.text).map(|d| json!({ "type": "text_delta", "text": d })).to_vec();
        block(&mut e, json!({ "type": "text", "text": "" }), d);
    }
    for (id, name, args) in &t.calls {
        let d = halves(args).map(|d| json!({ "type": "input_json_delta", "partial_json": d })).to_vec();
        block(&mut e, json!({ "type": "tool_use", "id": id, "name": name, "input": {} }), d);
    }
    let stop = match t.stop {
        Some("cut") => "max_tokens",
        Some(s) => s,
        None if t.calls.is_empty() => "end_turn",
        None => "tool_use",
    };
    e.push(json!({ "type": "message_delta", "delta": { "stop_reason": stop }, "usage": { "output_tokens": t.output } }));
    e.push(json!({ "type": "message_stop" }));
    sse(&e)
}

fn gemini(t: &Turn) -> String {
    let mut e = vec![
        json!({ "event_type": "interaction.created", "interaction": { "id": "", "status": "in_progress", "model": "gemini-4-neon" } }),
        json!({ "event_type": "interaction.status_update", "status": "in_progress" }),
    ];
    let mut at = 0;
    let mut step = |e: &mut Vec<Value>, start: Value, deltas: Vec<Value>| {
        e.push(json!({ "event_type": "step.start", "index": at, "step": start }));
        e.extend(deltas.into_iter().map(|d| json!({ "event_type": "step.delta", "index": at, "delta": d })));
        e.push(json!({ "event_type": "step.stop", "index": at }));
        at += 1;
    };
    step(
        &mut e,
        json!({ "type": "thought" }),
        vec![
            json!({ "type": "thought_summary", "content": { "type": "text", "text": "Let me see" } }),
            json!({ "type": "thought_signature", "signature": "sealed==" }),
        ],
    );
    if !t.text.is_empty() {
        step(
            &mut e,
            json!({ "type": "model_output" }),
            halves(t.text).map(|d| json!({ "type": "text", "text": d })).to_vec(),
        );
    }
    for (id, name, args) in &t.calls {
        let d = halves(args).map(|d| json!({ "type": "arguments_delta", "arguments": d })).to_vec();
        step(&mut e, json!({ "type": "function_call", "id": id, "name": name, "arguments": {} }), d);
    }
    if t.stop == Some("refusal") {
        e.push(json!({ "event_type": "error", "error": { "code": "safety", "message": "Blocked." } }));
        return sse(&e);
    }
    let status = match t.stop {
        Some("cut") => "incomplete",
        _ if t.calls.is_empty() => "completed",
        _ => "requires_action",
    };
    e.push(json!({ "event_type": "interaction.completed", "interaction": { "id": "", "status": status, "model": "gemini-4-neon", "usage": {
        "total_input_tokens": t.input.iter().sum::<u64>(), "total_cached_tokens": t.input[1],
        "total_output_tokens": t.output - 4, "total_thought_tokens": 4
    } } }));
    sse(&e) + "event: done\ndata: [DONE]\n\n"
}

fn chat(t: &Turn) -> String {
    let chunk = |delta: Value, finish: Value| json!({ "id": "gen-1", "object": "chat.completion.chunk", "model": "acme/large", "choices": [{ "index": 0, "delta": delta, "finish_reason": finish }] });
    let mut e = vec![
        chunk(json!({ "role": "assistant", "content": "" }), Value::Null),
        chunk(
            json!({ "reasoning": "Let me ", "reasoning_details": [{ "type": "reasoning.text", "index": 0, "text": "Let me " }] }),
            Value::Null,
        ),
        chunk(
            json!({ "reasoning": "see", "reasoning_details": [{ "type": "reasoning.text", "index": 0, "text": "see", "signature": "sealed==" }] }),
            Value::Null,
        ),
    ];
    if !t.text.is_empty() {
        e.extend(halves(t.text).map(|d| chunk(json!({ "content": d }), Value::Null)));
    }
    for (i, (id, name, args)) in t.calls.iter().enumerate() {
        e.push(chunk(json!({ "tool_calls": [{ "index": i, "id": id, "type": "function", "function": { "name": name, "arguments": "" } }] }), Value::Null));
        e.extend(halves(args).map(|d| {
            chunk(json!({ "tool_calls": [{ "index": i, "function": { "arguments": d } }] }), Value::Null)
        }));
    }
    let finish = match t.stop {
        Some("cut") => "length",
        Some("refusal") => "content_filter",
        _ if t.calls.is_empty() => "stop",
        _ => "tool_calls",
    };
    e.push(chunk(json!({}), finish.into()));
    e.push(json!({ "id": "gen-1", "object": "chat.completion.chunk", "model": "acme/large", "choices": [], "usage": {
        "prompt_tokens": t.input.iter().sum::<u64>(), "prompt_tokens_details": { "cached_tokens": t.input[1] },
        "completion_tokens": t.output, "cost": t.output as f64 / 1e5
    } }));
    format!(": PROCESSING\n\n{}data: [DONE]\n\n", sse(&e))
}
