//! One turn of `claude -p --output-format stream-json`, turned into `TurnEvent`s. Pure, so it can be
//! tested with recorded lines. Anything unknown is skipped.

use crate::helper::{Observations, Source, Status};
use crate::mcp;
use crate::runtime::*;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

/// The name Chausar's MCP server is registered under.
pub const SERVER: &str = "chausar";
const OUTPUT_LIMIT: usize = 16_000;
/// How Claude Code hands in a structured answer. Not work worth showing.
const ANSWER_TOOL: &str = "StructuredOutput";

/// Totals of a whole session, as Claude Code keeps them. Each turn is the difference.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Totals {
    pub input: u64,
    pub cached: u64,
    pub output: u64,
    pub micros: u64,
}
impl Totals {
    /// A session that was shortened or restored can start counting again.
    pub fn since(&self, before: &Totals) -> Totals {
        let restarted = self.input < before.input || self.output < before.output;
        let b = if restarted { Totals::default() } else { *before };
        let input = self.input - b.input;
        Totals {
            input,
            // A partial baseline cannot prove more reuse than this turn read.
            cached: self.cached.saturating_sub(b.cached).min(input),
            output: self.output - b.output,
            micros: self.micros.saturating_sub(b.micros),
        }
    }
}

#[derive(Default)]
pub(super) enum Compaction {
    #[default]
    Unconfirmed,
    Completed,
    Failed,
}

#[derive(Default)]
pub struct Story {
    pub(super) compaction: Compaction,
    pub session: Option<String>,
    pub model: Option<String>,
    pub answer: String,
    /// The agent can fall back to streamed text when Ended has no answer. A workflow
    /// must never use commentary from before the final StructuredOutput result.
    pub(super) structured: bool,
    pub usage: Usage,
    pub totals: Totals,
    /// The kind of failure Claude Code named, such as `rate_limit`.
    pub error: Option<String>,
    /// When the plan's limit resets, Unix milliseconds.
    pub resets_at: Option<i64>,
    /// Tokens are paid one by one rather than covered by a plan.
    pub metered: bool,
    /// Wire name to real name of Chausar's tools.
    pub names: HashMap<String, (String, String)>,
    /// The last complete message, until we know whether more follows.
    held: Option<(String, String)>,
    tools: HashMap<String, (String, Value)>,
    announced: HashSet<String>,
    frames: HashSet<String>,
    helpers: Observations,
    tasks: HashMap<String, String>,
    message: String,
    /// Usage of the request in progress.
    now: Value,
}

/// The name Claude Code gives an MCP tool.
pub fn wire_name(tool: &str) -> String {
    let safe: String =
        tool.chars().map(|c| if c.is_ascii_alphanumeric() || "_-".contains(c) { c } else { '_' }).collect();
    format!("mcp__{SERVER}__{safe}")
}
fn n(v: &Value) -> u64 {
    v.as_u64().unwrap_or(0)
}
fn s(v: &Value) -> String {
    v.as_str().unwrap_or_default().into()
}

impl Story {
    pub fn on(&mut self, v: &Value) -> Vec<TurnEvent> {
        if let Some(id) = v["uuid"].as_str().filter(|v| !v.is_empty())
            && !self.frames.insert(id.into())
        {
            return vec![];
        }
        if let Some(parent) = v["parent_tool_use_id"].as_str() {
            // Do not feed nested text, usage, tools, or private reasoning to the
            // outer answer. Only count named tool calls of a known helper.
            if v["type"] != "assistant" {
                return vec![];
            }
            return v["message"]["content"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|b| b["type"] == "tool_use")
                .filter_map(|b| self.helpers.action(parent, b["id"].as_str()?, b["name"].as_str()?))
                .collect();
        }
        let mine = v["parent_tool_use_id"].is_null();
        match v["type"].as_str().unwrap_or_default() {
            "system" => self.system(v),
            "stream_event" if mine => self.streamed(&v["event"]),
            "assistant" if mine => self.assistant(v),
            "user" if mine => self.results(&v["message"]["content"]),
            "rate_limit_event" => {
                let i = &v["rate_limit_info"];
                if i["status"] == "rejected" {
                    self.resets_at =
                        i["resetsAt"].as_i64().map(|t| if t < 100_000_000_000 { t * 1000 } else { t });
                }
                vec![]
            }
            _ => vec![],
        }
    }

    fn system(&mut self, v: &Value) -> Vec<TurnEvent> {
        match v["subtype"].as_str().unwrap_or_default() {
            "status" | "compact_boundary"
                if v["parent_tool_use_id"].is_null()
                    && self.session.as_deref().is_some_and(|id| v["session_id"] == id) =>
            {
                // A boundary and a status can both arrive. A failure wins over either.
                if matches!(self.compaction, Compaction::Failed) {
                    return vec![];
                }
                if v["subtype"] == "compact_boundary" {
                    self.compaction = Compaction::Completed;
                } else if v["compact_result"] == "failed" {
                    self.compaction = Compaction::Failed;
                } else if v["status"] == "compacting" {
                    self.compaction = Compaction::Unconfirmed;
                } else if v["compact_result"] == "success" {
                    self.compaction = Compaction::Completed;
                }
                vec![]
            }
            "task_started" | "task_progress" | "task_notification" => {
                let task = v["task_id"].as_str().filter(|id| !id.is_empty());
                let Some(call) = v["tool_use_id"]
                    .as_str()
                    .or_else(|| task.and_then(|id| self.tasks.get(id).map(String::as_str)))
                    .map(str::to_owned)
                else {
                    return vec![];
                };
                if !self.helpers.has(&call)
                    || task.and_then(|id| self.tasks.get(id)).is_some_and(|known| known != &call)
                {
                    return vec![];
                }
                if let Some(t) = task {
                    self.tasks.entry(t.into()).or_insert_with(|| call.clone());
                }
                // Progress after an asynchronous launch is live evidence again.
                let progress = v["subtype"] == "task_progress";
                let running = progress.then(|| self.helpers.status(&call, Status::Running)).flatten();
                let mut out: Vec<_> = self
                    .helpers
                    .count(&call, v["usage"]["tool_uses"].as_u64())
                    .or(running)
                    .into_iter()
                    .collect();
                if v["subtype"] == "task_notification" {
                    let status = match v["status"].as_str() {
                        Some("completed") => Status::Done,
                        Some("failed") => Status::Failed,
                        Some("stopped" | "cancelled") => Status::Stopped,
                        _ => return out,
                    };
                    out.extend(self.helpers.status(&call, status));
                }
                out
            }
            "init" if self.session.is_none() => {
                self.session = v["session_id"].as_str().map(Into::into);
                self.model = v["model"].as_str().map(Into::into);
                self.metered = matches!(
                    v["apiKeySource"].as_str(),
                    Some("ANTHROPIC_API_KEY" | "apiKeyHelper" | "/login managed key")
                );
                let mut out = vec![TurnEvent::Started { session: None, model: self.model.clone() }];
                let ours = v["mcp_servers"].as_array().into_iter().flatten().find(|m| m["name"] == SERVER);
                if !self.names.is_empty()
                    && !ours.is_some_and(|m| m["status"] == "connected" || m["status"] == "pending")
                {
                    let text =
                        "Claude Code could not reach Chausar's tools, so it works without them this time.";
                    out.push(TurnEvent::Notice { text: text.into() });
                }
                out
            }
            // Retrying cannot help with these, so the turn can end now.
            "api_retry"
                if matches!(
                    v["error"].as_str(),
                    Some(
                        "authentication_failed"
                            | "oauth_org_not_allowed"
                            | "billing_error"
                            | "account_on_hold"
                    )
                ) =>
            {
                self.error = v["error"].as_str().map(Into::into);
                vec![]
            }
            _ => vec![],
        }
    }

    fn streamed(&mut self, e: &Value) -> Vec<TurnEvent> {
        let item = format!("{}.{}", self.message, n(&e["index"]));
        match e["type"].as_str().unwrap_or_default() {
            "message_start" => {
                self.message = s(&e["message"]["id"]);
                self.now = e["message"]["usage"].clone();
            }
            "content_block_delta" => {
                let d = &e["delta"];
                if !self.structured
                    && let Some(text) = d["text"].as_str()
                {
                    return vec![TurnEvent::TextDelta { item, text: text.into() }];
                }
                if let Some(text) = d["thinking"].as_str().filter(|t| !t.is_empty()) {
                    return vec![TurnEvent::Thinking { item, text: text.into() }];
                }
            }
            "message_delta" => {
                if let (Some(old), Some(new)) = (self.now.as_object_mut(), e["usage"].as_object()) {
                    old.extend(new.iter().filter(|(_, v)| !v.is_null()).map(|(k, v)| (k.clone(), v.clone())));
                }
            }
            "message_stop" => {
                let u = std::mem::take(&mut self.now);
                let cached = n(&u["cache_read_input_tokens"]);
                if !u.is_object() {
                    return vec![];
                }
                let input = n(&u["input_tokens"])
                    .saturating_add(cached)
                    .saturating_add(n(&u["cache_creation_input_tokens"]));
                self.usage.input_tokens = self.usage.input_tokens.saturating_add(input);
                self.usage.cached_tokens = self.usage.cached_tokens.saturating_add(cached);
                self.usage.output_tokens = self.usage.output_tokens.saturating_add(n(&u["output_tokens"]));
                self.usage.context_tokens = Some(input.saturating_add(n(&u["output_tokens"])));
                return vec![TurnEvent::Usage(self.usage.clone())];
            }
            _ => {}
        }
        vec![]
    }

    /// Every finished block arrives as a message of its own.
    fn assistant(&mut self, v: &Value) -> Vec<TurnEvent> {
        if let Some(kind) = v["error"].as_str() {
            // The text is Claude Code's own error message, not an answer.
            self.error = Some(kind.into());
            return vec![];
        }
        let m = &v["message"];
        let mut out = vec![];
        for (i, b) in m["content"].as_array().into_iter().flatten().enumerate() {
            match b["type"].as_str().unwrap_or_default() {
                "text" if !self.structured && !s(&b["text"]).trim().is_empty() => {
                    out.extend(self.release(false));
                    self.held = Some((format!("{}.{i}", s(&m["id"])), s(&b["text"])));
                }
                "tool_use" if b["name"] != ANSWER_TOOL => {
                    let (call, input) = (s(&b["id"]), b["input"].clone());
                    if !call.is_empty() && !self.announced.insert(call.clone()) {
                        continue;
                    }
                    out.extend(self.release(false));
                    if matches!(b["name"].as_str(), Some("Agent" | "Task")) {
                        out.extend(self.helpers.start(&call, Source::Claude, &input, Status::Running));
                        continue;
                    }
                    if b["name"] == "TodoWrite" {
                        out.push(plan(&input));
                        continue;
                    }
                    let (name, title) = self.name(&s(&b["name"]), &input);
                    self.tools.insert(call.clone(), (s(&b["name"]), input.clone()));
                    out.push(TurnEvent::ToolStarted { call, name, title, input });
                }
                _ => {}
            }
        }
        out
    }
    fn results(&mut self, content: &Value) -> Vec<TurnEvent> {
        let mut out = vec![];
        for b in content.as_array().into_iter().flatten().filter(|b| b["type"] == "tool_result") {
            let call = s(&b["tool_use_id"]);
            if self.helpers.has(&call) {
                out.extend(self.helpers.returned(&call, b["is_error"] != true));
                continue;
            }
            let Some((name, input)) = self.tools.remove(&call) else { continue };
            let ok = b["is_error"] != true;
            let c = &b["content"];
            let output = match c.as_str() {
                Some(t) => mcp::unpack(&json!({ "content": [{ "type": "text", "text": t }] })),
                None => mcp::unpack(&json!({ "content": c })),
            };
            let output = match output {
                Value::String(t) => mcp::cut(&t, OUTPUT_LIMIT).into(),
                v => v,
            };
            let output = if name == "Bash" { json!({ "output": output }) } else { output };
            if ok
                && let Some(p) = input["file_path"].as_str().or(input["notebook_path"].as_str())
                && matches!(name.as_str(), "Edit" | "Write" | "MultiEdit" | "NotebookEdit")
            {
                out.push(TurnEvent::Changed { paths: vec![p.into()] });
            }
            out.push(TurnEvent::ToolEnded { call, ok, output });
        }
        out
    }
    /// The held message, as the answer or as something said along the way.
    pub fn release(&mut self, last: bool) -> Option<TurnEvent> {
        let (item, text) = self.held.take()?;
        if last {
            self.answer.clone_from(&text);
        }
        Some(TurnEvent::Text { item, text, last })
    }
    pub fn ended(&mut self, r: &Value, before: Totals) {
        let cost = r["total_cost_usd"].as_f64().filter(|c| *c >= 0.0 && c.is_finite());
        let mut t =
            Totals { micros: cost.map_or(before.micros, |c| (c * 1e6).ceil() as u64), ..Totals::default() };
        self.metered &= cost.is_some();
        // A helper with a larger window does not increase the main model's capacity.
        let models = r["modelUsage"].as_object();
        self.usage.context_window = models
            .and_then(|all| {
                self.model
                    .as_ref()
                    .and_then(|id| all.get(id))
                    .or_else(|| all.values().next().filter(|_| all.len() == 1 && self.model.is_none()))
            })
            .and_then(|m| m["contextWindow"].as_u64())
            .filter(|w| *w > 0);
        for m in models.into_iter().flat_map(|o| o.values()) {
            let cached = n(&m["cacheReadInputTokens"]);
            t.input = t
                .input
                .saturating_add(n(&m["inputTokens"]))
                .saturating_add(cached)
                .saturating_add(n(&m["cacheCreationInputTokens"]));
            t.cached = t.cached.saturating_add(cached);
            t.output = t.output.saturating_add(n(&m["outputTokens"]));
            self.metered &= m["costBasis"] != "unknown";
        }
        if t.input == 0 && t.output == 0 {
            // Some CLI versions omit modelUsage entirely. Keep the measured
            // stream (or this result's usage) and the previous session baseline.
            let u = &r["usage"];
            let cached = n(&u["cache_read_input_tokens"]);
            let input = n(&u["input_tokens"])
                .saturating_add(cached)
                .saturating_add(n(&u["cache_creation_input_tokens"]));
            let streamed = self.usage.input_tokens != 0 || self.usage.output_tokens != 0;
            t.input = before.input.saturating_add(if streamed { self.usage.input_tokens } else { input });
            t.cached = before.cached.saturating_add(if streamed { self.usage.cached_tokens } else { cached });
            t.output = before.output.saturating_add(if streamed {
                self.usage.output_tokens
            } else {
                n(&u["output_tokens"])
            });
        }
        self.totals = t;
    }

    fn name(&self, wire: &str, input: &Value) -> (String, String) {
        if let Some(known) = self.names.get(wire) {
            return known.clone();
        }
        let file = || {
            let p = s(&input["file_path"]);
            p.rsplit(['/', '\\']).next().unwrap_or_default().to_string()
        };
        let (name, title) = match wire {
            "Bash" | "PowerShell" | "Monitor" => ("shell", s(&input["command"])),
            "Edit" | "Write" | "MultiEdit" | "NotebookEdit" => ("edit_files", format!("Edit {}", file())),
            "Read" => ("read_file", format!("Read {}", file())),
            "Glob" | "Grep" => ("search_files", s(&input["pattern"])),
            "WebSearch" => ("web_search", s(&input["query"])),
            "WebFetch" => ("open_page", s(&input["url"])),
            other => (other, other.to_string()),
        };
        (name.into(), title)
    }
}
fn plan(input: &Value) -> TurnEvent {
    let steps = input["todos"].as_array().into_iter().flatten().map(|t| PlanStep {
        text: s(&t["content"]),
        state: match t["status"].as_str() {
            Some("completed") => "done",
            Some("in_progress") => "active",
            _ => "pending",
        }
        .into(),
    });
    TurnEvent::Plan { steps: steps.collect() }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_turn_costs_what_the_session_grew_by() {
        let before = Totals { input: 100, cached: 50, output: 10, micros: 900 };
        let now = Totals { input: 180, cached: 110, output: 25, micros: 1500 };
        assert_eq!(now.since(&before), Totals { input: 80, cached: 60, output: 15, micros: 600 });
        let fresh = Totals { input: 30, cached: 0, output: 5, micros: 100 };
        assert_eq!(fresh.since(&before), fresh, "started counting again");
        let partial = Totals { cached: 0, ..before };
        assert_eq!(now.since(&partial).cached, 80);
    }
}

#[cfg(test)]
mod helper_tests {
    use super::*;
    #[test]
    fn background_helper_waits_for_completion_and_never_includes_child_content() {
        let mut story = Story::default();
        let mut events=story.on(&json!({"type":"assistant","message":{"content":[{"type":"tool_use","name":"Agent","id":"p",
            "input":{"subagent_type":"Explore","description":"private","prompt":"private","run_in_background":true}}]}}));
        let child = json!({"type":"assistant","parent_tool_use_id":"p","message":{"content":[
            {"type":"text","text":"private"},{"type":"tool_use","name":"Read","id":"tool","input":{"path":"private"}}]}});
        events.extend(story.on(&child));
        assert!(story.on(&child).is_empty());
        events.extend(
            story.on(&json!({"type":"system","subtype":"task_started","task_id":"task","tool_use_id":"p"})),
        );
        events.extend(story.on(&json!({"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"p","content":"private"}]}})));
        events.extend(story.on(
            &json!({"type":"system","subtype":"task_progress","task_id":"task","usage":{"tool_uses":7}}),
        ));
        events.extend(story.on(&json!({"type":"system","subtype":"task_notification","task_id":"task","status":"completed","summary":"private"})));
        assert!(
            story
                .on(
                    &json!({"type":"system","subtype":"task_notification","task_id":"task","status":"failed"})
                )
                .is_empty()
        );
        let saved = json!(events);
        assert_eq!(events.len(), 5);
        assert!(!saved.to_string().contains("private"));
        assert_eq!(saved[0]["report"]["role"], "explore");
        assert_eq!(saved[1]["report"]["actions"], json!(["read"]));
        assert_eq!(saved[2]["report"]["status"], "launched");
        assert_eq!(saved[3]["report"]["calls"], 7);
        assert_eq!(saved[3]["report"]["status"], "running");
        assert_eq!(saved[4]["report"]["status"], "done");
        assert!(story.answer.is_empty());
    }

    #[test]
    fn repeated_launch_and_conflicting_task_ids_cannot_move_or_restart_a_helper() {
        let mut story = Story::default();
        let started = story.on(&json!({"type":"assistant","message":{"content":[
            {"type":"tool_use","name":"Agent","id":"private-a","input":{"run_in_background":true}},
            {"type":"tool_use","name":"Task","id":"private-b","input":{}}
        ]}}));
        assert!(!json!(started).to_string().contains("private"));
        let launch = json!({"type":"user","message":{"content":[
            {"type":"tool_result","tool_use_id":"private-a","content":"private"}]}});
        story.on(&launch);
        let progress = json!({"type":"system","subtype":"task_progress","task_id":"task","tool_use_id":"private-a","usage":{"tool_uses":4}});
        let live = json!(story.on(&progress));
        assert_eq!(live[0]["report"]["status"], "running");
        assert_eq!(live[0]["call"], json!(started)[0]["call"]);
        assert!(story.on(&launch).is_empty());
        assert!(story.on(&progress).is_empty());
        assert!(
            story
                .on(&json!({"type":"system","subtype":"task_notification","task_id":"task",
            "tool_use_id":"private-b","status":"completed"}))
                .is_empty()
        );
        let failed = json!(story.on(&json!({"type":"system","subtype":"task_notification","task_id":"task",
            "status":"failed","summary":"private"})));
        assert_eq!(failed[0]["report"]["status"], "failed");
        assert_eq!(failed[0]["call"], live[0]["call"]);
        assert!(!failed.to_string().contains("private"));
    }
}
