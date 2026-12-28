//! A provider's own delegation is one observable tool call, not a Chausar run.
//! Only enums and counts cross this boundary. Tool arguments, child sessions,
//! thoughts, reports and generated descriptions stay out of the transcript.
use crate::runtime::TurnEvent;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    Claude,
    Acp,
    Codex,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Pending,
    Running,
    Launched,
    Done,
    Failed,
    Stopped,
}
impl Status {
    fn ended(self) -> bool {
        matches!(self, Self::Done | Self::Failed | Self::Stopped)
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Action {
    Read,
    Search,
    Edit,
    Web,
    Command,
    Tool,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Role {
    Explore,
    Plan,
    Review,
    Worker,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Report {
    pub provider: Source,
    pub status: Status,
    role: Option<Role>,
    actions: Vec<Action>,
    calls: u32,
}

struct Observation {
    report: Report,
    background: bool,
    seen: HashSet<String>,
}
#[derive(Default)]
pub(crate) struct Observations(HashMap<String, Observation>);

impl Observations {
    pub fn has(&self, call: &str) -> bool {
        self.0.contains_key(call)
    }
    pub fn event(&self, call: &str) -> Option<TurnEvent> {
        Some(TurnEvent::Helper { call: call.into(), report: self.0.get(call)?.report.clone() })
    }
    pub fn start(
        &mut self,
        call: &str,
        provider: Source,
        input: &Value,
        status: Status,
    ) -> Option<TurnEvent> {
        if call.is_empty() || self.has(call) {
            return None;
        }
        let role = match input["subagent_type"]
            .as_str()
            .or_else(|| input["role"].as_str())
            .or_else(|| input["agent"].as_str())
        {
            Some("Explore" | "explore" | "explorer") => Some(Role::Explore),
            Some("Plan" | "plan" | "planner") => Some(Role::Plan),
            Some("review" | "reviewer" | "code-reviewer") => Some(Role::Review),
            Some("worker") => Some(Role::Worker),
            _ => None,
        };
        let report = Report { provider, status, role, actions: vec![], calls: 0 };
        let background = input["run_in_background"] == true || input["background"] == true;
        self.0.insert(call.into(), Observation { report, background, seen: HashSet::new() });
        self.event(call)
    }
    /// A background launch can still receive a subsequent completion notice.
    pub fn returned(&mut self, call: &str, ok: bool) -> Option<TurnEvent> {
        let status = if !ok {
            Status::Failed
        } else if self.0.get(call)?.background {
            Status::Launched
        } else {
            Status::Done
        };
        self.status(call, status)
    }
    pub fn status(&mut self, call: &str, next: Status) -> Option<TurnEvent> {
        let old = &mut self.0.get_mut(call)?.report.status;
        if old.ended() || *old == next || next == Status::Pending {
            return None;
        }
        *old = next;
        self.event(call)
    }
    pub fn count(&mut self, call: &str, n: Option<u64>) -> Option<TurnEvent> {
        let n = u32::try_from(n?).ok()?;
        let r = &mut self.0.get_mut(call)?.report;
        if r.status.ended() || n <= r.calls {
            return None;
        }
        r.calls = n;
        self.event(call)
    }
    fn record_call(&mut self, call: &str, id: &str) -> Option<&mut Report> {
        let o = self.0.get_mut(call)?;
        if o.report.status.ended()
            || id.is_empty()
            || id.len() > 256
            || o.seen.len() >= 512
            || !o.seen.insert(id.into())
        {
            return None;
        }
        o.report.calls = o.report.calls.max(o.seen.len() as u32);
        Some(&mut o.report)
    }
    pub fn count_call(&mut self, call: &str, id: &str) -> Option<TurnEvent> {
        self.record_call(call, id)?;
        self.event(call)
    }
    pub fn action(&mut self, call: &str, id: &str, tool: &str) -> Option<TurnEvent> {
        let r = self.record_call(call, id)?;
        let a = match tool {
            "Read" | "read" | "read_file" => Action::Read,
            "Glob" | "Grep" | "search" | "search_files" => Action::Search,
            "Edit" | "MultiEdit" | "Write" | "NotebookEdit" | "edit" | "delete" | "move" => Action::Edit,
            "WebFetch" | "WebSearch" | "fetch" => Action::Web,
            "Bash" | "PowerShell" | "execute" => Action::Command,
            _ => Action::Tool,
        };
        if r.actions.len() >= 8 {
            r.actions.remove(0);
        }
        r.actions.push(a);
        self.event(call)
    }
}
