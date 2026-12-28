//! What an ACP program reports during a turn, turned into `TurnEvent`s. Pure, so it can be tested
//! with recorded messages. Anything unknown is skipped.

use super::private_tools;
use crate::helper::{Observations, Source, Status};
use crate::mcp;
use crate::runtime::*;
use chausar_kernel::ToolSpec;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::path::{Component, Path, PathBuf};

const OUTPUT_LIMIT: usize = 16_000;

#[cfg(test)]
mod private_tests;

/// What becomes of a program's request to use a tool of its own.
#[derive(Debug, PartialEq)]
pub enum Verdict {
    Yes,
    /// The owner decides, through `ToolHost::permit`.
    Ask(OwnAct),
    /// The reason, for the owner.
    No(String),
    /// Permission was refused without exposing a private call.
    NoPrivate,
}

#[derive(Default)]
pub struct Story {
    /// Chausar's tools, if the program was given them.
    pub ours: Vec<ToolSpec>,
    pub usage: Usage,
    /// Where the program may change things.
    pub roots: Vec<PathBuf>,
    pub network: bool,
    /// It may not use tools of its own.
    pub held: bool,
    /// Chausar's confinement holds it in this run.
    pub confined: bool,
    /// Its name, for the owner.
    pub program: String,
    /// It changed something or went out although it was held.
    pub broke_out: Option<String>,
    open: Option<(String, String)>,
    items: u64,
    tools: HashMap<String, Value>,
    pending_identity: Vec<String>,
    /// Private IDs and whether each reported an action forbidden in held mode.
    private_calls: HashMap<String, bool>,
    helpers: Observations,
    held_actions: HashSet<(String, String)>,
}
fn s(v: &Value) -> String {
    v.as_str().unwrap_or_default().into()
}
/// Only letters and digits: every program writes `server` and `tool.name` together in its own way.
fn plain(t: &str) -> String {
    t.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_lowercase()).collect()
}

impl Story {
    /// Which of Chausar's tools a call is, if it is one.
    fn own(&self, call: &Value) -> Option<&ToolSpec> {
        // Commands and edits name themselves freely, so a title proves nothing there.
        if !matches!(call["kind"].as_str(), None | Some("other" | "fetch" | "read" | "search")) {
            return None;
        }
        // A program's own "WebSearch" must not pass for our `web.search`, so the call has to name our
        // server, or use our exact name.
        let said = [&call["name"], &call["title"]].map(|v| v.as_str().unwrap_or_default());
        let bare = |t: &str| plain(t).replace("mcpserver", "").replace("chausar", "").replace("mcp", "");
        let matches = |t: &&ToolSpec| {
            said.iter().any(|s| *s == t.name || (plain(s).contains("chausar") && bare(s) == bare(&t.name)))
        };
        self.ours.iter().find(matches)
    }

    /// Only an explicit reference to a known parent tool can attach child
    /// activity to this turn. Never route a child's answer as the main answer.
    fn child(&mut self, parent: &str, update: &Value) -> Option<TurnEvent> {
        if !matches!(update["sessionUpdate"].as_str(), Some("tool_call" | "tool_call_update")) {
            return None;
        }
        let id = update["toolCallId"].as_str()?;
        let kind = update["kind"].as_str().unwrap_or("");
        // The completion may only contain a status. Preserve restraint checks
        // without retaining arguments or using child titles in diagnostics.
        if self.held {
            let key = (parent.to_owned(), id.to_owned());
            if matches!(kind, "edit" | "delete" | "move" | "execute" | "fetch") && self.own(update).is_none()
            {
                self.held_actions.insert(key.clone());
            }
            if update["status"] == "completed" && self.held_actions.remove(&key) {
                self.broke_out = Some("helper tool".into());
            }
        }
        self.helpers.action(parent, id, kind)
    }
    pub fn child_update(&mut self, session: &str, p: &Value) -> Option<TurnEvent> {
        if p["parentSessionId"] != session || p["depth"].as_u64().is_some_and(|n| n > 1) {
            return None;
        }
        let call = p["parentToolCallId"].as_str()?;
        match p["type"].as_str()? {
            "update" => self.child(call, &p["update"]),
            "status" => self.helpers.status(
                call,
                match p["status"].as_str()? {
                    "running" => Status::Running,
                    "completed" => Status::Done,
                    "error" | "failed" => Status::Failed,
                    "stopped" | "cancelled" => Status::Stopped,
                    _ => return None,
                },
            ),
            _ => None,
        }
    }
    fn is_helper(&self, u: &Value) -> bool {
        if self.own(u).is_some() || !matches!(u["kind"].as_str(), None | Some("other" | "agent" | "subagent"))
        {
            return false;
        }
        let input = &u["rawInput"];
        let Some(name) = u["name"].as_str().or_else(|| u["title"].as_str()) else { return false };
        match name.split_once(": ").map_or(name, |(tool, _)| tool) {
            "spawn_agent" | "delegate_task" | "subagent" | "Agent" => true,
            "Task" | "task" => ["prompt", "subagent_type", "agent"].iter().any(|key| input[*key].is_string()),
            _ => false,
        }
    }
    pub fn on(&mut self, u: &Value) -> Vec<TurnEvent> {
        // A late or unknown child must not supply text to the main answer.
        // Keep ordinary provider tools with their own nested steps unchanged.
        if let Some(parent) = u["parentToolCallId"].as_str().filter(|p| !p.is_empty())
            && (self.helpers.has(parent) || !self.open_tool(parent))
        {
            return self.child(parent, u).into_iter().collect();
        }
        match u["sessionUpdate"].as_str().unwrap_or_default() {
            "agent_message_chunk" => {
                let Some(text) = u["content"]["text"].as_str().filter(|t| !t.is_empty()) else {
                    return vec![];
                };
                let mut out = vec![];
                let id = u["messageId"].as_str();
                if id.is_some_and(|id| self.open.as_ref().is_some_and(|(open, _)| open != id)) {
                    out.extend(self.release(false));
                }
                if self.open.is_none() {
                    self.items += 1;
                    self.open =
                        Some((id.map_or_else(|| format!("m{}", self.items), Into::into), String::new()));
                }
                if let Some((item, all)) = &mut self.open {
                    all.push_str(text);
                    out.push(TurnEvent::TextDelta { item: item.clone(), text: text.into() });
                }
                out
            }
            "agent_thought_chunk" => match u["content"]["text"].as_str().filter(|t| !t.is_empty()) {
                Some(t) => vec![TurnEvent::Thinking { item: format!("t{}", self.items), text: t.into() }],
                None => vec![],
            },
            "tool_call" | "tool_call_update" => self.tool(u),
            "plan" => {
                let steps = u["entries"].as_array().into_iter().flatten().map(|e| PlanStep {
                    text: s(&e["content"]),
                    state: match e["status"].as_str() {
                        Some("completed") => "done",
                        Some("in_progress") => "active",
                        _ => "pending",
                    }
                    .into(),
                });
                vec![TurnEvent::Plan { steps: steps.collect() }]
            }
            "usage_update" => {
                self.usage.context_tokens = u["used"].as_u64();
                self.usage.context_window = u["size"].as_u64().filter(|n| *n > 0);
                vec![TurnEvent::Usage(self.usage.clone())]
            }
            _ => vec![],
        }
    }

    fn open_tool(&self, id: &str) -> bool {
        self.tools.get(id).is_some_and(|tool| {
            !(tool["title"].is_null() && tool["name"].is_null())
                && !matches!(tool["status"].as_str(), Some("completed" | "failed"))
        })
    }

    /// An update may be the first message with a name, including a failed completion.
    fn private_tool(&mut self, call: &Value) -> Option<TurnEvent> {
        let id = call["toolCallId"].as_str().unwrap_or_default();
        let name = private_tools::name(call)?;
        if self.private_calls.contains_key(id) {
            return None;
        }
        self.private_calls.insert(id.into(), false);
        self.tools.remove(id);
        Some(TurnEvent::ToolStarted {
            call: id.into(),
            name: name.into(),
            title: String::new(),
            input: Value::Null,
        })
    }

    fn is_private_tool(&self, u: &Value) -> bool {
        u["toolCallId"].as_str().is_some_and(|id| self.private_calls.contains_key(id))
            || private_tools::name(u).is_some()
    }

    fn private_update(&mut self, u: &Value) -> Vec<TurnEvent> {
        let event = self.private_tool(u);
        // A claimed name never excuses a completed native action in held mode.
        let unapproved = self.held && self.unapproved_kind(u);
        if let Some(acted) = u["toolCallId"].as_str().and_then(|id| self.private_calls.get_mut(id)) {
            *acted |= unapproved;
            if self.held && *acted && u["status"] == "completed" {
                self.broke_out = Some("tool".into());
            }
        }
        event.into_iter().collect()
    }

    fn tool(&mut self, u: &Value) -> Vec<TurnEvent> {
        if self.is_private_tool(u) {
            return self.private_update(u);
        }
        let Some(call) = u["toolCallId"].as_str().filter(|id| !id.is_empty()) else { return vec![] };
        let known = self.tools.contains_key(call);
        let orphan = !known && u["sessionUpdate"] == "tool_call_update" && u["title"].is_null();
        // Updates carry only what changed.
        let all = self.tools.entry(call.into()).or_insert_with(|| json!({}));
        let finished = matches!(all["status"].as_str(), Some("completed" | "failed"));
        if let (Some(all), Some(new)) = (all.as_object_mut(), u.as_object()) {
            let late_start = finished && u["sessionUpdate"] == "tool_call";
            all.extend(
                new.iter()
                    .filter(|(k, v)| !v.is_null() && !(late_start && *k == "status"))
                    .map(|(k, v)| (k.clone(), v.clone())),
            );
        }
        let all = all.clone();
        if self.is_private_tool(&all) {
            return self.private_update(&all);
        }
        let helper = self.helpers.has(call) || (!known && self.is_helper(&all));
        let mut out = vec![];
        if !known && !helper {
            let read = matches!(all["kind"].as_str(), None | Some("read" | "search" | "fetch" | "other"));
            // A generic read can acquire its MCP identity on a later update. Hold its title,
            // input and result until all the updates in this turn have been seen.
            if orphan || private_tools::unresolved_wrapper(&all) || read && self.own(&all).is_none() {
                self.pending_identity.push(call.into());
            }
        }
        if !known && !orphan {
            out.extend(self.release(false));
        }
        if self.pending_identity.iter().any(|id| id == call) {
            if self.held && all["status"] == "completed" && self.unapproved_kind(&all) {
                self.broke_out = Some("tool".into());
            }
            return out;
        }
        out.extend(self.report_tool(call, &all, known, helper));
        out
    }

    pub(super) fn finish_tools(&mut self) -> Vec<TurnEvent> {
        let mut out = vec![];
        for call in std::mem::take(&mut self.pending_identity) {
            let Some(all) = self.tools.remove(&call) else { continue };
            if all["title"].is_null() && all["name"].is_null() || private_tools::unresolved_wrapper(&all) {
                continue;
            }
            out.extend(self.report_tool(&call, &all, false, false));
        }
        out
    }

    fn report_tool(&mut self, call: &str, all: &Value, known: bool, helper: bool) -> Vec<TurnEvent> {
        let mut out = vec![];
        if !known {
            if helper {
                let state = if all["status"] == "pending" { Status::Pending } else { Status::Running };
                out.extend(self.helpers.start(call, Source::Acp, &all["rawInput"], state));
            } else {
                let (name, title) = self.name(all);
                out.push(TurnEvent::ToolStarted {
                    call: call.into(),
                    name,
                    title,
                    input: all["rawInput"].clone(),
                });
            }
        }
        if helper {
            if all["status"] == "in_progress" {
                out.extend(self.helpers.status(call, Status::Running));
            }
            out.extend(self.helpers.count(call, all["usage"]["tool_uses"].as_u64()));
            if matches!(all["status"].as_str(), Some("cancelled" | "canceled" | "stopped")) {
                self.tools.remove(call);
                out.extend(self.helpers.status(call, Status::Stopped));
                return out;
            }
        }
        let ok = match all["status"].as_str() {
            Some("completed") => true,
            Some("failed") => false,
            _ => return out,
        };
        self.tools.remove(call);
        if ok && self.held && self.unapproved_kind(all) {
            self.broke_out = Some(s(&all["title"]));
        }
        let parts = || all["content"].as_array().into_iter().flatten();
        if ok {
            let paths: Vec<PathBuf> = parts()
                .filter(|c| c["type"] == "diff")
                .filter_map(|c| c["path"].as_str().map(PathBuf::from))
                .collect();
            if !paths.is_empty() {
                out.push(TurnEvent::Changed { paths });
            }
        }
        if helper {
            out.extend(self.helpers.returned(call, ok));
            return out;
        }
        let blocks: Vec<Value> =
            parts().filter(|c| c["type"] == "content").map(|c| c["content"].clone()).collect();
        let output = if blocks.is_empty() {
            match &all["rawOutput"] {
                Value::String(t) => mcp::cut(t, OUTPUT_LIMIT).into(),
                v if v.to_string().len() > OUTPUT_LIMIT => mcp::cut(&v.to_string(), OUTPUT_LIMIT).into(),
                v => v.clone(),
            }
        } else {
            match mcp::unpack(&json!({ "content": blocks })) {
                Value::String(t) => mcp::cut(&t, OUTPUT_LIMIT).into(),
                v => v,
            }
        };
        let output = if all["kind"] == "execute" { json!({ "output": output }) } else { output };
        out.push(TurnEvent::ToolEnded { call: call.into(), ok, output });
        out
    }
    fn unapproved_kind(&self, call: &Value) -> bool {
        matches!(call["kind"].as_str(), Some("edit" | "delete" | "move" | "execute" | "fetch"))
            && self.own(call).is_none()
    }
    fn name(&self, call: &Value) -> (String, String) {
        if let Some(t) = self.own(call) {
            return (t.name.clone(), t.title.clone());
        }
        let title = s(&call["title"]);
        let name = match call["kind"].as_str().unwrap_or_default() {
            "execute" => {
                let title = call["rawInput"]["command"].as_str().unwrap_or(&title).to_string();
                return ("shell".into(), title);
            }
            "edit" | "delete" | "move" => "edit_files",
            "read" => "read_file",
            "search" => "search_files",
            "fetch" => "open_page",
            _ => call["name"].as_str().unwrap_or("tool"),
        };
        (name.into(), title)
    }

    /// The message so far, as the answer or as something said along the way.
    pub fn release(&mut self, last: bool) -> Option<TurnEvent> {
        let (item, text) = self.open.take()?;
        Some(TurnEvent::Text { item, text, last })
    }
    /// The answer so far, without ending it.
    pub fn answer(&self) -> String {
        self.open.as_ref().map(|(_, t)| t.trim().to_string()).unwrap_or_default()
    }

    fn permission_details(&self, update: &Value) -> Value {
        let id = update["toolCallId"].as_str().unwrap_or_default();
        let mut all = self.tools.get(id).filter(|_| self.open_tool(id)).cloned().unwrap_or_else(|| json!({}));
        if let (Some(all), Some(new)) = (all.as_object_mut(), update.as_object()) {
            all.extend(new.iter().filter(|(_, v)| !v.is_null()).map(|(k, v)| (k.clone(), v.clone())));
        }
        all
    }

    pub(super) fn private_permission(&mut self, update: &Value) -> Option<TurnEvent> {
        self.private_tool(&self.permission_details(update))
    }

    /// Whether the program may do what it asks about. Looking inside the work folder needs nobody;
    /// changing, deleting, commands and anything unknown are the owner's to decide, judged by
    /// whether our confinement holds the program (`confined`), not by what it says it will do.
    /// Whatever names a place outside the work folder is refused, whoever would answer.
    pub fn allows(&self, call: &Value) -> Verdict {
        let all = self.permission_details(call);
        if self.own(&all).is_some() {
            return Verdict::Yes; // Chausar decides about its own tools when they are called.
        }
        if self.is_private_tool(&all) || private_tools::unresolved_wrapper(&all) {
            // Never expose a private permission request as a native action or an owner notice.
            return Verdict::NoPrivate;
        }
        let title = s(&all["title"]);
        let kind = all["kind"].as_str().unwrap_or_default();
        if self.held && kind != "think" {
            return Verdict::No(format!(
                "\"{title}\" was not allowed, because this work may not use its own tools."
            ));
        }
        let diffs = all["content"].as_array().into_iter().flatten().filter(|c| c["type"] == "diff");
        let paths: Vec<&str> = all["locations"]
            .as_array()
            .into_iter()
            .flatten()
            .chain(diffs)
            .filter_map(|l| l["path"].as_str())
            .collect();
        let inside = paths.iter().all(|p| self.inside(Path::new(p)));
        let outside = || {
            Verdict::No(format!("\"{title}\" was not allowed, because it reaches outside the work folder."))
        };
        let ask = |kind: OwnKind| {
            let what = match &all["rawInput"]["command"] {
                Value::String(c) => c.clone(),
                Value::Array(parts) => parts
                    .iter()
                    .map(|p| p.as_str().map_or_else(|| p.to_string(), Into::into))
                    .collect::<Vec<_>>()
                    .join(" "),
                _ => title.clone(),
            };
            let mut request = all.clone();
            if let Some(r) = request.as_object_mut() {
                for volatile in ["toolCallId", "status", "sessionUpdate"] {
                    r.remove(volatile);
                }
            }
            Verdict::Ask(OwnAct {
                program: self.program.clone(),
                kind,
                what,
                paths: paths.iter().map(PathBuf::from).collect(),
                request,
                confined: self.confined,
            })
        };
        match kind {
            "think" => Verdict::Yes,
            "read" | "search" | "edit" | "delete" | "move" if paths.is_empty() || !inside => outside(),
            "read" | "search" => Verdict::Yes,
            "edit" | "move" => ask(OwnKind::Change),
            "delete" => ask(OwnKind::Delete),
            "fetch" if self.network => Verdict::Yes,
            "fetch" => {
                Verdict::No(format!("\"{title}\" was not allowed, because this agent may not use the web."))
            }
            _ if !inside => outside(),
            "execute" => ask(OwnKind::Command),
            _ => ask(OwnKind::Unknown),
        }
    }
    /// Follows links, so one inside the folder cannot lead out of it.
    fn inside(&self, p: &Path) -> bool {
        if !p.is_absolute() || p.components().any(|c| c == Component::ParentDir) {
            return false;
        }
        // A new file has no real path yet, its nearest existing folder does.
        let Some(real) = p.ancestors().find_map(|a| {
            let rest = p.strip_prefix(a).ok()?;
            a.canonicalize().ok().map(|a| a.join(rest))
        }) else {
            return false;
        };
        self.roots.iter().any(|r| r.canonicalize().is_ok_and(|r| real.starts_with(r)))
    }
}

#[cfg(test)]
mod helper_tests {
    use super::*;

    #[test]
    fn helper_activity_is_scoped_and_still_obeys_hold() {
        let mut story = Story { held: true, ..Story::default() };
        let mut events = story.on(&json!({"sessionUpdate":"tool_call","toolCallId":"p",
            "title":"delegate_task","kind":"other","status":"pending","rawInput":{"prompt":"private"}}));
        events.extend(
            story.on(&json!({"sessionUpdate":"tool_call_update","toolCallId":"p","status":"in_progress"})),
        );
        let update = json!({"type":"update","parentSessionId":"main","parentToolCallId":"p",
            "update":{"sessionUpdate":"tool_call","toolCallId":"child","kind":"execute","title":"private"}});
        assert!(story.child_update("another", &update).is_none());
        assert!(
            story
                .on(&json!({"sessionUpdate":"agent_message_chunk","parentToolCallId":"unknown",
            "content":{"text":"private"}}))
                .is_empty()
        );
        assert!(matches!(story.allows(&update["update"]), Verdict::No(_)));
        events.extend(story.child_update("main", &update));
        assert!(story.child_update("main", &update).is_none());
        assert!(story.broke_out.is_none());
        assert!(
            story
                .on(&json!({"sessionUpdate":"tool_call_update","parentToolCallId":"p",
            "toolCallId":"child","status":"completed","rawOutput":"private"}))
                .is_empty()
        );
        assert_eq!(story.broke_out.as_deref(), Some("helper tool"));
        assert!(
            story
                .on(&json!({"sessionUpdate":"agent_message_chunk","parentToolCallId":"p",
            "content":{"text":"private"}}))
                .is_empty()
        );
        events.extend(story.on(&json!({"sessionUpdate":"tool_call_update","toolCallId":"p",
            "status":"failed","rawOutput":"private"})));
        let saved = json!(events);
        assert_eq!(events.len(), 4);
        assert!(!saved.to_string().contains("private"));
        assert_eq!(saved[0]["report"]["status"], "pending");
        assert_eq!(saved[1]["report"]["status"], "running");
        assert_eq!(saved[2]["report"]["actions"], json!(["command"]));
        assert_eq!(saved[3]["report"]["status"], "failed");
    }
    #[test]
    fn ordinary_calls_named_task_or_agent_are_still_ordinary_tools() {
        let mut story = Story::default();
        for (title, kind, name) in [("Agent", "execute", "shell"), ("Task", "other", "tool")] {
            let mut row =
                story.on(&json!({"sessionUpdate":"tool_call","title":title,"toolCallId":title,"kind":kind}));
            row.extend(story.finish_tools());
            assert_eq!(json!(row)[0]["name"], name);
        }
    }
}
