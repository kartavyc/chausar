//! GitHub filter names are views of signed fields. Neither the event header nor an
//! unrelated top-level field can supply a missing branch, workflow, or CI result.
use super::HookFilter;
use super::own::{Change, What};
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
        // Aliases are text views. Use a pointer to compare an original signed field directly.
        let want = rule.equals.as_str().unwrap_or_default();
        let number = |v: &Value| v.as_u64().is_some_and(|n| n.to_string() == want);
        let found = match rule.path.as_str() {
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
        };
        Some(rule.equals.is_string() && found)
    }

    /// The one issue or pull request this is about. They share their numbers in a repository, so a
    /// comment on a pull request is in line with its pushes. CI for several is about none of them.
    pub(super) fn item(&self) -> Option<String> {
        let b = self.body;
        let repo = &b["repository"];
        let place = match (repo["id"].as_u64(), repo["full_name"].as_str()) {
            (Some(id), _) => id.to_string(),
            (None, Some(name)) if !name.is_empty() => name.to_ascii_lowercase(),
            _ => return None,
        };
        let number = if self.kind.starts_with("pull_request") {
            b["pull_request"]["number"].as_u64().or_else(|| b["number"].as_u64())?
        } else if self.kind.starts_with("issue") {
            b["issue"]["number"].as_u64()?
        } else {
            // GitHub also lists pull requests that other repositories have open from this branch.
            let mut all = self
                .pulls()
                .filter(|p| p["base"].get("repo").is_none_or(|base| same_repo(repo, base)))
                .filter_map(|p| p["number"].as_u64());
            let first = all.next()?;
            all.all(|n| n == first).then_some(first)?
        };
        Some(format!("github:{place}#{number}"))
    }

    /// What was just done to an issue or pull request, when that is something Chausar can do too.
    /// A later change to the same comment, review or issue is someone else's doing.
    pub(super) fn change(&self) -> Option<Change> {
        let b = self.body;
        let on = &b[if self.kind.starts_with("pull_request") { "pull_request" } else { "issue" }];
        let new = |tools: &'static [&'static str], thing: &Value| {
            let url = thing["html_url"].as_str().map(str::to_string);
            Some((tools, What::New { id: thing["id"].as_u64()?.to_string(), url }))
        };
        let label = |tools: &'static [&'static str]| {
            let by = b["sender"]["id"].as_u64()?.to_string();
            Some((tools, What::Label { name: b["label"]["name"].as_str()?.to_string(), by }))
        };
        let (tools, what) = match (self.kind, b["action"].as_str()?) {
            ("issue_comment", "created") => new(&["github.comment"], &b["comment"])?,
            ("pull_request_review", "submitted") => new(&["github.review"], &b["review"])?,
            ("issues", "opened") => new(&["github.create_issue"], on)?,
            // An issue can be opened with labels, and each of them is an event of its own.
            ("issues" | "pull_request", "labeled") => label(&["github.add_labels", "github.create_issue"])?,
            ("issues" | "pull_request", "unlabeled") => label(&["github.remove_label"])?,
            _ => return None,
        };
        let repo = b["repository"]["full_name"].as_str()?.to_string();
        Some(Change {
            tools,
            repo,
            number: on["number"].as_u64()?,
            what,
            sender: b["sender"]["id"].as_u64(),
            commit: b["review"]["commit_id"].as_str().map(str::to_string),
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_making_something_or_relabelling_is_a_change_that_chausar_could_have_made() {
        let change = |mut body: Value| {
            body["repository"] = json!({"id": 5, "full_name": "Sample/Shop"});
            body["sender"] = json!({"id": 4242, "login": "asha"});
            Event::read(&body).unwrap().change()
        };
        let comment = |action: &str| json!({"action": action, "issue": {"number": 7, "id": 70}, "comment": {"id": 555, "html_url": "u"}});
        let made = change(comment("created")).unwrap();
        assert_eq!(
            (made.tools, made.repo.as_str(), made.number),
            (&["github.comment"][..], "Sample/Shop", 7)
        );
        assert_eq!(made.what, What::New { id: "555".into(), url: Some("u".into()) });
        assert_eq!(change(comment("edited")), None);
        assert_eq!(change(comment("deleted")), None);

        let review = |action: &str| json!({"action": action, "pull_request": {"number": 7, "id": 70}, "review": {"id": 80}});
        assert_eq!(change(review("submitted")).unwrap().what, What::New { id: "80".into(), url: None });
        assert_eq!(change(review("dismissed")), None);

        let label = |on: &str, action: &str| {
            let mut body = json!({"action": action, "label": {"name": "Needs review"}});
            body[on] = json!({"number": 7, "id": 70});
            change(body)
        };
        let named = What::Label { name: "Needs review".into(), by: "4242".into() };
        assert_eq!(label("issue", "labeled").unwrap().what, named);
        assert_eq!(label("pull_request", "unlabeled").unwrap().tools, ["github.remove_label"]);
        assert_eq!(label("pull_request", "synchronize"), None);
        assert_eq!(change(json!({"action": "opened", "pull_request": {"number": 7, "id": 70}})), None);
    }

    #[test]
    fn an_event_is_about_one_item_or_none() {
        let item = |mut body: Value| {
            body["repository"] = json!({"id": 5, "full_name": "Sample/Shop"});
            Event::read(&body).unwrap().item()
        };
        let seven = Some("github:5#7".to_string());
        assert_eq!(item(json!({"issue": {"number": 7}})), seven);
        // A pull request and the comments on it share a line, whichever event brings them.
        assert_eq!(item(json!({"pull_request": {"number": 7}, "review": {}})), seven);
        assert_eq!(item(json!({"issue": {"number": 7, "pull_request": {}}, "comment": {}})), seven);
        assert_eq!(item(json!({"number": 7, "pull_request": {}})), seven);
        let ci = |pulls: Value| item(json!({"workflow_run": {"pull_requests": pulls}}));
        let of = |repo: u64, n: u64| json!({"number": n, "base": {"repo": {"id": repo}}});
        assert_eq!(ci(json!([of(5, 7), of(5, 7)])), seven);
        assert_eq!(ci(json!([of(6, 9), of(5, 7)])), seven, "another repository's number is not ours");
        assert_eq!(ci(json!([of(5, 7), of(5, 9)])), None);
        assert_eq!(ci(json!([of(6, 9)])), None);
        assert_eq!(ci(json!([])), None);
        assert_eq!(item(json!({"ref": "refs/heads/main", "before": "a", "after": "b"})), None);

        let named = json!({"issue": {"number": 7}, "repository": {"full_name": "Sample/Shop"}});
        assert_eq!(Event::read(&named).unwrap().item().as_deref(), Some("github:sample/shop#7"));
        assert_eq!(Event::read(&json!({"issue": {"number": 7}})).unwrap().item(), None);
    }
}
