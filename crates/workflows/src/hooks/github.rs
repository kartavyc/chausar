//! GitHub filter names are views of signed fields. Neither the event header nor an
//! unrelated top-level field can supply a missing branch, workflow, or CI result.
use super::HookFilter;
use serde_json::Value;

pub(super) struct Event<'a> {
    body: &'a Value,
    kind: &'static str,
}

fn same_repo(repo: &Value, head: &Value) -> bool {
    if let (Some(a), Some(b)) = (repo["id"].as_u64(), head["id"].as_u64()) {
        return a == b;
    }
    matches!((repo["full_name"].as_str(), head["full_name"].as_str()),
        (Some(a), Some(b)) if !a.is_empty() && a.eq_ignore_ascii_case(b))
}

impl<'a> Event<'a> {
    pub(super) fn read(body: &'a Value) -> Option<Self> {
        let kind = if let Some(kind) = ["workflow_run", "workflow_job", "check_run", "check_suite"]
            .into_iter()
            .find(|&name| body[name].is_object())
        {
            kind
        } else if body["pull_request"].is_object() {
            if body["review"].is_object() {
                "pull_request_review"
            } else if body["comment"].is_object() {
                "pull_request_review_comment"
            } else {
                "pull_request"
            }
        } else if body["issue"].is_object() {
            if body["comment"].is_object() { "issue_comment" } else { "issues" }
        } else if body["deployment_status"].is_object() {
            "deployment_status"
        } else if body["deployment"].is_object() {
            "deployment"
        } else if body["branches"].is_array() && body["state"].is_string() {
            "status"
        } else if body["ref"].is_string() && body["repository"].is_object() {
            match body["ref_type"].as_str() {
                Some(_) if body.get("master_branch").is_some() => "create",
                Some(_) => "delete",
                None if body["before"].is_string() && body["after"].is_string() => "push",
                None => return None,
            }
        } else {
            return None;
        };
        Some(Self { body, kind })
    }

    fn checks(&self) -> [&Value; 2] {
        let run = &self.body[self.kind];
        [run, &run["check_suite"]]
    }

    fn pulls(&self) -> impl Iterator<Item = &Value> {
        self.checks().into_iter().filter_map(|run| run["pull_requests"].as_array()).flatten()
    }

    fn branch(&self, want: &str) -> bool {
        let b = self.body;
        match self.kind {
            "workflow_run" | "workflow_job" | "check_suite" | "check_run" => {
                // A fork can also have a branch called main. Deleted heads, conflicting
                // associated PRs and jobs with no head provenance cannot establish a match.
                let repo = &b["repository"];
                let [run, suite] = self.checks();
                if (self.kind == "workflow_job" && run.get("head_repository").is_none())
                    || [run, suite]
                        .iter()
                        .filter_map(|r| r.get("head_repository"))
                        .any(|h| !same_repo(repo, h))
                    || self.pulls().filter_map(|p| p.get("head")).any(|h| !same_repo(repo, &h["repo"]))
                {
                    return false;
                }
                run["head_branch"].as_str().or_else(|| suite["head_branch"].as_str()) == Some(want)
            }
            "status" => b["branches"].as_array().is_some_and(|list| list.iter().any(|v| v["name"] == want)),
            "deployment" | "deployment_status" => b["deployment"]["ref"] == want,
            "push" => b["ref"].as_str().and_then(|r| r.strip_prefix("refs/heads/")) == Some(want),
            "create" | "delete" => b["ref_type"] == "branch" && b["ref"] == want,
            _ => b["pull_request"]["head"]["ref"] == want,
        }
    }

    /// Other paths retain the usual exact comparison against the original body.
    pub(super) fn matches(&self, rule: &HookFilter) -> Option<bool> {
        let b = self.body;
        let want = rule.equals.as_str();
        let number = |v: &Value| v.as_u64().is_some_and(|n| n.to_string() == want);
        Some(match rule.path.as_str() {
            "event" => self.kind == want,
            "repository" => b["repository"]["full_name"] == want,
            "from" => b["sender"]["login"] == want,
            "branch" => self.branch(want),
            "pull_request" => {
                number(&b["pull_request"]["number"])
                    || (b["pull_request"].is_object()
                        && b["pull_request"].get("number").is_none()
                        && number(&b["number"]))
                    || (b["issue"]["pull_request"].is_object() && number(&b["issue"]["number"]))
                    || self.pulls().any(|p| number(&p["number"]))
            }
            "workflow" => [
                &b["workflow_run"]["name"],
                &b["workflow_run"]["path"],
                &b["workflow"]["name"],
                &b["workflow"]["path"],
                &b["workflow_job"]["workflow_name"],
            ]
            .into_iter()
            .any(|v| v == want),
            "trigger" => b["workflow_run"]["event"] == want,
            "result" => match self.kind {
                "status" => b["state"] == want,
                "deployment_status" => b["deployment_status"]["state"] == want,
                "workflow_run" | "workflow_job" | "check_suite" | "check_run" => {
                    b[self.kind]["conclusion"] == want
                }
                _ => false,
            },
            _ => return None,
        })
    }

    /// CI redeliveries can have new timestamps and new delivery IDs. Only runs and
    /// jobs carry attempt identities. A check suite ID can be reused on a rerun.
    pub(super) fn attempt(&self) -> Option<String> {
        if !matches!(self.kind, "workflow_run" | "workflow_job") {
            return None;
        }
        let run = &self.body[self.kind];
        let repo = self.body["repository"]["id"].as_u64()?;
        let id = run["id"].as_u64()?;
        let attempt = run["run_attempt"].as_u64().unwrap_or(1);
        let action = self.body["action"].as_str()?;
        let result = run["conclusion"].as_str().unwrap_or("");
        if [action, result]
            .iter()
            .any(|s| s.len() > 64 || !s.bytes().all(|b| b.is_ascii_lowercase() || b == b'_'))
        {
            return None;
        }
        Some(format!("github:{}:{repo}:{id}:{attempt}:{action}:{result}", self.kind))
    }
}
