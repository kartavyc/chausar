//! What installing a playbook will create, as owners' operations with inputs, in order. The same
//! plan is shown as the preview, executed by the install job, and reversed by undo.

use crate::check::tools::{self, Resolved};
use crate::format::*;
use crate::runtime;
use chausar_kernel::{Effect, Kernel};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Item {
    /// Stable across versions: `agent:collector`, `workflow:weekly-review`.
    pub key: String,
    pub kind: ItemKind,
    pub title: String,
    /// One line for the preview.
    pub summary: String,
    pub op: String,
    /// The input, with `$ref:<key>` for ids created by earlier items and `$installation` for this
    /// installation's id.
    pub input: Value,
    /// Module that owns the operation, when this engine lacks it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub missing_module: Option<String>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ItemKind {
    ObjectType,
    Skill,
    Agent,
    Workflow,
    Routine,
    Dashboard,
    Permission,
}
impl ItemKind {
    /// How to switch it on at activation, and off when paused.
    pub fn activation(self) -> Option<(&'static str, &'static str)> {
        match self {
            ItemKind::Workflow => Some(("workflows.publish", "workflows.pause")),
            ItemKind::Routine => Some(("routines.resume", "routines.pause")),
            _ => None,
        }
    }
    /// How to take it away on undo or remove. Object types stay: they may hold records.
    pub fn removal(self) -> Option<&'static str> {
        match self {
            ItemKind::ObjectType => None,
            ItemKind::Skill => Some("skills.remove"),
            ItemKind::Agent => Some("agents.archive"),
            ItemKind::Workflow => Some("workflows.archive"),
            ItemKind::Routine => Some("routines.remove"),
            ItemKind::Dashboard => Some("dashboards.archive"),
            ItemKind::Permission => Some("permissions.remove"),
        }
    }
}

/// A permission as the owner sees it before agreeing.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct AskedPermission {
    pub title: String,
    pub why: String,
    pub rule: PermissionRule,
    pub tools: Vec<String>,
    pub agents: Vec<String>,
    pub limits: Vec<String>,
}
/// A tool an agent or workflow will use that reaches outside Chausar.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct OutsideAction {
    pub tool: String,
    pub effect: Effect,
    pub used_by: Vec<String>,
    /// What happens with the default rules: asked every time unless a permission says otherwise.
    pub asks: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Connection {
    pub connector: String,
    pub title: String,
    pub why: String,
    pub manual: String,
    pub optional: bool,
    /// Connected already, not connected, or unknown when the connect module is missing.
    pub status: String,
    /// The operation and input that starts connecting it.
    pub connect: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Plan {
    pub playbook: String,
    pub version: String,
    pub items: Vec<Item>,
    pub permissions: Vec<AskedPermission>,
    pub outside: Vec<OutsideAction>,
    pub connections: Vec<Connection>,
    /// Parameters still unanswered.
    pub unanswered: Vec<String>,
    pub first_delivery: Vec<String>,
    /// Modules whose operations are missing in this engine, so these items cannot be created yet.
    pub missing_modules: Vec<String>,
    pub economics: Vec<runtime::EconomicsLine>,
    /// Every permission in plain words: who, what each tool really does, and its limits.
    pub grants: Vec<super::grants::Grant>,
    /// Each agent with its autonomy and tools.
    pub agents: Vec<super::grants::AgentView>,
    /// Each routine with its schedule, check and action.
    pub routines: Vec<super::grants::RoutineView>,
    /// Why this playbook cannot be installed as it is. Installing refuses while any remain.
    pub refusals: Vec<String>,
}

fn origin(pb: &Playbook) -> String {
    format!("playbook:{}", pb.manifest.id)
}
fn needs(k: &Kernel, op: &str) -> Option<String> {
    if k.ops().get(op).is_some() { None } else { Some(tools::module_of(op).unwrap_or("unknown").to_string()) }
}

/// Owner's answers checked against the parameters: present when required, right kind.
pub fn answers_problems(pb: &Playbook, answers: &BTreeMap<String, Value>) -> (Vec<String>, Vec<String>) {
    let (mut missing, mut wrong) = (vec![], vec![]);
    for p in &pb.manifest.parameters {
        let v = answers.get(&p.id).or(p.default.as_ref());
        match v {
            None | Some(Value::Null) => {
                if p.required {
                    missing.push(p.id.clone());
                }
            }
            Some(v) => {
                let ok = match p.kind {
                    ParamKind::Money
                    | ParamKind::Number
                    | ParamKind::Integer
                    | ParamKind::Percent
                    | ParamKind::Hours => runtime::number(v).is_some_and(|n| n.0 >= 0),
                    ParamKind::Boolean => v.is_boolean(),
                    ParamKind::Select => v.as_str().is_some_and(|s| p.options.iter().any(|o| o == s)),
                    ParamKind::Email => v.as_str().is_some_and(|s| s.contains('@') && s.contains('.')),
                    _ => v.as_str().is_some_and(|s| !s.trim().is_empty()),
                };
                if !ok {
                    wrong.push(p.id.clone());
                }
            }
        }
    }
    (missing, wrong)
}

/// Build the plan. `answers` are the owner's; nothing here calls an operation.
pub fn plan(k: &Kernel, pb: &Playbook, answers: &BTreeMap<String, Value>) -> Plan {
    let o = origin(pb);
    let mut items = Vec::new();
    let mut push = |key: String, kind: ItemKind, title: String, summary: String, op: &str, input: Value| {
        items.push(Item { key, kind, title, summary, op: op.into(), missing_module: needs(k, op), input });
    };
    for t in &pb.objects.types {
        let (input, notes) = super::types::type_save(t, &o);
        let mut summary = format!(
            "A record type with {} fields{}",
            t.fields.len(),
            if t.states.is_some() { " and stages" } else { "" }
        );
        if !notes.is_empty() {
            summary.push_str(". ");
            summary.push_str(&notes.join(" "));
        }
        push(
            format!("type:{}", t.name),
            ItemKind::ObjectType,
            t.title.clone(),
            summary,
            "objects.type_save",
            input,
        );
    }
    for s in &pb.skills {
        push(
            format!("skill:{}", s.id),
            ItemKind::Skill,
            s.name.clone(),
            s.description.clone(),
            "skills.save",
            json!({"name": s.name, "description": s.description, "body": s.body, "origin": o,
                   "files": s.files.iter().map(|(path, text)| json!({"path": path, "text": text})).collect::<Vec<_>>()}),
        );
    }
    for a in &pb.team.agents {
        let path = if a.instructions.starts_with("instructions/") {
            a.instructions.clone()
        } else {
            format!("instructions/{}", a.instructions)
        };
        push(
            format!("agent:{}", a.id),
            ItemKind::Agent,
            a.name.clone(),
            a.role.clone(),
            "agents.create",
            json!({
                "name": a.name, "role": a.role,
                "description": a.responsibilities.join(" "),
                "instructions": pb.files.get(&path).cloned().unwrap_or_default(),
                "tools": a.tools, "skills": a.skills.iter().map(|s| format!("$ref:skill:{s}")).collect::<Vec<_>>(),
                "autonomy": a.autonomy,
                "avatar": a.icon.as_ref().map(|i| json!({"icon": i, "color": a.color})),
                "origin": o,
            }),
        );
    }
    for w in &pb.workflows {
        let mut def = serde_json::to_value(&w.definition).unwrap_or(Value::Null);
        if let Some(nodes) = def.get_mut("nodes").and_then(|n| n.as_array_mut()) {
            for n in nodes {
                if let Some(a) = n.pointer("/config/agent_id").and_then(|v| v.as_str()).map(str::to_string) {
                    n["config"]["agent_id"] = json!(format!("$ref:agent:{a}"));
                }
            }
        }
        // Steps reach the installation as {{ settings.playbook }}.
        if !def.get("settings").is_some_and(Value::is_object) {
            def["settings"] = json!({});
        }
        if !def["settings"].get("values").is_some_and(Value::is_object) {
            def["settings"]["values"] = json!({});
        }
        def["settings"]["values"]["playbook"] = json!("$installation");
        // And the owner's answers, as {{ settings.params.<id> }}.
        let given: serde_json::Map<String, Value> = pb
            .manifest
            .parameters
            .iter()
            .filter_map(|p| answers.get(&p.id).or(p.default.as_ref()).map(|v| (p.id.clone(), v.clone())))
            .collect();
        def["settings"]["values"]["params"] = Value::Object(given);
        push(
            format!("workflow:{}", w.id),
            ItemKind::Workflow,
            w.title.clone(),
            if w.summary.is_empty() {
                format!("{} steps", w.definition.nodes.len())
            } else {
                w.summary.clone()
            },
            "workflows.save",
            json!({"title": w.title, "definition": def, "origin": o}),
        );
    }
    let given: Map<String, Value> = runtime::sample_answers(pb, answers)
        .into_iter()
        .filter(|(k, _)| {
            answers.contains_key(k)
                || pb.manifest.parameters.iter().any(|p| &p.id == k && p.default.is_some())
        })
        .collect();
    for r in &pb.routines.routines {
        let mut action = r.action.clone();
        if let Some(a) = action.get("agent").and_then(|v| v.as_str()).map(str::to_string) {
            action = json!({"agent_id": format!("$ref:agent:{a}"), "prompt": action.get("prompt")});
        } else if let Some(w) = action.get("workflow").and_then(|v| v.as_str()).map(str::to_string) {
            action = json!({"workflow_id": format!("$ref:workflow:{w}"), "input": action.get("input")});
        }
        push(
            format!("routine:{}", r.id),
            ItemKind::Routine,
            r.title.clone(),
            r.why.clone(),
            "routines.save",
            json!({"title": r.title, "schedule": schedule(&r.schedule, &given), "quiet": r.quiet, "check": r.check, "do": action, "paused": true, "origin": o}),
        );
    }
    // Every playbook's own clock, and its billing when it bills monthly.
    push(
        "routine:playbook-clock".into(),
        ItemKind::Routine,
        format!("{}: daily check", pb.manifest.title),
        "Each morning, tell the owner about waits, exceptions, retention and upsell that are due.".into(),
        "routines.save",
        json!({"title": format!("{}: daily check", pb.manifest.title), "schedule": {"cron": "0 8 * * *"},
               "do": {"op": "playbooks.tick", "input": {"installation": "$installation"}}, "paused": true, "origin": o}),
    );
    if pb.billing.invoices.iter().any(|b| b.every == crate::format::Every::Month) {
        push(
            "routine:playbook-billing".into(),
            ItemKind::Routine,
            format!("{}: monthly invoices", pb.manifest.title),
            "On the first of each month, draft last month's invoices to clients for the owner to issue."
                .into(),
            "routines.save",
            json!({"title": format!("{}: monthly invoices", pb.manifest.title), "schedule": {"cron": "0 9 1 * *"},
                   "do": {"op": "playbooks.bill", "input": {"installation": "$installation"}}, "paused": true, "origin": o}),
        );
    }
    for d in &pb.measure.dashboards {
        let mut v = serde_json::to_value(d).unwrap_or(Value::Null);
        if let Some(pages) = v.get_mut("pages").and_then(|p| p.as_array_mut()) {
            for page in pages {
                for w in page.get_mut("widgets").and_then(|w| w.as_array_mut()).into_iter().flatten() {
                    if let Some(mid) = w.get("metric").and_then(|m| m.as_str()).map(str::to_string)
                        && let Some(m) = pb.measure.metrics.iter().find(|x| x.id == mid)
                    {
                        w["query"] = match (&m.query, m.expr.is_some() || m.bands.is_some()) {
                            (Some(q), false) => q.clone(),
                            _ => {
                                json!({"op": "playbooks.metric", "input": {"installation": "$installation", "metric": mid}})
                            }
                        };
                    }
                    if let Some(o) = w.as_object_mut() {
                        o.remove("metric");
                    }
                }
            }
        }
        // A dashboard keeps no origin: the installation records what it put there (finding 52).
        if let Some(o) = v.as_object_mut() {
            o.remove("id");
        }
        push(
            format!("dashboard:{}", d.id),
            ItemKind::Dashboard,
            d.title.clone(),
            format!("{} pages", d.pages.len()),
            "dashboards.save",
            v,
        );
    }
    for p in &pb.manifest.permissions {
        let mut limits = Map::new();
        if let Some(n) = p.count_per_day {
            limits.insert("count_per_day".into(), json!(n));
        }
        if let Some(h) = p.hours {
            limits.insert("hours".into(), json!([h.0, h.1]));
        }
        let currency = pb.manifest.currency.clone().unwrap_or_else(|| "INR".into());
        for (key, param) in
            [("max_each", &p.max_each), ("max_per_day", &p.max_per_day), ("max_per_month", &p.max_per_month)]
        {
            if let Some(n) = param.as_ref().and_then(|id| answers.get(id)).and_then(runtime::number) {
                let e = chausar_kernel::money::exponent(&currency);
                let minor = (n.round(e).0 * 10i128.pow(e) / crate::expr::SCALE) as i64;
                limits.insert(key.into(), json!({"minor": minor, "currency": currency}));
            }
        }
        push(
            format!("permission:{}", p.id),
            ItemKind::Permission,
            p.title.clone(),
            p.why.clone(),
            "permissions.save",
            // Saved as the playbook's, never as the owner's own rule.
            json!({"origin": origin(pb), "policy": {
                "title": p.title,
                "rule": p.rule,
                "scope": {"tools": p.tools, "effects": p.effects, "agent_ids": p.agents.iter().map(|a| format!("$ref:agent:{a}")).collect::<Vec<_>>()},
                "limits": limits,
                "enabled": false,
            }}),
        );
    }

    let permissions = pb
        .manifest
        .permissions
        .iter()
        .map(|p| AskedPermission {
            title: p.title.clone(),
            why: p.why.clone(),
            rule: p.rule,
            tools: p.tools.clone(),
            agents: p.agents.clone(),
            limits: [
                p.count_per_day.map(|n| format!("at most {n} a day")),
                p.hours.map(|(a, b)| format!("between {a}:00 and {b}:00")),
            ]
            .into_iter()
            .flatten()
            .collect(),
        })
        .collect();

    // Outside actions: every tool that leaves Chausar, with who uses it.
    let conns: Vec<(String, Vec<String>)> =
        pb.connectors.connectors.iter().map(|c| (c.id.clone(), c.tools.clone())).collect();
    let mut outside: BTreeMap<String, OutsideAction> = BTreeMap::new();
    let mut note = |tool: &str, by: String| {
        let effect = match tools::resolve(k, tool, &conns) {
            Resolved::Registered(e)
            | Resolved::NotInstalled { effect: e, .. }
            | Resolved::Connector { effect: e, .. } => e,
            Resolved::Unknown { .. } => return,
        };
        if !effect.leaves_chausar() {
            return;
        }
        let asks = !pb
            .manifest
            .permissions
            .iter()
            .any(|p| p.rule == PermissionRule::Allow && p.tools.iter().any(|t| t == tool));
        let e = outside.entry(tool.to_string()).or_insert(OutsideAction {
            tool: tool.into(),
            effect,
            used_by: vec![],
            asks,
        });
        if !e.used_by.contains(&by) {
            e.used_by.push(by);
        }
    };
    for a in &pb.team.agents {
        for t in &a.tools {
            note(t, a.name.clone());
        }
    }
    for w in &pb.workflows {
        for n in &w.definition.nodes {
            if let Some(t) = n.config.get("tool").and_then(|v| v.as_str()) {
                note(t, w.title.clone());
            }
        }
    }

    let have_connect = k.ops().get("connections.list").is_some();
    let connections = pb
        .connectors
        .connectors
        .iter()
        .map(|c| Connection {
            connector: c.id.clone(),
            title: c.title.clone(),
            why: c.why.clone(),
            manual: c.manual.clone(),
            optional: c.optional,
            status: if have_connect { "not_checked".into() } else { "unknown".into() },
            connect: json!({"op": "connections.start", "input": {"connector": c.id}}),
        })
        .collect();

    let (unanswered, _) = answers_problems(pb, answers);
    let mut missing_modules: Vec<String> = items.iter().filter_map(|i| i.missing_module.clone()).collect();
    missing_modules.sort();
    missing_modules.dedup();
    let params = runtime::sample_answers(pb, answers);
    Plan {
        playbook: pb.manifest.id.clone(),
        version: pb.manifest.version.clone(),
        items,
        permissions,
        outside: outside.into_values().collect(),
        connections,
        unanswered,
        first_delivery: pb.delivery.first_delivery.clone(),
        missing_modules,
        economics: runtime::economics(pb, &params),
        grants: super::grants::grants(k, pb, answers),
        agents: super::grants::agents(pb),
        routines: super::grants::routines(pb),
        refusals: super::grants::problems(k, pb).into_iter().map(|(f, _, m)| format!("{f}: {m}")).collect(),
    }
}

/// Replace `$ref:<key>` and `$installation` placeholders with real ids.
/// A routine's schedule for `routines.save`. Besides `cron` or `crons`, a playbook may write
/// `{weekly: <day>, at: "09:00"}`, `{working_days: true, at}`, `{daily: true, at}` or
/// `{monthly: <day of month>, at}`; any value may be `params.<id>`. The time zone is the
/// workspace's unless the schedule names one.
pub fn schedule(s: &Value, answers: &Map<String, Value>) -> Value {
    let val = |v: &Value| -> Value {
        match v.as_str().and_then(|x| x.strip_prefix("params.")) {
            Some(p) => answers.get(p).cloned().unwrap_or(Value::Null),
            None => v.clone(),
        }
    };
    if let Some(crons) = s.get("crons") {
        // Keep every field so a mixed schedule cannot silently turn into a single time.
        let mut out = s.clone();
        out["crons"] = match val(crons) {
            Value::Array(entries) => Value::Array(entries.iter().map(val).collect()),
            other => other,
        };
        if let Some(zone) = s.get("timezone") {
            out["timezone"] = val(zone);
        }
        return out;
    }
    let (h, m) = s
        .get("at")
        .map(val)
        .and_then(|v| v.as_str().map(str::to_string))
        .and_then(|t| {
            t.split_once(':').map(|(a, b)| (a.parse::<u32>().unwrap_or(9), b.parse::<u32>().unwrap_or(0)))
        })
        .unwrap_or((9, 0));
    let day = |d: &str| -> Option<&'static str> {
        Some(match d.to_ascii_lowercase().as_str() {
            "monday" | "mon" => "1",
            "tuesday" | "tue" => "2",
            "wednesday" | "wed" => "3",
            "thursday" | "thu" => "4",
            "friday" | "fri" => "5",
            "saturday" | "sat" => "6",
            "sunday" | "sun" => "0",
            _ => return None,
        })
    };
    let cron = if let Some(c) = s.get("cron") {
        val(c).as_str().map(str::to_string)
    } else if let Some(w) = s.get("weekly") {
        val(w).as_str().and_then(day).map(|d| format!("{m} {h} * * {d}"))
    } else if s.get("working_days").is_some_and(|v| val(v) == Value::Bool(true)) {
        Some(format!("{m} {h} * * 1-5"))
    } else if s.get("daily").is_some_and(|v| val(v) == Value::Bool(true)) {
        Some(format!("{m} {h} * * *"))
    } else if let Some(d) = s.get("monthly") {
        runtime::number(&val(d)).map(|n| format!("{m} {h} {} * *", n.to_i64()))
    } else {
        None
    };
    let mut out = json!({});
    match cron {
        Some(c) => out["cron"] = json!(c),
        None => return s.clone(),
    }
    if let Some(tz) = s.get("timezone").map(val).filter(|v| !v.is_null()) {
        out["timezone"] = tz;
    }
    out
}

pub fn resolve_refs(
    v: &Value,
    created: &BTreeMap<String, String>,
    installation: &str,
) -> Result<Value, String> {
    Ok(match v {
        Value::String(s) if s == "$installation" => Value::String(installation.into()),
        Value::String(s) => match s.strip_prefix("$ref:") {
            Some(key) => {
                Value::String(created.get(key).cloned().ok_or(format!("{key} has not been created"))?)
            }
            None => v.clone(),
        },
        Value::Array(a) => {
            Value::Array(a.iter().map(|x| resolve_refs(x, created, installation)).collect::<Result<_, _>>()?)
        }
        Value::Object(o) => {
            let mut m = Map::new();
            for (k, x) in o {
                m.insert(k.clone(), resolve_refs(x, created, installation)?);
            }
            Value::Object(m)
        }
        _ => v.clone(),
    })
}

#[cfg(test)]
mod schedule_tests {
    use super::schedule;
    use serde_json::{Map, Value, json};

    fn answers(v: Value) -> Map<String, Value> {
        v.as_object().cloned().unwrap()
    }

    #[test]
    fn recurring_times_keep_their_shared_zone_and_all_expressions() {
        let a = answers(json!({"morning":"0 9 * * 1-5","zone":"Asia/Kolkata"}));
        let many = json!({"crons":["params.morning","30 16 * * 5"],"timezone":"params.zone"});
        assert_eq!(
            schedule(&many, &a),
            json!({"crons":["0 9 * * 1-5","30 16 * * 5"],"timezone":"Asia/Kolkata"})
        );
        let mixed = json!({"cron":"0 9 * * *","crons":["0 10 * * *"]});
        assert_eq!(schedule(&mixed, &a), mixed);
    }

    #[test]
    fn shorthand_becomes_cron_and_reads_answers() {
        let a = answers(json!({"report_day": "wednesday", "run_at": "08:15"}));
        assert_eq!(
            schedule(&json!({"weekly": "params.report_day", "at": "09:30"}), &a),
            json!({"cron": "30 9 * * 3"})
        );
        assert_eq!(
            schedule(&json!({"working_days": true, "at": "params.run_at"}), &a),
            json!({"cron": "15 8 * * 1-5"})
        );
        assert_eq!(schedule(&json!({"monthly": 1, "at": "09:00"}), &a), json!({"cron": "0 9 1 * *"}));
        assert_eq!(schedule(&json!({"daily": true}), &a), json!({"cron": "0 9 * * *"}));
        // No time zone unless the file names one: the workspace's applies.
        assert!(schedule(&json!({"weekly": "monday", "at": "09:00"}), &a).get("timezone").is_none());
        // An unknown day leaves the schedule as written, for the routines module to refuse.
        assert_eq!(schedule(&json!({"weekly": "someday"}), &a), json!({"weekly": "someday"}));
    }
}
