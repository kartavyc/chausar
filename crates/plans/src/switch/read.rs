//! What a person reads before a plan is switched on or goes on (docs/design/what-a-yes-covers.md).
//!
//! What is read and what is made start from the same place: the inputs here. Where the operation
//! that makes a part says what it does, the words are its own, so nothing it would do is left out.

use super::parts::{Make, Step};
use crate::plan::body::AgentPart;
use chausar_kernel::policy::{self, Policy, Rule};
use chausar_kernel::shown::{Shown, mark};
use chausar_kernel::{Ctx, Error, Result};
use serde_json::{Value, json};

/// Everything an agent of the plan is made with.
pub fn agent_input(p: &AgentPart) -> Value {
    json!({ "name": p.name.trim(), "role": p.role.trim(), "instructions": p.instructions, "autonomy": "prepare" })
}

/// With what hides in it made visible.
fn marked(mut s: Shown) -> Shown {
    if let Some((display, warning)) = mark(&s.text) {
        (s.display, s.warning) = (Some(display), Some(warning));
    }
    s
}
pub fn all_marked(all: Vec<Shown>) -> Vec<Shown> {
    all.into_iter().map(marked).collect()
}
/// A name or a title, with what hides in it made visible.
pub fn visible(text: &str) -> String {
    mark(text).map_or_else(|| text.trim().to_string(), |(display, _)| display)
}

/// What the operation itself shows before a yes to this call.
pub async fn of_call(c: &Ctx, op: &str, input: &Value) -> Result<Vec<Shown>> {
    let o = c.k.ops().get(op).ok_or_else(|| Error::not_found("operation", op))?;
    Ok(all_marked(o.try_shown(c, input).await?))
}

/// All that a part is made with.
pub async fn of_step(c: &Ctx, s: &Step) -> Result<Vec<Shown>> {
    let out = match &s.make {
        // Its own list is made with the playbook's answers.
        Make::Playbook { .. } => vec![],
        Make::Agent(p) => return of_call(c, "agents.create", &agent_input(p)).await,
        Make::Workflow(p) => {
            let mut out = vec![Shown::new("What it does", p.does.trim())];
            // Read with the plan's own names for its agents, which have no id yet.
            let read = c.call("workflows.validate", json!({ "definition": p.definition })).await?;
            let steps: Vec<&str> =
                read["reads"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
            out.push(Shown::new("Steps", steps.join("\n")));
            out
        }
        Make::Routine(p) => vec![Shown::new("What it is asked", p.asks.trim())],
        Make::Dashboard(p) => {
            let all = c.call("dashboards.templates", json!({})).await?;
            let t = all.as_array().into_iter().flatten().find(|t| t["id"] == json!(p.template));
            let t = t.ok_or_else(|| Error::not_found("template", &p.template))?;
            let mut lines = vec![t["description"].as_str().unwrap_or_default().to_string()];
            let pages = t["doc"]["pages"].as_array().into_iter().flatten();
            let widgets = pages.flat_map(|p| p["widgets"].as_array().into_iter().flatten());
            lines.extend(widgets.filter_map(|w| w["title"].as_str().map(str::to_string)));
            lines.retain(|l| !l.is_empty());
            if lines.is_empty() { vec![] } else { vec![Shown::new("Shows", lines.join("\n"))] }
        }
        Make::FirstTask(p) => vec![
            Shown::new("What it is asked", p.brief.trim()),
            Shown::new("What comes out", p.outcome.trim()),
        ],
        Make::Task(p) => {
            let mut out = vec![Shown::new("What it is asked", p.brief.trim())];
            out.extend(p.by.as_ref().map(|d| Shown::new("Due", d.trim())));
            out
        }
    };
    Ok(all_marked(out))
}

/// A routine as it is now, which is what would go on. Where its words are no longer the plan's, both
/// are shown. `who` is the name of its agent: an id tells a person nothing.
pub fn of_routine(now: &Value, plans: Option<&str>, who: &str) -> Vec<Shown> {
    let named = |l: &str| match now["do"]["agent_id"].as_str() {
        Some(id) => l.replace(id, who),
        None => l.to_string(),
    };
    let lines = now["reads"].as_array().into_iter().flatten().filter_map(Value::as_str).map(named);
    let lines: Vec<String> = lines.collect();
    let mut out = vec![];
    let asks = now["do"]["prompt"].as_str().unwrap_or_default().trim();
    if let Some(was) = plans.map(str::trim).filter(|w| *w != asks) {
        out.push(Shown::change("Changed since the plan was written", was, asks));
    }
    // It only asks somebody something at its times: said as when the plan was switched on. Whatever
    // else it does now, looking at something first or running an operation, is said in full.
    if lines.len() == 2 && !asks.is_empty() {
        if out.is_empty() {
            out.push(Shown::new("What it is asked", asks));
        }
    } else {
        out.push(Shown::new("What it does", lines.join("\n")));
    }
    all_marked(out)
}

/// A standing permission that holds for whoever works here, said from the rule and not from its
/// title, which is whatever its author wrote.
pub fn of_rule(c: &Ctx, p: &Policy) -> Result<Vec<Shown>> {
    let ws = c.workspace()?.to_string();
    Ok(all_marked(c.read(|db| Ok(policy::in_full(&c.k, db, &ws, p.rule, &p.scope, &p.limits)))?))
}
/// The permissions that let the plan's agents, or the lead when it works for the plan, do something
/// without asking.
pub fn rules(c: &Ctx, lead: Option<&str>) -> Result<Vec<Policy>> {
    let ws = c.workspace()?.to_string();
    let all = c.read(|db| policy::list(db, &ws))?;
    let holds = |p: &Policy| {
        let for_all = p.scope.agent_ids.is_empty() && p.scope.workflow_ids.is_empty();
        p.enabled
            && p.rule == Rule::Allow
            && (for_all || lead.is_some_and(|l| p.scope.agent_ids.iter().any(|a| a == l)))
    };
    Ok(all.into_iter().filter(holds).collect())
}
