//! Codex app-server notifications for one turn, turned into `TurnEvent`s. Pure, so it can be tested
//! with recorded traffic. Anything unknown is skipped: new releases add items and fields weekly.

use crate::helper::{Observations, Source, Status};
use crate::runtime::*;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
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
    /// What the dropped turn is known to have left behind. See `resumable`.
    trace: Trace,
    starts: HashSet<String>,
    ends: HashSet<String>,
    /// Session-wide counter used only to distinguish repeated usage notifications.
    watermark: Option<u64>,
    /// A message still being streamed, by the name it is shown under.
    partial: Option<String>,
    /// One that a dropped stream left unfinished. The next message takes its place.
    cut: Option<String>,
    /// Messages shown in the place of an unfinished one.
    shown_as: HashMap<String, String>,
}

/// Evidence for whether a turn that broke off can go on without repeating or missing anything.
#[derive(Default)]
struct Trace {
    /// Input that Codex reported as part of the conversation, and corrections it accepted.
    recorded: usize,
    steered: usize,
    /// Work that began and has not reported an end.
    open: HashSet<String>,
    /// Calls to our tools that were let through, and those that came back.
    consented: usize,
    returned: usize,
    unclear: bool,
}

impl Mapper {
    pub fn of(turn: &str) -> Self {
        Self { turn: Some(turn.into()), ..Self::default() }
    }
    pub fn steered(&mut self) {
        self.trace.steered += 1;
    }
    pub fn consented(&mut self) {
        self.trace.consented += 1;
    }
    /// Whether a failed turn left nothing in doubt: its input is in the conversation, all work it
    /// began has reported an end, and it had not given its answer yet.
    pub fn resumable(&self) -> bool {
        let t = &self.trace;
        t.recorded > t.steered
            && t.open.is_empty()
            && t.returned >= t.consented
            && !t.unclear
            && !self.answered
            && !self.locked_out
            && self.delegated.is_empty()
    }
    /// Go on in another turn of the same conversation, with the totals so far.
    pub fn resume(&mut self, turn: &str) {
        self.turn = Some(turn.into());
        self.starts.clear();
        self.ends.clear();
        self.cut_off();
    }
    fn cut_off(&mut self) {
        self.cut = self.partial.take().or(self.cut.take());
    }
    /// The name to show a message under, and whether it replaces one that was cut off.
    fn place(&mut self, item: String) -> (String, bool) {
        if self.cut.as_ref() == Some(&item) {
            return (item, true);
        }
        if let Some(cut) = self.cut.take() {
            self.shown_as.insert(item.clone(), cut);
        }
        match self.shown_as.get(&item) {
            Some(place) => (place.clone(), true),
            None => (item, false),
        }
    }
    fn track(&mut self, i: &Value, ended: bool) {
        match i["type"].as_str() {
            Some("userMessage") => self.trace.recorded += usize::from(ended),
            Some("agentMessage" | "reasoning" | "plan") => {}
            kind => {
                let id = id(i);
                if !ended || id.is_empty() || i["status"] == "inProgress" {
                    self.trace.open.insert(id);
                } else {
                    self.trace.open.remove(&id);
                    self.trace.returned += usize::from(kind == Some("mcpToolCall"));
                }
            }
        }
    }
    /// Feed one notification that belongs to this thread.
    pub fn on(&mut self, method: &str, p: &Value) -> (Vec<TurnEvent>, Option<Finish>) {
        let turn = p["turnId"].as_str().or_else(|| p["turn"]["id"].as_str());
        if let Some(mine) = &self.turn
            && (turn != Some(mine) || p["turn"].get("id").is_some_and(|id| id != mine))
        {
            return (vec![], None);
        }
        if method == "turn/started" {
            if self.turn.is_none() {
                self.turn = turn.map(str::to_string);
            }
            return (vec![], None);
        }
        // Replay can otherwise revive a finished tool or count the same completed
        // call twice as evidence that it is safe to continue. Helper status can
        // legitimately change on a repeated wait item, so it has its own filter.
        if matches!(method, "item/started" | "item/completed")
            && p["item"]["type"] != "collabAgentToolCall"
            && let Some(id) = p["item"]["id"].as_str().filter(|s| !s.is_empty())
        {
            if self.ends.contains(id) {
                return (vec![], None);
            }
            if method == "item/completed" {
                self.ends.insert(id.into());
            } else if !self.starts.insert(id.into()) {
                return (vec![], None);
            }
        }
        let item = p["itemId"].as_str().unwrap_or_default().to_string();
        if method.starts_with("item/")
            && !matches!(method, "item/started" | "item/completed")
            && self.ends.contains(&item)
        {
            return (vec![], None);
        }
        let delta = || p["delta"].as_str().unwrap_or_default().to_string();
        let out = match method {
            "item/agentMessage/delta" => {
                let (item, replaces) = self.place(item);
                self.partial = Some(item.clone());
                // Added to the unfinished text it would say the same twice. The whole message follows.
                if replaces { vec![] } else { vec![TurnEvent::TextDelta { item, text: delta() }] }
            }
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
            "item/started" => {
                self.track(&p["item"], false);
                self.started(&p["item"])
            }
            "item/completed" => {
                self.track(&p["item"], true);
                self.completed(&p["item"])
            }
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
                let report = &p["tokenUsage"];
                let last = &report["last"];
                let Some(context) = last["totalTokens"].as_u64() else { return (vec![], None) };
                if let Some(total) = report["total"]["totalTokens"].as_u64() {
                    if self.watermark.is_some_and(|seen| total <= seen) {
                        return (vec![], None);
                    }
                    self.watermark = Some(total);
                }
                let input = last["inputTokens"].as_u64().unwrap_or_default();
                let cached = last["cachedInputTokens"].as_u64().unwrap_or_default().min(input);
                let output = last["outputTokens"].as_u64().unwrap_or_default();
                self.usage.input_tokens = self.usage.input_tokens.saturating_add(input);
                self.usage.cached_tokens = self.usage.cached_tokens.saturating_add(cached);
                self.usage.output_tokens = self.usage.output_tokens.saturating_add(output);
                self.usage.context_tokens = Some(context);
                self.usage.context_window = report["modelContextWindow"].as_u64().filter(|v| *v > 0);
                vec![TurnEvent::Usage(self.usage.clone())]
            }
            "error" => {
                self.locked_out |= status(&p["error"]) == Some(401);
                if p["willRetry"] == true {
                    self.cut_off(); // Codex asks its model again, which writes a new message
                }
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
        // A reconnected stream can deliver only the final turn snapshot.
        // Reconcile delegation evidence even when the parent failed, without
        // replaying ordinary tools or copying a recipient's message.
        for item in turn["items"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|item| item["type"] == "collabAgentToolCall")
        {
            out.extend(self.collaboration(item));
        }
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
                if let Some(i) = said.into_iter().find(|i| i["type"] == "agentMessage")
                    && (i["phase"].is_null() || i["phase"] == "final_answer")
                {
                    self.answer = i["text"].as_str().unwrap_or_default().into();
                    self.cut_off();
                    out.push(TurnEvent::Text {
                        item: self.place(id(i)).0,
                        text: self.answer.clone(),
                        last: true,
                    });
                }
            }
        } else {
            // A message still held may have been the whole answer.
            self.trace.unclear |= turn["status"] != "failed" || self.held.is_some();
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
            let launch = match i["status"].as_str() {
                Some("completed") => Status::Launched,
                Some("failed") => Status::Failed,
                Some("interrupted") => Status::Stopped,
                Some("inProgress") => Status::Pending,
                _ => return out,
            };
            if !self.delegated.values().any(|known| known == &call) {
                out.extend(
                    self.helpers
                        .start(&call, Source::Codex, &Value::Null, launch)
                        .or_else(|| self.helpers.status(&call, launch)),
                );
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
            let item = self.place(id(i)).0;
            self.partial.take_if(|p| *p == item);
            self.cut.take_if(|c| *c == item);
            match i["phase"].as_str() {
                Some("final_answer") => {
                    self.answered = true;
                    self.answer = text.clone();
                    out.push(TurnEvent::Text { item, text, last: true });
                }
                Some(_) => out.push(TurnEvent::Text { item, text, last: false }),
                None => self.held = Some((item, text)),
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
            assert_eq!(saved[index]["call"], saved[0]["call"]);
            assert_ne!(saved[index]["call"], "spawn");
            assert_eq!(saved[index]["report"]["status"], *status);
        }
    }
}

#[cfg(test)]
mod replay_tests;
