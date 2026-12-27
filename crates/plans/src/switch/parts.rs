//! What a plan's parts come to: the steps of switching it on, in order, and the checks that each can
//! really be made, done while the plan is written and not when it is switched on.

use super::Made;
use crate::plan::body::{
    AgentPart, Body, DashboardPart, FirstTask, Parts, RoutinePart, TaskPart, WorkflowPart,
};
use chausar_kernel::{Code, Ctx, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "PlanPartKind")]
pub enum Kind {
    Playbook,
    Agent,
    Workflow,
    Routine,
    Dashboard,
    Task,
    /// The first piece of work, which starts at once.
    FirstTask,
}
/// What one step makes, with everything it needs. Kept as the person saw it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "make", rename_all = "snake_case")]
pub enum Make {
    Playbook { id: String, path: String, answers: BTreeMap<String, Value>, fingerprint: String },
    Agent(AgentPart),
    Workflow(WorkflowPart),
    Routine(RoutinePart),
    Dashboard(DashboardPart),
    Task(TaskPart),
    FirstTask(FirstTask),
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Step {
    /// Stable for one part of the plan, whatever its place in it.
    pub key: String,
    pub title: String,
    pub make: Make,
}
impl Step {
    pub fn kind(&self) -> Kind {
        match &self.make {
            Make::Playbook { .. } => Kind::Playbook,
            Make::Agent(_) => Kind::Agent,
            Make::Workflow(_) => Kind::Workflow,
            Make::Routine(_) => Kind::Routine,
            Make::Dashboard(_) => Kind::Dashboard,
            Make::Task(_) => Kind::Task,
            Make::FirstTask(_) => Kind::FirstTask,
        }
    }
}
/// The key of a part, the same however its name is spaced or capitalised. A hash, so that a name that
/// is forgotten elsewhere is not left here.
pub fn key(kind: &str, name: &str) -> String {
    format!("{kind}:{}", &hex::encode(Sha256::digest(crate::words::flat(name)))[..16])
}

/// The plan's own parts in the order they are made: who works, what they follow, when they are asked,
/// what there is to look at, and then the work itself.
pub fn steps(b: &Body) -> Vec<Step> {
    let p = &b.parts;
    let step = |kind: &str, title: &str, make: Make| Step {
        key: key(kind, title),
        title: title.trim().into(),
        make,
    };
    let mut out: Vec<Step> = vec![];
    out.extend(p.agents.iter().map(|a| step("agent", &a.name, Make::Agent(a.clone()))));
    out.extend(p.workflows.iter().map(|w| step("workflow", &w.title, Make::Workflow(w.clone()))));
    out.extend(p.routines.iter().map(|r| step("routine", &r.title, Make::Routine(r.clone()))));
    out.extend(p.dashboards.iter().map(|d| step("dashboard", &d.title, Make::Dashboard(d.clone()))));
    // There is one first piece of work in the life of a plan, whatever it is called later.
    out.extend(b.first_task.iter().map(|t| Step {
        key: "first".into(),
        title: t.title.trim().into(),
        make: Make::FirstTask(t.clone()),
    }));
    out.extend(p.tasks.iter().map(|t| step("task", &t.title, Make::Task(t.clone()))));
    out
}
/// Those that are not there yet.
pub fn new(b: &Body, made: &[Made]) -> Vec<Step> {
    steps(b).into_iter().filter(|s| !made.iter().any(|m| m.key == s.key)).collect()
}

/// The lead agent's or a plan's agent's name put in where a definition names it as `agent:<name>`.
pub fn named(v: &Value, put: &dyn Fn(&str) -> Option<String>) -> Value {
    match v {
        Value::String(s) => match s.strip_prefix("agent:").and_then(|n| put(n.trim())) {
            Some(id) => json!(id),
            None => v.clone(),
        },
        Value::Array(a) => Value::Array(a.iter().map(|x| named(x, put)).collect()),
        Value::Object(m) => {
            Value::Object(m.iter().map(|(k, x)| (k.clone(), named(x, put))).collect::<Map<_, _>>())
        }
        _ => v.clone(),
    }
}

fn there(c: &Ctx, op: &str) -> bool {
    c.k.ops().get(op).is_some()
}
/// Everything about the parts that would make switching on fail, in words for whoever wrote them.
pub async fn check(c: &Ctx, p: &Parts, before: &Parts, wrong: &mut Vec<String>) -> Result<()> {
    let n = p.agents.len() + p.workflows.len() + p.routines.len() + p.dashboards.len() + p.tasks.len();
    if n > 20 || p.agents.len() > 5 {
        wrong.push("Parts: start smaller. Up to five agents and twenty parts in all.".into());
    }
    let names = (p.agents.iter().map(|a| ("agent", &a.name)))
        .chain(p.workflows.iter().map(|w| ("workflow", &w.title)))
        .chain(p.routines.iter().map(|r| ("routine", &r.title)))
        .chain(p.dashboards.iter().map(|d| ("dashboard", &d.title)))
        .chain(p.tasks.iter().map(|t| ("task", &t.title)));
    let mut seen = BTreeSet::new();
    for (kind, name) in names {
        if name.trim().is_empty() {
            wrong.push(format!("Parts: every {kind} needs a name."));
        } else if !seen.insert(key(kind, name)) {
            wrong.push(format!("Parts: the {kind} \"{name}\" is there twice."));
        }
    }
    for a in p.agents.iter().filter(|a| !before.agents.contains(a)) {
        if ["you", "chausar"].contains(&a.name.trim().to_lowercase().as_str()) {
            wrong.push(format!("The agent {}: give it another name.", a.name));
        }
        if a.role.trim().is_empty() || a.instructions.split_whitespace().count() < 8 {
            wrong.push(format!("The agent {}: say what its job is and how it should do it.", a.name));
        }
        if a.instructions.chars().count() > 4000 {
            wrong.push(format!(
                "The agent {}: its instructions are too long to be read before saying yes.",
                a.name
            ));
        }
    }
    for r in p.routines.iter().filter(|r| !before.routines.contains(r)) {
        if r.asks.trim().is_empty() {
            wrong.push(format!("The routine {}: say what the agent is asked.", r.title));
        }
        if there(c, "routines.schedule_preview")
            && let Err(e) = c.call("routines.schedule_preview", json!({ "cron": r.cron })).await
        {
            wrong.push(format!("The routine {}: {} {}", r.title, e.message, e.recovery.unwrap_or_default()));
        }
    }
    if p.dashboards.iter().any(|d| !before.dashboards.contains(d)) {
        let all = if there(c, "dashboards.templates") {
            c.call("dashboards.templates", json!({})).await?
        } else {
            Value::Null
        };
        let ids: Vec<&str> = all.as_array().into_iter().flatten().filter_map(|t| t["id"].as_str()).collect();
        for d in p.dashboards.iter().filter(|d| !ids.contains(&d.template.as_str())) {
            wrong.push(format!(
                "The dashboard {}: there is no template {}. Use one of {}.",
                d.title,
                d.template,
                ids.join(", ")
            ));
        }
    }
    for w in p.workflows.iter().filter(|w| !before.workflows.contains(w)) {
        workflow(c, w, p, wrong).await?;
    }
    for x in p.connections.iter().filter(|x| !before.connections.contains(x)) {
        if x.why.trim().is_empty() {
            wrong.push(format!("The connection {}: say what it is needed for.", x.connector));
        }
        if there(c, "connectors.get")
            && let Err(e) = c.call("connectors.get", json!({ "id": x.connector })).await
            && matches!(e.code, Code::NotFound | Code::InvalidInput)
        {
            wrong.push(format!(
                "The connection {}: there is none called that. Take the id from connectors.list.",
                x.connector
            ));
        }
    }
    Ok(())
}
/// A workflow must be one that could go live, apart from what is only there once the plan is on.
async fn workflow(c: &Ctx, w: &WorkflowPart, p: &Parts, wrong: &mut Vec<String>) -> Result<()> {
    if !there(c, "workflows.validate") {
        return Ok(());
    }
    let lead = c.call("agents.lead", json!({})).await?["id"].clone();
    // The plan's agents do not exist yet; the lead stands in for them while it is checked.
    let put = |n: &str| {
        let known =
            n.eq_ignore_ascii_case("chausar") || p.agents.iter().any(|a| a.name.eq_ignore_ascii_case(n));
        known.then(|| lead.as_str().unwrap_or_default().to_string())
    };
    let def = named(&Value::Object(w.definition.clone()), &put);
    match c.call("workflows.validate", json!({ "definition": def })).await {
        Err(e) => wrong.push(format!("The workflow {}: {}", w.title, e.message)),
        Ok(v) => {
            let bad = v["problems"].as_array().into_iter().flatten().filter(|x| x["severity"] == "error");
            let say = |x: &Value| {
                format!(
                    "{} {}",
                    x["message"].as_str().unwrap_or_default(),
                    x["fix"].as_str().unwrap_or_default()
                )
            };
            let all: Vec<String> = bad.take(6).map(say).collect();
            if !all.is_empty() {
                wrong.push(format!("The workflow {}: {}", w.title, all.join(" ")));
            }
        }
    }
    Ok(())
}
