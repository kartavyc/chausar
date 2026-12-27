//! Codex app-server notifications for one turn, turned into `TurnEvent`s. Pure, so it can be tested
//! with recorded traffic. Anything unknown is skipped: new releases add items and fields weekly.

use crate::helper::{Observations, Source, Status};
use crate::runtime::*;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::PathBuf;

/// The name we register Chausar's MCP server under.
pub const SERVER: &str = "chausar";
const OUTPUT_LIMIT: usize = 16_000;

/// How the turn ended.
#[derive(Debug, Clone, PartialEq)]
pub enum Finish {
    Completed,
    Interrupted,
    Failed(Value),
}

#[derive(Default)]
pub struct Mapper {
    pub turn: Option<String>,
    pub usage: Usage,
    /// The answer so far: the last complete message, or the one marked final.
    pub answer: String,
    answered: bool,
    /// A finished message we cannot yet tell is the last one.
    held: Option<(String, String)>,
    /// Codex shortened its own context during this turn.
    pub compacted: bool,
    /// Set when the provider refuses our credentials while it keeps retrying.
    pub locked_out: bool,
    helpers: Observations,
    delegated: HashMap<String, String>,
}

impl Mapper {
    pub fn of(turn: &str) -> Self {
        Self { turn: Some(turn.into()), ..Self::default() }
    }
    /// Feed one notification that belongs to this thread.
    pub fn on(&mut self, method: &str, p: &Value) -> (Vec<TurnEvent>, Option<Finish>) {
        let turn = p["turnId"].as_str().or_else(|| p["turn"]["id"].as_str());
        if method == "turn/started" {
            if self.turn.is_none() {
                self.turn = turn.map(str::to_string);
            }
            return (vec![], None);
        }
        // Late news about an earlier turn, replayed when a thread is loaded.
        if let (Some(mine), Some(theirs)) = (&self.turn, turn)
            && mine != theirs
        {
            return (vec![], None);
        }
        let item = p["itemId"].as_str().unwrap_or_default().to_string();
        let delta = || p["delta"].as_str().unwrap_or_default().to_string();
        let out = match method {
            "item/agentMessage/delta" => vec![TurnEvent::TextDelta { item, text: delta() }],
            "item/reasoning/summaryTextDelta" => vec![TurnEvent::Thinking { item, text: delta() }],
            "item/reasoning/summaryPartAdded" if p["summaryIndex"].as_u64().unwrap_or(0) > 0 => {
                vec![TurnEvent::Thinking { item, text: "\n\n".into() }]
            }
            "item/commandExecution/outputDelta" => vec![TurnEvent::ToolOutput { call: item, text: delta() }],
            "item/mcpToolCall/progress" => {
                vec![TurnEvent::ToolOutput {
                    call: item,
                    text: p["message"].as_str().unwrap_or_default().into(),
                }]
            }
            "item/started" => self.started(&p["item"]),
            "item/completed" => self.completed(&p["item"]),
            "turn/plan/updated" => vec![TurnEvent::Plan {
                steps: p["plan"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|s| PlanStep {
                        text: s["step"].as_str().unwrap_or_default().into(),
                        state: match s["status"].as_str() {
                            Some("completed") => "done",
                            Some("inProgress") => "active",
                            _ => "pending",
                        }
                        .into(),
                    })
                    .collect(),
            }],
            "thread/tokenUsage/updated" => {
                let (last, n) = (&p["tokenUsage"]["last"], |v: &Value| v.as_u64().unwrap_or(0));
                self.usage.input_tokens += n(&last["inputTokens"]);
                self.usage.cached_tokens += n(&last["cachedInputTokens"]);
                self.usage.output_tokens += n(&last["outputTokens"]);
                self.usage.context_tokens = last["totalTokens"].as_u64();
                self.usage.context_window = p["tokenUsage"]["modelContextWindow"].as_u64();
                vec![TurnEvent::Usage(self.usage.clone())]
            }
            "error" => {
                self.locked_out |= status(&p["error"]) == Some(401);
                vec![]
            }
            "turn/completed" => return self.finished(&p["turn"]),
            _ => vec![],
        };
        (out, None)
    }

    fn finished(&mut self, turn: &Value) -> (Vec<TurnEvent>, Option<Finish>) {
        let finish = match turn["status"].as_str() {
            Some("completed") => Finish::Completed,
            Some("interrupted") => Finish::Interrupted,
            _ => Finish::Failed(turn["error"].clone()),
        };
        let mut out = vec![];
        if finish == Finish::Completed {
            if let Some((item, text)) = self.held.take() {
                let last = !self.answered;
                if last {
                    self.answer = text.clone();
                }
                out.push(TurnEvent::Text { item, text, last });
            } else if self.answer.is_empty() {
                // The messages never reached us; the summary still has them.
                let said = turn["items"].as_array().into_iter().flatten().rev();
                if let Some(i) = said.into_iter().find(|i| i["type"] == "agentMessage") {
                    self.answer = i["text"].as_str().unwrap_or_default().into();
                    out.push(TurnEvent::Text {
                        item: i["id"].as_str().unwrap_or_default().into(),
                        text: self.answer.clone(),
                        last: true,
                    });
                }
            }
        } else {
            out.extend(self.release());
        }
        (out, Some(finish))
    }
    /// A held message turned out to be commentary, because something came after it.
    fn release(&mut self) -> Option<TurnEvent> {
        self.held.take().map(|(item, text)| TurnEvent::Text { item, text, last: false })
    }

    fn started(&mut self, i: &Value) -> Vec<TurnEvent> {
        let mut out: Vec<TurnEvent> = match i["type"].as_str() {
            Some("userMessage" | "reasoning") | None => vec![],
            _ => self.release().into_iter().collect(),
        };
        if i["type"] == "collabAgentToolCall" && i["tool"] == "spawnAgent" {
            out.extend(self.helpers.start(&id(i), Source::Codex, &Value::Null, Status::Pending));
        }
        if let Some((name, title, input)) = tool(i) {
            out.push(TurnEvent::ToolStarted { call: id(i), name, title, input });
        }
        out
    }
    /// A successful launch means the request returned, not that the child
    /// finished. Later wait notifications report status per recipient.
    fn collaboration(&mut self, i: &Value) -> Vec<TurnEvent> {
        let mut out = Vec::new();
        if i["tool"] == "spawnAgent" {
            let call = id(i);
            if call.is_empty() {
                return out;
            }
            out.extend(self.helpers.start(&call, Source::Codex, &Value::Null, Status::Pending));
            let launch = match i["status"].as_str() {
                Some("completed") => Status::Launched,
                Some("failed") => Status::Failed,
                Some("interrupted") => Status::Stopped,
                _ => return out,
            };
            if !self.delegated.values().any(|known| known == &call) {
                out.extend(self.helpers.status(&call, launch));
            }
            if launch != Status::Launched {
                return out;
            }
            if let Some([recipient]) = i["receiverThreadIds"].as_array().map(Vec::as_slice)
                && let Some(thread) = recipient.as_str().filter(|s| !s.is_empty())
            {
                self.delegated.entry(thread.into()).or_insert(call);
            }
        }
        for (thread, report) in i["agentsStates"].as_object().into_iter().flatten() {
            let Some(parent) = self.delegated.get(thread) else { continue };
            let status = match report["status"].as_str() {
                Some("completed") => Status::Done,
                Some("errored") => Status::Failed,
                Some("interrupted" | "shutdown" | "notFound") => Status::Stopped,
                Some("running") => Status::Running,
                _ => continue,
            };
            out.extend(self.helpers.status(parent, status));
        }
        out
    }
    fn completed(&mut self, i: &Value) -> Vec<TurnEvent> {
        let kind = i["type"].as_str().unwrap_or_default();
        if kind == "agentMessage" {
            let text = i["text"].as_str().unwrap_or_default().to_string();
            if text.is_empty() {
                return vec![];
            }
            let mut out: Vec<TurnEvent> = self.release().into_iter().collect();
            match i["phase"].as_str() {
                Some("final_answer") => {
                    self.answered = true;
                    self.answer = text.clone();
                    out.push(TurnEvent::Text { item: id(i), text, last: true });
                }
                Some(_) => out.push(TurnEvent::Text { item: id(i), text, last: false }),
                None => self.held = Some((id(i), text)),
            }
            return out;
        }
        if kind == "collabAgentToolCall" {
            return self.collaboration(i);
        }
        if kind == "contextCompaction" {
            self.compacted = true;
        }
        if tool(i).is_none() {
            return vec![];
        }
        let mut out = vec![];
        let (ok, output) = result(i);
        if kind == "fileChange" && ok {
            out.push(TurnEvent::Changed { paths: paths(i) });
        }
        if let (Some("imageGeneration"), Some(p)) = (Some(kind), i["savedPath"].as_str()) {
            out.push(TurnEvent::Changed { paths: vec![p.into()] });
        }
        out.push(TurnEvent::ToolEnded { call: id(i), ok, output });
        out
    }
}

fn id(i: &Value) -> String {
    i["id"].as_str().unwrap_or_default().into()
}
fn paths(i: &Value) -> Vec<PathBuf> {
    i["changes"].as_array().into_iter().flatten().filter_map(|c| c["path"].as_str()).map(Into::into).collect()
}
/// Items that are work rather than words: name, title and input.
fn tool(i: &Value) -> Option<(String, String, Value)> {
    let s = |k: &str| i[k].as_str().unwrap_or_default().to_string();
    Some(match i["type"].as_str()? {
        "commandExecution" => {
            ("shell".into(), s("command"), json!({ "command": i["command"], "cwd": i["cwd"] }))
        }
        "fileChange" => {
            let files: Vec<String> = paths(i)
                .iter()
                .map(|p| p.file_name().unwrap_or(p.as_os_str()).to_string_lossy().into_owned())
                .collect();
            ("edit_files".into(), format!("Edit {}", files.join(", ")), json!({ "changes": i["changes"] }))
        }
        "mcpToolCall" => {
            let name =
                if i["server"] == SERVER { s("tool") } else { format!("{}.{}", s("server"), s("tool")) };
            (name.clone(), name, i["arguments"].clone())
        }
        "dynamicToolCall" => (s("tool"), s("tool"), i["arguments"].clone()),
        "webSearch" => ("web_search".into(), s("query"), json!({ "query": i["query"] })),
        "imageView" => ("view_image".into(), s("path"), json!({ "path": i["path"] })),
        "imageGeneration" => {
            ("make_image".into(), "Make an image".into(), json!({ "prompt": i["revisedPrompt"] }))
        }
        _ => return None,
    })
}
fn result(i: &Value) -> (bool, Value) {
    let done = matches!(i["status"].as_str(), Some("completed") | None);
    match i["type"].as_str() {
        Some("commandExecution") => {
            let code = i["exitCode"].as_i64();
            let text = crate::mcp::cut(i["aggregatedOutput"].as_str().unwrap_or_default(), OUTPUT_LIMIT);
            (done && code.unwrap_or(0) == 0, json!({ "exit_code": code, "output": text }))
        }
        Some("mcpToolCall") => {
            if let Some(m) = i["error"]["message"].as_str() {
                return (false, json!({ "error": { "message": m } }));
            }
            (done, crate::mcp::unpack(&i["result"]))
        }
        Some("fileChange") => (done, Value::Null),
        Some("dynamicToolCall") => (i["success"].as_bool().unwrap_or(done), i["contentItems"].clone()),
        _ => (done, Value::Null),
    }
}
/// The HTTP status inside a Codex error, wherever this version puts it.
pub fn status(e: &Value) -> Option<u64> {
    match &e["codexErrorInfo"] {
        Value::Object(o) => o.values().find_map(|v| v["httpStatusCode"].as_u64()),
        Value::String(s) if s == "unauthorized" => Some(401),
        _ => None,
    }
}

#[cfg(test)]
mod helper_tests {
    use super::*;
    #[test]
    fn a_helper_launch_is_distinct_from_its_reported_outcome() {
        let mut map = Mapper::of("turn");
        let spawn = json!({"turnId":"turn","item":{"id":"spawn","type":"collabAgentToolCall","tool":"spawnAgent",
            "prompt":"private","receiverThreadIds":["private-thread"],"status":"completed"}});
        let mut events = map.on("item/started", &spawn).0;
        events.extend(map.on("item/completed", &spawn).0);
        let wait = |turn: &str, status: &str| {
            json!({"turnId":turn,"item":{"id":"wait","type":"collabAgentToolCall",
            "tool":"wait","status":"completed","agentsStates":{"private-thread":{"status":status,"message":"private"},"unknown":{"status":"errored"}}}})
        };
        assert!(map.on("item/completed", &wait("old", "completed")).0.is_empty());
        events.extend(map.on("item/completed", &wait("turn", "running")).0);
        assert!(map.on("item/completed", &spawn).0.is_empty());
        events.extend(map.on("item/completed", &wait("turn", "interrupted")).0);
        let saved = json!(events);
        assert_eq!(events.len(), 4);
        assert!(!saved.to_string().contains("private"));
        for (index, status) in ["pending", "launched", "running", "stopped"].iter().enumerate() {
            assert_eq!(saved[index]["call"], "spawn");
            assert_eq!(saved[index]["report"]["status"], *status);
        }
    }
}
