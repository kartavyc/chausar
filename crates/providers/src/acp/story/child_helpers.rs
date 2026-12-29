use crate::helper::{Observations, Source, Status};
use crate::runtime::TurnEvent;
use serde_json::Value;
use std::collections::{HashMap, HashSet};

const EARLY_CHILD_LIMIT: usize = 24;

struct Child {
    parent: Option<String>,
}

/// Match OpenCode's notifications to a delegation in this turn. Only the
/// parent tool's typed launch metadata can establish that match.
#[derive(Default)]
pub(super) struct ChildHelpers {
    children: HashMap<String, Child>,
    reports: Observations,
    pub(super) reviewing: HashSet<String>,
}

impl ChildHelpers {
    fn start(&mut self, id: &str) {
        self.reports.start(id, Source::Acp, &Value::Null, Status::Running);
        self.children.insert(id.into(), Child { parent: None });
    }

    pub(super) fn parent(&self, id: &str) -> Option<&str> {
        self.children.get(id)?.parent.as_deref()
    }

    pub(super) fn linked(&self, call: &str) -> bool {
        self.children.values().any(|child| child.parent.as_deref() == Some(call))
    }

    pub(super) fn launch(&mut self, call: &str, tool: &Value) -> Option<TurnEvent> {
        let metadata = &tool["rawOutput"]["metadata"];
        if tool["status"] != "completed" || metadata["status"] != "running" || self.reviewing.contains(call) {
            return None;
        }
        let id = child_id(&metadata["sessionID"])?;
        if self.parent(id).is_some() || self.linked(call) {
            return None;
        }
        if !self.children.contains_key(id) {
            self.start(id);
        }
        let child = self.children.get_mut(id)?;
        child.parent = Some(call.into());
        self.reports.event(id)
    }

    pub(super) fn update(&mut self, id: &str, params: &Value) -> Option<TurnEvent> {
        let status = match params["type"].as_str()? {
            "status" => Some(match params["status"].as_str()? {
                "created" | "running" => Status::Running,
                "completed" => Status::Done,
                "failed" => Status::Failed,
                "interrupted" => Status::Stopped,
                _ => return None,
            }),
            "update" => None,
            _ => return None,
        };
        if !self.children.contains_key(id) {
            if status != Some(Status::Running)
                || self.children.values().filter(|child| child.parent.is_none()).count() >= EARLY_CHILD_LIMIT
            {
                return None;
            }
            self.start(id);
        }
        let child = self.children.get(id)?;
        let event = if let Some(status) = status {
            self.reports.status(id, status)
        } else {
            let update = &params["update"];
            if !matches!(update["sessionUpdate"].as_str(), Some("tool_call" | "tool_call_update")) {
                return None;
            }
            let tool = update["toolCallId"].as_str()?;
            if matches!(update["status"].as_str(), Some("in_progress" | "completed" | "failed"))
                && let Some(kind) = update["kind"].as_str()
            {
                self.reports.action(id, tool, kind)
            } else {
                self.reports.count_call(id, tool)
            }
        };
        event.filter(|_| child.parent.is_some())
    }
}

pub(super) fn child_id(value: &Value) -> Option<&str> {
    value.as_str().filter(|id| !id.is_empty() && id.len() <= 256)
}
