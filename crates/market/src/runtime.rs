//! The deterministic parts of a playbook that run at business time: unit economics, qualification,
//! rule checks, message rendering, state transitions and onboarding answers. Workflows reach them
//! through `playbooks.*` operations; the validator runs the very same functions.

use crate::expr::{self, Num, V};
use crate::format::*;
use crate::lint;
use crate::template::Template;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

/// Answers with parameter samples filled in where the owner has not answered. Only for previews
/// and the validator: a running playbook uses [`live_answers`].
pub fn sample_answers(pb: &Playbook, answers: &BTreeMap<String, Value>) -> Map<String, Value> {
    let mut out = Map::new();
    for p in &pb.manifest.parameters {
        if let Some(v) = answers.get(&p.id).or(p.default.as_ref()).or(p.sample.as_ref()) {
            out.insert(p.id.clone(), v.clone());
        }
    }
    out
}

/// The answers a running playbook works with: the owner's, and the playbook's default where the owner
/// was not asked or left it. A sample is never used: what has neither stays empty.
pub fn live_answers(pb: &Playbook, answers: &BTreeMap<String, Value>) -> Map<String, Value> {
    let mut out: Map<String, Value> = answers.clone().into_iter().collect();
    for p in &pb.manifest.parameters {
        if let (None | Some(Value::Null), Some(d)) = (out.get(&p.id), &p.default) {
            out.insert(p.id.clone(), d.clone());
        }
    }
    out
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct EconomicsLine {
    pub id: String,
    pub label: String,
    pub value: Option<String>,
    pub unit: String,
    /// Why it could not be computed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
    /// Always true: these are estimates over assumptions, not records.
    pub estimate: bool,
}

/// Evaluate the formulas in order. Each sees assumptions as `a.*`, answers as `params.*` and
/// earlier formulas as `f.*`.
pub fn economics(pb: &Playbook, params: &Map<String, Value>) -> Vec<EconomicsLine> {
    let mut a = Map::new();
    for x in &pb.business.economics.assumptions {
        a.insert(x.id.clone(), x.value.clone());
    }
    let mut ctx = json!({"a": a, "params": params, "f": {}});
    let mut out = Vec::new();
    for f in &pb.business.economics.formulas {
        let r = expr::run(&f.expr, &ctx);
        let (value, problem) = match r {
            Ok(V::Num(n)) => (Some(n.round(2).to_string()), None),
            Ok(other) => (None, Some(format!("did not give a number ({})", other.text()))),
            Err(e) => (None, Some(e)),
        };
        if let (Some(v), Some(m)) = (&value, ctx["f"].as_object_mut()) {
            m.insert(f.id.clone(), Value::String(v.clone()));
        }
        out.push(EconomicsLine {
            id: f.id.clone(),
            label: f.label.clone(),
            value,
            unit: f.unit.clone(),
            problem,
            estimate: true,
        });
    }
    out
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Qualified {
    pub points: i64,
    pub tier: Option<String>,
    /// What to do with it, from the tier.
    pub action: Option<String>,
    pub reasons: Vec<String>,
    /// Disqualifying rule id and reason.
    pub disqualified: Option<(String, String)>,
    pub problems: Vec<String>,
}

/// Score a record against the qualification rules.
pub fn qualify(pb: &Playbook, fields: &Value, params: &Map<String, Value>) -> Qualified {
    let q = &pb.sales.qualification;
    let ctx = json!({"fields": fields, "params": params});
    let mut out = Qualified {
        points: 0,
        tier: None,
        action: None,
        reasons: vec![],
        disqualified: None,
        problems: vec![],
    };
    for d in &q.disqualify {
        match expr::run(&d.when, &ctx) {
            Ok(v) if v.truthy() => {
                out.disqualified = Some((d.id.clone(), d.reason.clone()));
                return out;
            }
            Ok(_) => {}
            Err(e) => out.problems.push(format!("{}: {e}", d.id)),
        }
    }
    for rule in &q.rules {
        match expr::run(&rule.when, &ctx) {
            Ok(v) if v.truthy() => {
                out.points += rule.points;
                out.reasons.push(rule.reason.clone());
            }
            Ok(_) => {}
            Err(e) => out.problems.push(format!("{}: {e}", rule.id)),
        }
    }
    if let Some(t) = q.tiers.iter().find(|t| out.points >= t.min) {
        out.tier = Some(t.id.clone());
        out.action = Some(t.action.clone());
    }
    out
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct CheckResult {
    pub check: String,
    pub pass: bool,
    /// A judge check needs a reviewing model; its verdict is advice.
    pub needs_judge: bool,
    pub message: String,
    pub blocks: bool,
}

/// Run a rule check over a context (`fields`, `params`, `text`, `subject`, ...).
pub fn run_check(pb: &Playbook, id: &str, ctx: &Value) -> Result<CheckResult, String> {
    let c = pb.delivery.checks.iter().find(|c| c.id == id).ok_or(format!("there is no check called {id}"))?;
    let blocks = c.severity == Severity::Block;
    match c.kind {
        CheckKind::Judge => Ok(CheckResult {
            check: id.into(),
            pass: false,
            needs_judge: true,
            message: "This check is reviewed by a model against its rubric.".into(),
            blocks,
        }),
        CheckKind::Rule => {
            let rule = c.rule.as_deref().ok_or("the check has no rule")?;
            // Saved installations can still have the old rule that counted any earlier letter.
            let has_proof =
                !crate::final_notice::required(pb, id) || ctx["outreach"]["final_notice_confirmed"] == true;
            let pass = has_proof && expr::run(rule, ctx)?.truthy();
            Ok(CheckResult {
                check: id.into(),
                pass,
                needs_judge: false,
                message: if pass { "Passed.".into() } else { c.fail.clone() },
                blocks,
            })
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Rendered {
    pub message: String,
    pub subject: Option<String>,
    pub body: String,
    /// Promise or secret found in the output. A rendered message with problems is not sent.
    pub problems: Vec<String>,
    pub approval: ApprovalRule,
    pub channel: Channel,
}

/// Render a message template. Refuses when a value is missing.
pub fn render(pb: &Playbook, id: &str, ctx: &Value) -> Result<Rendered, String> {
    let m = pb.messages.iter().find(|m| m.meta.id == id).ok_or(format!("there is no message called {id}"))?;
    let t =
        Template::parse(&m.body).map_err(|e| format!("line {}: {}", e.line + m.body_line - 1, e.message))?;
    let body = t.render(ctx).map_err(|e| format!("line {}: {}", e.line + m.body_line - 1, e.message))?;
    let subject = match &m.meta.subject {
        Some(s) => Some(
            Template::parse(s).and_then(|t| t.render(ctx)).map_err(|e| format!("subject: {}", e.message))?,
        ),
        None => None,
    };
    let mut problems: Vec<String> = lint::rendered(&body).iter().map(lint::explain).collect();
    if let Some(s) = &subject {
        problems.extend(lint::rendered(s).iter().map(lint::explain));
    }
    Ok(Rendered {
        message: id.into(),
        subject,
        body,
        problems,
        approval: m.meta.approval,
        channel: m.meta.channel,
    })
}

/// The state a record moves to on an event, after its guard. Errors say why not.
pub fn transition(
    pb: &Playbook,
    object_type: &str,
    from: &str,
    event: &str,
    ctx: &Value,
) -> Result<String, String> {
    let t = pb
        .objects
        .types
        .iter()
        .find(|t| t.name == object_type)
        .ok_or(format!("there is no type {object_type}"))?;
    let s = t.states.as_ref().ok_or(format!("{object_type} has no states"))?;
    let tr = s
        .transitions
        .iter()
        .find(|x| x.from == from && x.event == event)
        .ok_or(format!("{event} is not possible from {from}"))?;
    if let Some(g) = &tr.guard
        && !expr::run(g, ctx)?.truthy()
    {
        return Err(format!("{event} is not allowed yet: {g}"));
    }
    Ok(tr.to.clone())
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct FormResult {
    pub missing: Vec<String>,
    pub invalid: Vec<String>,
    /// What to say for each missing or invalid answer, from the form.
    pub replies: Vec<String>,
}

/// Check onboarding answers: required ones present, each valid.
pub fn form(pb: &Playbook, answers: &Map<String, Value>) -> FormResult {
    let mut out = FormResult::default();
    for f in &pb.sales.onboarding.form {
        let v = answers.get(&f.field).cloned().unwrap_or(Value::Null);
        let empty = matches!(&v, Value::Null) || v.as_str().is_some_and(|s| s.trim().is_empty());
        if empty {
            if f.required {
                out.missing.push(f.field.clone());
                out.replies.push(f.missing.clone());
            }
            continue;
        }
        if let Some(rule) = &f.valid
            && !expr::run(rule, &json!({"value": v})).map(|x| x.truthy()).unwrap_or(false)
        {
            out.invalid.push(f.field.clone());
            out.replies.push(f.missing.clone());
        }
    }
    out
}

/// Context for checks and messages about one record.
pub fn record_ctx(
    object_type: &str,
    fields: &Value,
    state: Option<&str>,
    params: &Map<String, Value>,
    extra: Option<&Value>,
) -> Value {
    let mut ctx = json!({
        "fields": fields,
        "state": state,
        "params": params,
        "record": {"type": object_type, "fields": fields, "state": state},
    });
    if let Value::Object(m) = &mut ctx {
        m.insert(object_type.to_string(), fields.clone());
        if let Some(Value::Object(e)) = extra {
            for (k, v) in e {
                m.insert(k.clone(), v.clone());
            }
        }
    }
    ctx
}

/// Add the moment and the business's time zone, for `hours_until`, `time` and `datetime`.
pub fn clock(ctx: &mut Value, now: i64, timezone: &str) {
    if let Value::Object(m) = ctx {
        m.entry("now").or_insert(json!(now));
        m.entry("timezone").or_insert(json!(timezone));
    }
}

/// A number from a parameter answer, for formulas.
pub fn number(v: &Value) -> Option<Num> {
    Num::from_json(v)
}

/// Add what templates and rules need besides the record: field kinds for display, the currency,
/// and `today` when the caller has one.
pub fn decorate(pb: &Playbook, object_type: &str, ctx: &mut Value, today: Option<&str>) {
    let mut kinds = Map::new();
    if let Some(t) = pb.objects.types.iter().find(|t| t.name == object_type) {
        for f in &t.fields {
            kinds.insert(format!("fields.{}", f.name), json!(f.kind));
            kinds.insert(format!("{object_type}.{}", f.name), json!(f.kind));
            if let (true, Some(to)) = (f.kind == "relation", &f.to)
                && let Some(rt) = pb.objects.types.iter().find(|x| &x.name == to)
            {
                for g in &rt.fields {
                    kinds.insert(format!("{}.{}", f.name, g.name), json!(g.kind));
                }
            }
        }
    }
    if let Value::Object(m) = ctx {
        m.insert("__kinds".into(), Value::Object(kinds));
        m.entry("currency").or_insert(json!(pb.manifest.currency.clone().unwrap_or_else(|| "INR".into())));
        if let Some(d) = today {
            m.entry("today").or_insert(json!(d));
        }
    }
}
