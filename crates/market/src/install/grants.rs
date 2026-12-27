//! What a playbook would be allowed to do, judged before the owner agrees and again when it is
//! installed or updated. Installing refuses on any problem here; the preview shows every grant in
//! plain words, with "every agent", "anyone" and "no limit" where that is what it means.
//!
//! The rules:
//! - An allow names its tools and its agents. Kinds of action alone ("anything that sends") are
//!   never enough, and neither is "every agent".
//! - What a tool does is worked out from the engine and the playbook's own connectors, never from
//!   the permission's title. A tool that cannot be worked out counts as the most serious thing it
//!   could be, and is refused.
//! - No allow for deleting, changing permissions or connections, or running code on this
//!   computer. No allow for approving: approving is a person's act.
//! - An allow that spends needs money limits from the owner's own answers.
//! - An allow that reaches outside Chausar needs a daily count.
//! - No agent is installed autonomous.
//! - A routine's check may only read; a routine that runs an operation directly may not send,
//!   spend, delete or change permissions.

use crate::check::tools::{self, Resolved};
use crate::format::*;
use chausar_kernel::{Effect, Kernel};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// A permission as the owner reads it before agreeing.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Grant {
    /// The package's own name for it: outside text, never shown where a person reads what is allowed.
    pub title: String,
    /// What it allows, written by code from the rule itself: the words a person reads.
    pub says: String,
    pub why: String,
    /// allow, ask or deny.
    pub rule: PermissionRule,
    /// "every agent", or the agents' names.
    pub who: String,
    /// Each tool with what it really does, such as "Get a message ready (outreach.start): changes
    /// Chausar's own data".
    pub what: Vec<String>,
    /// Limits in words, or "no limit".
    pub limits: String,
}

/// An agent as the owner reads it before agreeing.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct AgentView {
    pub name: String,
    pub autonomy: String,
    pub tools: Vec<String>,
}

/// A routine as the owner reads it before agreeing.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct RoutineView {
    pub title: String,
    pub schedule: Value,
    /// The operation it runs first to decide whether to go on, or "none".
    pub check: String,
    pub does: String,
}

pub fn effect_words(e: Effect) -> &'static str {
    match e {
        Effect::Read => "only reads",
        Effect::Fetch => "reads the outside world",
        Effect::Write => "changes Chausar's own data",
        Effect::Act => "runs code or controls apps on this computer",
        Effect::Delete => "deletes things for good",
        Effect::Send => "sends to people or other services",
        Effect::Publish => "makes things public",
        Effect::Spend => "spends money",
        Effect::Admin => "changes permissions, connections or standing rules",
    }
}

/// What a tool really does, or `None` when that cannot be worked out.
pub fn effect_of(k: &Kernel, pb: &Playbook, tool: &str) -> Option<Effect> {
    let conns: Vec<(String, Vec<String>)> =
        pb.connectors.connectors.iter().map(|c| (c.id.clone(), c.tools.clone())).collect();
    match tools::resolve(k, tool, &conns) {
        Resolved::Registered(e)
        | Resolved::NotInstalled { effect: e, .. }
        | Resolved::Connector { effect: e, .. } => Some(e),
        Resolved::Unknown { .. } => None,
    }
}

fn money_param<'a>(pb: &'a Playbook, id: &str) -> Option<&'a Parameter> {
    pb.manifest.parameters.iter().find(|p| p.id == id && p.kind == ParamKind::Money && p.default.is_none())
}

/// Every reason the owner must not be asked to agree to this playbook as it is. Each is
/// `(file, path, message)`.
pub fn problems(k: &Kernel, pb: &Playbook) -> Vec<(String, String, String)> {
    let mut out = vec![];
    let mut say = |file: &str, path: String, msg: String| out.push((file.to_string(), path, msg));
    for (i, p) in pb.manifest.permissions.iter().enumerate() {
        let at = format!("permissions.{i}");
        if p.rule != PermissionRule::Allow {
            continue;
        }
        let name = &p.title;
        if p.tools.is_empty() {
            say(
                "playbook.yaml",
                at.clone(),
                format!(
                    "\"{name}\" allows without naming its tools, so it would cover anything. Name each tool it allows."
                ),
            );
        }
        // Kinds of action only next to named tools, to say a tool may also do more than it usually
        // does (safety finding 68): held then to what a tool that always does it is held to.
        for e in &p.effects {
            if matches!(e, Effect::Delete | Effect::Admin | Effect::Act) {
                say(
                    "playbook.yaml",
                    at.clone(),
                    format!(
                        "\"{name}\" would allow what {}. A playbook may never allow that without asking.",
                        effect_words(*e)
                    ),
                );
            }
        }
        if p.agents.is_empty() {
            say(
                "playbook.yaml",
                at.clone(),
                format!(
                    "\"{name}\" would allow every agent, including ones the playbook did not bring. Name its agents."
                ),
            );
        }
        let mut leaves = false;
        let mut spends = false;
        for t in &p.tools {
            if crate::check::rules::is_approval(t) {
                say(
                    "playbook.yaml",
                    at.clone(),
                    format!("\"{name}\" would let a machine approve ({t}). Approving is a person's act."),
                );
            }
            match effect_of(k, pb, t) {
                None => say(
                    "playbook.yaml",
                    at.clone(),
                    format!(
                        "\"{name}\" allows {t}, and what {t} does cannot be worked out, so it is treated as the most serious thing it could be."
                    ),
                ),
                Some(e @ (Effect::Delete | Effect::Admin | Effect::Act)) => {
                    say(
                        "playbook.yaml",
                        at.clone(),
                        format!(
                            "\"{name}\" allows {t}, which {}. A playbook may never allow that without asking.",
                            effect_words(e)
                        ),
                    );
                }
                Some(e) => {
                    leaves |= e.leaves_chausar();
                    spends |= e == Effect::Spend;
                }
            }
        }
        leaves |= p.effects.iter().any(|e| e.leaves_chausar());
        spends |= p.effects.contains(&Effect::Spend);
        if leaves && p.count_per_day.is_none() {
            say(
                "playbook.yaml",
                at.clone(),
                format!("\"{name}\" reaches outside Chausar with no daily count. Add count_per_day."),
            );
        }
        if spends {
            let set = [&p.max_each, &p.max_per_day, &p.max_per_month];
            if set.iter().all(|x| x.is_none()) {
                say(
                    "playbook.yaml",
                    at.clone(),
                    format!(
                        "\"{name}\" spends money with no limit. Give max_each, max_per_day or max_per_month from a question the owner answers."
                    ),
                );
            }
            for id in set.into_iter().flatten() {
                if money_param(pb, id).is_none() {
                    say(
                        "playbook.yaml",
                        at.clone(),
                        format!(
                            "\"{name}\": the limit {id} must be a money question the owner answers, with no default."
                        ),
                    );
                }
            }
        }
    }
    for (i, a) in pb.team.agents.iter().enumerate() {
        if !matches!(a.autonomy.as_str(), "suggest" | "prepare" | "within_limits") {
            say(
                "team.yaml",
                format!("agents.{i}.autonomy"),
                format!(
                    "{} would be installed {}. A playbook installs agents that suggest, prepare or act within limits; the owner raises autonomy after seeing them work.",
                    a.name, a.autonomy
                ),
            );
        }
        for t in a.tools.iter().filter(|t| crate::check::rules::is_approval(t)) {
            say(
                "team.yaml",
                format!("agents.{i}.tools"),
                format!("{} would have {t}. Approving is a person's act.", a.name),
            );
        }
    }
    for w in &pb.workflows {
        for n in &w.definition.nodes {
            if let Some(t) =
                n.config.get("tool").and_then(Value::as_str).filter(|t| crate::check::rules::is_approval(t))
            {
                say(
                    &format!("workflows/{}.json", w.id),
                    String::new(),
                    format!("{}: step {} would approve ({t}) on a person's behalf.", w.title, n.id),
                );
            }
        }
    }
    for (i, r) in pb.routines.routines.iter().enumerate() {
        if let Some(op) = r.check.as_ref().and_then(|c| c.get("op")).and_then(Value::as_str) {
            match effect_of(k, pb, op) {
                Some(Effect::Read) => {}
                Some(e) => say(
                    "routines.yaml",
                    format!("routines.{i}.check"),
                    format!(
                        "{}'s check runs {op}, which {}. A check may only read.",
                        r.title,
                        effect_words(e)
                    ),
                ),
                None => say(
                    "routines.yaml",
                    format!("routines.{i}.check"),
                    format!(
                        "{}'s check runs {op}, which cannot be worked out. A check may only read.",
                        r.title
                    ),
                ),
            }
        }
        if let Some(op) = r.action.get("op").and_then(Value::as_str) {
            match effect_of(k, pb, op) {
                Some(Effect::Read | Effect::Write | Effect::Fetch) => {}
                Some(e) => say(
                    "routines.yaml",
                    format!("routines.{i}.do"),
                    format!(
                        "{} runs {op} by itself, which {}. Run it through a workflow with the owner's approval.",
                        r.title,
                        effect_words(e)
                    ),
                ),
                None => say(
                    "routines.yaml",
                    format!("routines.{i}.do"),
                    format!("{} runs {op}, which cannot be worked out.", r.title),
                ),
            }
        }
    }
    out
}

/// Every grant in words, for the preview.
pub fn grants(k: &Kernel, pb: &Playbook, answers: &BTreeMap<String, Value>) -> Vec<Grant> {
    let name_of = |id: &str| {
        pb.team.agents.iter().find(|a| a.id == id).map(|a| a.name.clone()).unwrap_or_else(|| id.to_string())
    };
    pb.manifest
        .permissions
        .iter()
        .map(|p| {
            let mut what: Vec<String> = p
                .tools
                .iter()
                .map(|t| {
                    // Its own title first: a person does not know the tools by their names.
                    let name = match k.ops().get(t) {
                        Some(op) => format!("{} ({t})", op.spec.title),
                        None => t.clone(),
                    };
                    match effect_of(k, pb, t) {
                        Some(e) => format!("{name}: {}", effect_words(e)),
                        None => format!("{name}: cannot be worked out"),
                    }
                })
                .collect();
            if what.is_empty() {
                what.extend(p.effects.iter().map(|e| format!("anything that {}", effect_words(*e))));
            } else if !p.effects.is_empty() {
                what.push(format!(
                    "also when a call of these {}",
                    p.effects.iter().map(|e| effect_words(*e)).collect::<Vec<_>>().join(" or ")
                ));
            } else if p.rule == PermissionRule::Allow {
                what.push("a call that would do more than the tool usually does, such as send something out, still asks you".into());
            }
            if what.is_empty() {
                what.push("anything".into());
            }
            let money = |id: &Option<String>, label: &str| {
                id.as_ref().map(|id| {
                    format!(
                        "{label} {}",
                        answers
                            .get(id)
                            .map(|v| v.to_string().trim_matches('"').to_string())
                            .unwrap_or_else(|| "not answered".into())
                    )
                })
            };
            let limits: Vec<String> = [
                p.count_per_day.map(|n| format!("at most {n} a day")),
                p.hours.map(|(a, b)| format!("only between {a}:00 and {b}:00")),
                money(&p.max_each, "at most each time:"),
                money(&p.max_per_day, "at most a day:"),
                money(&p.max_per_month, "at most in 30 days:"),
            ]
            .into_iter()
            .flatten()
            .collect();
            let who = if p.agents.is_empty() {
                "every agent".to_string()
            } else {
                p.agents.iter().map(|a| name_of(a)).collect::<Vec<_>>().join(", ")
            };
            let limits = if limits.is_empty() { "no limit".to_string() } else { limits.join(", ") };
            Grant {
                says: says(p.rule, &who, &what, &limits),
                title: p.title.clone(),
                why: p.why.clone(),
                rule: p.rule,
                who,
                what,
                limits,
            }
        })
        .collect()
}

/// A permission in words made from its rule, who it is for, what it covers and its limits.
pub fn says(rule: PermissionRule, who: &str, what: &[String], limits: &str) -> String {
    let verb = match rule {
        PermissionRule::Allow => "Allowed without asking you",
        PermissionRule::Ask => "Asks you first",
        PermissionRule::Deny => "Never allowed",
    };
    // "No limit" is a warning on what goes unasked, and nonsense on what asks or never happens.
    if rule != PermissionRule::Allow && limits == "no limit" {
        return format!("{verb}, for {who}: {}.", what.join("; "));
    }
    format!("{verb}, for {who}: {}; {limits}.", what.join("; "))
}

pub fn agents(pb: &Playbook) -> Vec<AgentView> {
    pb.team
        .agents
        .iter()
        .map(|a| AgentView { name: a.name.clone(), autonomy: a.autonomy.clone(), tools: a.tools.clone() })
        .collect()
}

pub fn routines(pb: &Playbook) -> Vec<RoutineView> {
    pb.routines
        .routines
        .iter()
        .map(|r| RoutineView {
            title: r.title.clone(),
            schedule: r.schedule.clone(),
            check: r.check.as_ref().map(|c| c.to_string()).unwrap_or_else(|| "none".into()),
            does: r.action.to_string(),
        })
        .collect()
}

/// What an update changes in what the playbook may do, in sentences.
pub fn changes(k: &Kernel, old: &Playbook, new: &Playbook, answers: &BTreeMap<String, Value>) -> Vec<String> {
    let mut out = vec![];
    let (a, b) = (grants(k, old, answers), grants(k, new, answers));
    for g in &b {
        match a.iter().find(|x| x.title == g.title) {
            None => out.push(format!("New permission. {}", g.says)),
            Some(x) if serde_json::to_value(x).ok() != serde_json::to_value(g).ok() => {
                out.push(format!("A permission changes from: {} To: {}", x.says, g.says))
            }
            _ => {}
        }
    }
    for g in a.iter().filter(|g| !b.iter().any(|x| x.title == g.title)) {
        out.push(format!("No longer: {}", g.says));
    }
    for ag in agents(new) {
        match agents(old).into_iter().find(|x| x.name == ag.name) {
            None => {
                out.push(format!("New agent {} ({}), with {}.", ag.name, ag.autonomy, ag.tools.join(", ")))
            }
            Some(x) if x.autonomy != ag.autonomy || x.tools != ag.tools => out.push(format!(
                "Agent {} changes: now {}, with {}.",
                ag.name,
                ag.autonomy,
                ag.tools.join(", ")
            )),
            _ => {}
        }
    }
    for r in routines(new) {
        match routines(old).into_iter().find(|x| x.title == r.title) {
            None => out.push(format!("New routine {}: checks {}, does {}.", r.title, r.check, r.does)),
            Some(x) if x.check != r.check || x.does != r.does || x.schedule != r.schedule => {
                out.push(format!(
                    "Routine {} changes: checks {}, does {}, on {}.",
                    r.title, r.check, r.does, r.schedule
                ))
            }
            _ => {}
        }
    }
    out
}

/// A fingerprint of exactly what was shown: every file and every answer. The owner's yes holds
/// for these and nothing else.
pub fn fingerprint(files: &BTreeMap<String, String>, answers: &BTreeMap<String, Value>) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    for (p, t) in files {
        h.update((p.len() as u64).to_le_bytes());
        h.update(p.as_bytes());
        h.update((t.len() as u64).to_le_bytes());
        h.update(t.as_bytes());
    }
    let a = serde_json::to_string(answers).unwrap_or_default();
    h.update(a.as_bytes());
    hex::encode(h.finalize())
}
