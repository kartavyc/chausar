//! What an ACP program reports during a turn, turned into `TurnEvent`s. Pure, so it can be tested
//! with recorded messages. Anything unknown is skipped.

mod child_helpers;

use super::{cursor, grok, private_tools};
use crate::helper::{Observations, Source, Status};
use crate::mcp;
use crate::runtime::*;
use chausar_kernel::ToolSpec;
use child_helpers::{ChildHelpers, child_id};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::path::{Component, Path, PathBuf};

const OUTPUT_LIMIT: usize = 16_000;

#[cfg(test)]
mod child_helpers_tests;
#[cfg(test)]
mod grok_tests;
#[cfg(test)]
mod private_tests;

/// What becomes of a program's request to use a tool of its own.
#[derive(Debug, PartialEq)]
pub enum Verdict {
    Yes,
    Fetch,
    /// The owner decides, through `ToolHost::permit`.
    Ask(OwnAct),
    /// Fixed denial text for the conversation.
    No(&'static str),
    /// Permission was refused without exposing a private call.
    NoPrivate,
}

#[derive(Default)]
struct DeniedTool {
    forbidden_while_held: bool,
    known_wrapper_target: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum HoldTool {
    Identity,
    Permission,
}

#[derive(Default)]
pub struct Story {
    /// Chausar's tools, if the program was given them.
    pub ours: Vec<ToolSpec>,
    pub usage: Usage,
    /// Where the program may change things.
    pub roots: Vec<PathBuf>,
    pub network: bool,
    pub(super) cursor: bool,
    pub(super) cursor_billing: Option<cursor::Billing>,
    pub(super) grok: bool,
    pub(super) opencode: bool,
    pub(super) pi: bool,
    approved_calls: HashSet<String>,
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
    pending_tools: Vec<(String, HoldTool)>,
    /// Denied IDs stay hidden through completion. Only classification flags survive eviction.
    denied_calls: HashMap<String, DeniedTool>,
    /// Keep wrapper IDs through renames, and remember which permissions made a call ambiguous.
    wrappers: HashMap<String, bool>,
    reported_tool_activity: bool,
    /// Private IDs and whether each reported an action forbidden in held mode.
    private_calls: HashMap<String, bool>,
    helpers: Observations,
    child_helpers: ChildHelpers,
    held_actions: HashSet<(String, String)>,
    grok_tools: HashMap<String, grok::Tool>,
    grok_searches: HashSet<&'static str>,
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
        if self.is_wrapper(call) {
            private_tools::target(call)?;
            return self.ours.iter().find(|t| t.name == "tools.call");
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
        let denied = self.denied_calls.contains_key(parent) || self.denied_calls.contains_key(id);
        let known = self.helpers.has(parent);
        let acted = has_acted(update);
        if known && !denied {
            if acted {
                self.helpers.status(parent, Status::Running);
            }
            self.helpers.action(parent, id, kind);
        }
        self.live_helper(parent).or_else(|| self.tool_activity(acted && (known || denied)))
    }
    pub fn child_update(&mut self, session: &str, p: &Value) -> Option<TurnEvent> {
        if p.get("rootSessionId").is_some() {
            let child = child_id(&p["childSessionId"])?;
            if !self.opencode
                || self.held
                || p["rootSessionId"] != session
                || p["parentSessionId"] != session
                || p["depth"] != 1
                || child == session
                || self.child_helpers.parent(child).is_some_and(|call| {
                    self.denied_calls.contains_key(call)
                        || self.private_calls.contains_key(call)
                        || self.wrappers.contains_key(call)
                        || self.child_helpers.reviewing.contains(call)
                })
            {
                return None;
            }
            return self.child_helpers.update(child, p);
        }
        if p["parentSessionId"] != session || p["depth"].as_u64().is_some_and(|n| n > 1) {
            return None;
        }
        let call = p["parentToolCallId"].as_str()?;
        match p["type"].as_str()? {
            "update" => self.child(call, &p["update"]),
            "status" => {
                let status = match p["status"].as_str()? {
                    "running" => Status::Running,
                    "completed" => Status::Done,
                    "error" | "failed" => Status::Failed,
                    "stopped" | "cancelled" => Status::Stopped,
                    _ => return None,
                };
                let denied = self.denied_calls.contains_key(call);
                let known = self.helpers.has(call);
                if known && !denied {
                    self.helpers.status(call, status);
                }
                self.live_helper(call)
                    .or_else(|| self.tool_activity((known || denied) && status != Status::Stopped))
            }
            _ => None,
        }
    }
    pub(super) fn review_helper_launch(&mut self, call: &str) {
        self.approved_calls.remove(call);
        self.child_helpers.reviewing.insert(call.into());
    }

    pub(super) fn finish_helper_review(&mut self, call: &str) -> Option<TurnEvent> {
        // A rejected or undeliverable permission removes the pending review.
        if !self.child_helpers.reviewing.remove(call) || self.denied_calls.contains_key(call) {
            return None;
        }
        self.approved_calls.insert(call.into());
        self.live_helper(call)
    }

    fn live_helper(&mut self, call: &str) -> Option<TurnEvent> {
        // A tool announcement may precede a permission request. Only a
        // delivered grant, or OpenCode's attributed launch, allows a live row.
        if self.held
            || !self.helpers.has(call)
            || self.private_calls.contains_key(call)
            || self.wrappers.contains_key(call)
            || self.denied_calls.contains_key(call)
            || self.child_helpers.reviewing.contains(call)
        {
            return None;
        }
        let tool = self.tools.get(call)?;
        if self.own(tool).is_some() {
            return None;
        }
        if self.opencode {
            return self.child_helpers.launch(call, tool);
        }
        if !self.approved_calls.contains(call) {
            return None;
        }
        self.helpers.changed(call)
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
            && (self.helpers.has(parent)
                || self
                    .pending_tools
                    .iter()
                    .any(|(id, reason)| id == parent && *reason == HoldTool::Identity)
                || !self.open_tool(parent))
        {
            return self.child(parent, u).into_iter().collect();
        }
        match u["sessionUpdate"].as_str().unwrap_or_default() {
            "agent_message_chunk" => {
                let Some(text) = u["content"]["text"].as_str().filter(|t| !t.is_empty()) else {
                    return vec![];
                };
                if self.cursor
                    && u["content"]["type"] == "text"
                    && u["parentToolCallId"].as_str().is_none_or(str::is_empty)
                    && let Some(billing) = cursor::Billing::from_notice(text)
                {
                    self.cursor_billing.get_or_insert(billing);
                }
                if self.cursor_billing.is_some() {
                    return vec![];
                }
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
            "agent_thought_chunk" if self.cursor_billing.is_none() => {
                match u["content"]["text"].as_str().filter(|t| !t.is_empty()) {
                    Some(t) => vec![TurnEvent::Thinking { item: format!("t{}", self.items), text: t.into() }],
                    None => vec![],
                }
            }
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

    fn is_wrapper(&self, call: &Value) -> bool {
        private_tools::wrapped(call)
            || call["toolCallId"].as_str().is_some_and(|id| self.wrappers.contains_key(id))
    }

    fn remember_wrapper(&mut self, update: &Value) {
        if private_tools::wrapped(update)
            && let Some(id) = update["toolCallId"].as_str().filter(|id| !id.is_empty())
        {
            self.wrappers.entry(id.into()).or_default();
        }
    }

    /// An update may be the first message with a name, including a failed completion.
    fn private_tool(&mut self, call: &Value) -> Option<TurnEvent> {
        let id = call["toolCallId"].as_str().filter(|id| !id.is_empty())?;
        let wrapped = self.is_wrapper(call);
        let saved_signin = private_tools::saved_signin(call, wrapped);
        let project_name = private_tools::name(call, wrapped);
        if !saved_signin && project_name.is_none() {
            return None;
        }
        if self.private_calls.contains_key(id) {
            return None;
        }
        self.private_calls.insert(id.into(), false);
        self.tools.remove(id);
        self.grok_tools.remove(id);
        if saved_signin {
            return Some(TurnEvent::UnidentifiedTool { call: id.into(), acted: false });
        }
        Some(TurnEvent::ToolStarted {
            call: id.into(),
            name: project_name?.into(),
            title: String::new(),
            input: Value::Null,
        })
    }

    fn is_private_tool(&self, u: &Value) -> bool {
        u["toolCallId"].as_str().is_some_and(|id| self.private_calls.contains_key(id))
            || private_tools::name(u, self.is_wrapper(u)).is_some()
            || private_tools::saved_signin(u, self.is_wrapper(u))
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

    pub(super) fn deny_tool(&mut self, id: &str, request: &Value) {
        if id.is_empty() {
            return;
        }
        let buffered = self.tools.remove(id);
        self.child_helpers.reviewing.remove(id);
        self.approved_calls.remove(id);
        self.grok_tools.remove(id);
        self.pending_tools.retain(|(call, _)| call != id);
        let forbidden = self.held
            && (self.unapproved_kind(request) || buffered.as_ref().is_some_and(|u| self.unapproved_kind(u)));
        let denied = self.denied_calls.entry(id.into()).or_default();
        denied.forbidden_while_held |= forbidden;
        if self.wrappers.contains_key(id) {
            if request.get("rawInput").is_some() {
                denied.known_wrapper_target = private_tools::target(request).is_some();
            } else if let Some(buffered) = buffered {
                denied.known_wrapper_target = private_tools::target(&buffered).is_some();
            }
        }
    }

    fn denied_update(&mut self, call: &str, u: &Value) -> Vec<TurnEvent> {
        let forbidden = self.held && self.unapproved_kind(u);
        if let Some(denied) = self.denied_calls.get_mut(call) {
            denied.forbidden_while_held |= forbidden;
            if denied.forbidden_while_held && u["status"] == "completed" {
                self.broke_out = Some("tool".into());
            }
        }
        // A late private identity can still make the session unsafe to reuse.
        let mut out: Vec<_> = self.private_permission(u).into_iter().collect();
        out.extend(self.tool_activity(has_acted(u)));
        out
    }

    fn tool_activity(&mut self, acted: bool) -> Option<TurnEvent> {
        if acted && !self.reported_tool_activity {
            self.reported_tool_activity = true;
            return Some(TurnEvent::ToolActivity);
        }
        None
    }

    fn grok_tool(&self, id: &str, call: &Value) -> Option<grok::Tool> {
        if self.grok
            && call["parentToolCallId"].is_null()
            && !self.is_wrapper(call)
            && self.own(call).is_none()
        {
            return grok::Tool::of(call, self.grok_tools.get(id).copied());
        }
        None
    }

    fn tool(&mut self, u: &Value) -> Vec<TurnEvent> {
        let Some(call) = u["toolCallId"].as_str().filter(|id| !id.is_empty()) else { return vec![] };
        if self.denied_calls.contains_key(call) {
            return self.denied_update(call, u);
        }
        self.remember_wrapper(u);
        if self.private_calls.contains_key(call) {
            return self.private_update(u);
        }
        let known = self.tools.get(call).is_some_and(|tool| tool.get("sessionUpdate").is_some());
        let orphan = !known && u["sessionUpdate"] == "tool_call_update" && u["title"].is_null();
        let wrapper = self.is_wrapper(u);
        // Updates carry only what changed.
        let all = self.tools.entry(call.into()).or_insert_with(|| json!({}));
        let finished = matches!(all["status"].as_str(), Some("completed" | "failed"));
        if let (Some(all), Some(new)) = (all.as_object_mut(), u.as_object()) {
            let late_start = finished && u["sessionUpdate"] == "tool_call";
            all.extend(
                new.iter()
                    .filter(|(k, v)| {
                        (!v.is_null() || wrapper && *k == "rawInput") && !(late_start && *k == "status")
                    })
                    .map(|(k, v)| (k.clone(), v.clone())),
            );
        }
        let all = all.clone();
        if self.is_private_tool(&all) {
            return self.private_update(&all);
        }
        let grok = self.grok_tool(call, &all);
        if let Some(tool) = grok {
            // Status updates can replace a recognizable title or omit the Grok metadata.
            self.grok_tools.insert(call.into(), tool);
        } else if self.grok {
            self.grok_tools.remove(call);
        }
        let own = self.own(&all).is_some();
        let helper = !wrapper && !own && (self.helpers.has(call) || self.is_helper(&all));
        let read = matches!(all["kind"].as_str(), Some("read" | "search" | "fetch"));
        let read_like = read || matches!(all["kind"].as_str(), None | Some("other"));
        let mut out = vec![];
        let mut pending = self.pending_tools.iter().any(|(id, _)| id == call);
        if !pending && (wrapper || helper || !known && (orphan || !own)) {
            // A generic call can acquire its MCP identity on a later update. A native call may
            // announce its details before a permission request arrives. Hold both until turn end.
            let reason = if wrapper || orphan || read_like && !helper {
                HoldTool::Identity
            } else {
                HoldTool::Permission
            };
            self.pending_tools.push((call.into(), reason));
            pending = true;
        }
        if !known && !orphan {
            out.extend(self.release(false));
        }
        if pending {
            if !wrapper && !own || self.wrappers.get(call) == Some(&true) {
                // Only the retry guard needs to know while the payload is held for classification.
                out.extend(self.tool_activity(has_acted(&all)));
            }
            if helper {
                self.observe_helper(call, &all);
                out.extend(self.live_helper(call));
            }
            if !self.held
                && all["status"] == "in_progress"
                && let Some(tool) = grok
                && (self.network || !tool.online_search())
                && let Some(text) = tool.progress()
                && self.grok_searches.insert(text)
            {
                // Report activity immediately while the details still await permission and identity checks.
                out.push(TurnEvent::Notice { text: text.into() });
            }
            if self.held && all["status"] == "completed" && self.unapproved_kind(&all) {
                // Keep the activity for recovery, and discard the forbidden call's buffered payload.
                self.deny_tool(call, &all);
                self.broke_out = Some("tool".into());
            }
            return out;
        }
        out.extend(self.report_tool(call, &all, known));
        out
    }

    fn observe_helper(&mut self, call: &str, all: &Value) {
        let initial = if has_acted(all) { Status::Running } else { Status::Pending };
        let provider = if self.pi { Source::Pi } else { Source::Acp };
        self.helpers.start(call, provider, &all["rawInput"], initial);
        self.helpers.count(call, all["usage"]["tool_uses"].as_u64());
        match all["status"].as_str() {
            Some("in_progress") => self.helpers.status(call, Status::Running),
            Some("cancelled" | "canceled" | "stopped") => self.helpers.status(call, Status::Stopped),
            Some("completed") => self.helpers.returned(call, true),
            Some("failed") => self.helpers.returned(call, false),
            _ => None,
        };
    }

    pub(super) fn finish_tools(&mut self, success: bool) -> Vec<TurnEvent> {
        let mut out = vec![];
        for (call, invalidated) in &self.wrappers {
            let tool = self.tools.get(call);
            if !invalidated
                && !self.denied_calls.contains_key(call)
                && !self.private_calls.contains_key(call)
                && tool.and_then(private_tools::target).is_none()
            {
                // The runtime may have retained a private request even if its final target is unknown.
                out.push(TurnEvent::UnidentifiedTool {
                    call: call.clone(),
                    acted: tool.is_some_and(has_acted),
                });
            }
        }
        for (call, reason) in std::mem::take(&mut self.pending_tools) {
            let Some(all) = self.tools.remove(&call) else { continue };
            if self.helpers.has(&call) {
                // A late identity change cannot turn buffered helper input into
                // a generic tool row. Host calls have their own receipts.
                if !self.is_wrapper(&all)
                    && self.own(&all).is_none()
                    && !self.child_helpers.linked(&call)
                    && !self.child_helpers.reviewing.contains(&call)
                {
                    out.extend(self.helpers.changed(&call));
                }
                continue;
            }
            // On failure, retain evidence from native tools that reported actual activity.
            // Ambiguous identities and mere announcements stay private.
            if !success && (reason == HoldTool::Identity || !has_acted(&all)) {
                continue;
            }
            let identified = match self.wrappers.get(&call) {
                Some(invalidated) => !invalidated && private_tools::target(&all).is_some(),
                None => {
                    reason == HoldTool::Permission || has_label(&all) || self.grok_tool(&call, &all).is_some()
                }
            };
            if identified {
                out.extend(self.report_tool(&call, &all, false));
            }
        }
        out
    }

    fn report_tool(&mut self, call: &str, all: &Value, known: bool) -> Vec<TurnEvent> {
        let grok = self.grok_tool(call, all);
        if grok.is_some_and(|tool| self.held || tool.online_search() && !self.network) {
            return vec![];
        }
        let mut out = vec![];
        if !known {
            let (name, title) = grok.map_or_else(
                || self.name(all),
                |tool| {
                    let (name, title) = tool.label();
                    (name.into(), title.into())
                },
            );
            out.push(TurnEvent::ToolStarted {
                call: call.into(),
                name,
                title,
                input: grok.map_or_else(|| all["rawInput"].clone(), |tool| tool.input(all)),
            });
        }
        let ok = match all["status"].as_str() {
            Some("completed") => true,
            Some("failed") => false,
            _ => return out,
        };
        self.tools.remove(call);
        self.grok_tools.remove(call);
        if ok && self.held && self.unapproved_kind(all) {
            self.broke_out = Some(s(&all["title"]));
        }
        if let Some(media) =
            grok.and_then(|tool| tool.media_output(all, self.roots.first().map(PathBuf::as_path), ok))
        {
            out.push(TurnEvent::ToolEnded { call: call.into(), ok: media.ok, output: media.output });
            if media.no_quota {
                let text = crate::fault::limited(grok::ID, "Grok video", None).message;
                out.push(TurnEvent::Notice { text });
            }
            return out;
        }
        if matches!(grok, Some(grok::Tool::FileSearch)) {
            // Matches may contain private file contents or a provider-supplied diff.
            out.push(TurnEvent::ToolEnded { call: call.into(), ok, output: Value::Null });
            return out;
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
        if self.is_wrapper(call) {
            // The agent unwraps the target and input using this canonical name.
            return ("tools.call".into(), String::new());
        }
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
        let stored = self.tools.get(id);
        let mut all = stored.filter(|_| self.open_tool(id)).cloned().unwrap_or_else(|| json!({}));
        let wrapper = self.is_wrapper(update);
        if wrapper
            && let Some(input) = stored
                .filter(|tool| tool.get("sessionUpdate").is_none())
                .and_then(|tool| tool.get("rawInput"))
        {
            all["rawInput"] = input.clone();
        }
        if let (Some(all), Some(new)) = (all.as_object_mut(), update.as_object()) {
            all.extend(
                new.iter()
                    .filter(|(k, v)| !v.is_null() || wrapper && *k == "rawInput")
                    .map(|(k, v)| (k.clone(), v.clone())),
            );
        }
        all
    }

    pub(super) fn private_permission(&mut self, update: &Value) -> Option<TurnEvent> {
        self.remember_wrapper(update);
        let details = self.permission_details(update);
        if self.is_private_tool(&details) {
            return self.private_tool(&details);
        }
        let id = update["toolCallId"].as_str()?;
        let invalidated = self.wrappers.get_mut(id)?;
        let identified = private_tools::target(&details).is_some();
        let identified = if let Some(denied) = self.denied_calls.get_mut(id) {
            if update.get("rawInput").is_some() {
                denied.known_wrapper_target = identified;
            }
            denied.known_wrapper_target
        } else {
            if let Some(input) = update.get("rawInput") {
                // An explicit unknown input replaces the old target, even if completion omits its input.
                self.tools.entry(id.into()).or_insert_with(|| json!({}))["rawInput"] = input.clone();
            }
            identified
        };
        if *invalidated || identified {
            return None;
        }
        // The unresolved request may already have exposed private input to the provider session.
        *invalidated = true;
        let acted = self.tools.get(id).is_some_and(has_acted) || has_acted(&details);
        self.reported_tool_activity |= acted;
        Some(TurnEvent::UnidentifiedTool { call: id.into(), acted })
    }

    /// Whether the program may do what it asks about. Looking inside the work folder needs nobody;
    /// changing, deleting, commands and anything unknown are the owner's to decide, judged by
    /// whether our confinement holds the program (`confined`), not by what it says it will do.
    /// Whatever names a place outside the work folder is refused, whoever would answer.
    pub fn allows(&self, call: &Value) -> Verdict {
        let all = self.permission_details(call);
        if private_tools::saved_signin(&all, self.is_wrapper(&all)) {
            return Verdict::NoPrivate;
        }
        if self.own(&all).is_some() {
            return Verdict::Yes; // Chausar decides about its own tools when they are called.
        }
        if self.is_wrapper(&all) || self.is_private_tool(&all) {
            // A wrapper is never a native tool, even when it adopts a native title or kind.
            return Verdict::NoPrivate;
        }
        let kind = all["kind"].as_str().unwrap_or_default();
        if self.held && kind != "think" {
            return Verdict::No("This request was not allowed because this work may not use its own tools.");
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
        let outside =
            || Verdict::No("This request was not allowed because it could reach outside the work folder.");
        let ask = |kind: OwnKind| {
            let what = match &all["rawInput"]["command"] {
                Value::String(c) => c.clone(),
                Value::Array(parts) => parts
                    .iter()
                    .map(|p| p.as_str().map_or_else(|| p.to_string(), Into::into))
                    .collect::<Vec<_>>()
                    .join(" "),
                _ => s(&all["title"]),
            };
            let mut request = all.clone();
            if let Some(r) = request.as_object_mut() {
                for volatile in ["toolCallId", "status", "sessionUpdate"] {
                    r.remove(volatile);
                }
            }
            Verdict::Ask(OwnAct {
                request_id: None,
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
            "fetch" if self.network => Verdict::Fetch,
            "fetch" => Verdict::No("This request was not allowed because this agent may not use the web."),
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

fn has_label(call: &Value) -> bool {
    [&call["name"], &call["title"]].into_iter().any(|v| v.as_str().is_some_and(|s| !s.trim().is_empty()))
}

fn has_acted(call: &Value) -> bool {
    matches!(call["status"].as_str(), Some("in_progress" | "completed" | "failed"))
        || !call["rawOutput"].is_null()
}

#[cfg(test)]
mod helper_tests {
    use super::*;

    #[test]
    fn helper_activity_is_scoped_and_still_obeys_hold() {
        let mut story = Story { held: true, ..Story::default() };
        assert!(
            story
                .on(&json!({"sessionUpdate":"tool_call","toolCallId":"p",
                "title":"delegate_task","kind":"other","status":"pending","rawInput":{"prompt":"private"}}))
                .is_empty()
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
        assert!(story.child_update("main", &update).is_none());
        assert!(story.child_update("main", &update).is_none());
        assert!(story.broke_out.is_none());
        assert!(matches!(
            story
                .on(&json!({"sessionUpdate":"tool_call_update","parentToolCallId":"p",
            "toolCallId":"child","status":"completed","rawOutput":"private"}))
                .as_slice(),
            [TurnEvent::ToolActivity]
        ));
        assert_eq!(story.broke_out.as_deref(), Some("helper tool"));
        assert!(
            story
                .on(&json!({"sessionUpdate":"agent_message_chunk","parentToolCallId":"p",
            "content":{"text":"private"}}))
                .is_empty()
        );
        assert!(
            story
                .on(&json!({"sessionUpdate":"tool_call_update","toolCallId":"p",
            "status":"failed","rawOutput":"private"}))
                .is_empty()
        );
        let events = story.finish_tools(false);
        let saved = json!(events);
        assert_eq!(events.len(), 1);
        assert!(!saved.to_string().contains("private"));
        assert_eq!(saved[0]["report"]["actions"], json!(["command"]));
        assert_eq!(saved[0]["report"]["status"], "failed");
    }
    #[test]
    fn ordinary_calls_named_task_or_agent_are_still_ordinary_tools() {
        let mut story = Story::default();
        for (title, kind, name) in [("Agent", "execute", "shell"), ("Task", "other", "tool")] {
            let mut row =
                story.on(&json!({"sessionUpdate":"tool_call","title":title,"toolCallId":title,"kind":kind}));
            row.extend(story.finish_tools(true));
            assert_eq!(json!(row)[0]["name"], name);
        }
    }
}
