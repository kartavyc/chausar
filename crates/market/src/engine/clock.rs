//! `playbooks.tick`: the playbook's daily clock. Once a day it looks at every record and raises
//! to the owner, as an insight with the next step ready:
//!
//! - a record that has stayed in a sales stage past its `wait_days`, with the follow-up message
//!   written and the stage's `if_silent` move offered;
//! - an exception (`detect`) that has waited longer than `raise_after_hours`;
//! - a retention or upsell play whose rule now holds, once a month or once ever.
//!
//! It only tells. What happens next is the owner's choice, through the suggested operation.

use super::installed;
use crate::format::{Every, Playbook};
use crate::live::{self, Which};
use chausar_kernel::{Actor, Ctx, Op, Result, Setup};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct TickInput {
    /// One installation; all of them when left out.
    #[serde(default)]
    pub installation: Option<String>,
}

/// When a record came into its current state, in ms.
async fn entered(c: &Ctx, id: &str, created: i64) -> i64 {
    let Ok(h) = c.call("objects.history", json!({"id": id})).await else { return created };
    h.as_array()
        .into_iter()
        .flatten()
        .find(|x| x["kind"] == "state" || x["changes"].get("state").is_some())
        .and_then(|x| x["at"].as_i64())
        .unwrap_or(created)
}

async fn rows(c: &Ctx, ty: &str, state: Option<&str>) -> Result<Vec<Value>> {
    let mut q = json!({"type": ty});
    if let Some(s) = state {
        q["where"] = json!([{"field": "state", "op": "eq", "value": s}]);
    }
    super::all_rows(c, q).await
}

async fn holds(c: &Ctx, pb: &Playbook, rule: &str, ctx: &mut Value) -> Result<bool> {
    let scope = crate::metrics::Scope { last_days: Some(30), ..Default::default() };
    super::rule_holds(c, pb, rule, ctx, &scope).await
}

struct Raise {
    kind: &'static str,
    key: String,
    title: String,
    body: String,
    severity: &'static str,
    evidence: Vec<String>,
    suggestion: Option<Value>,
}

async fn raise(c: &Ctx, r: Raise) -> Result<bool> {
    if c.k.ops().get("insights.raise").is_none() {
        return Ok(false);
    }
    let sys = c.k.ctx(Actor::system("market"), Some(c.workspace()?));
    let f = json!({
        "kind": r.kind, "key": r.key, "fingerprint": r.key, "title": r.title, "body": r.body,
        "severity": r.severity, "evidence": r.evidence, "suggestion": r.suggestion,
    });
    let out = sys.call("insights.raise", f).await?;
    Ok(out["new"] == true)
}

/// The record's title, for the owner.
fn title_of(row: &Value) -> String {
    row["title"].as_str().unwrap_or("A record").to_string()
}

/// Everything due today in one installation. Returns what was raised.
pub async fn tick(c: &Ctx, inst: &crate::store::Installation, pb: &Playbook) -> Result<Vec<Value>> {
    let which = Which { installation: Some(inst.id.clone()), files: None, answers: None };
    let (_, params) = live::open(c, &which).await?;
    let now = c.k.now();
    let today = live::today(c);
    let mut raised = vec![];
    // Sales stages that waited too long.
    for st in &pb.sales.process {
        let (Some(days), Some((ty, state))) = (st.wait_days, st.state.split_once('.')) else { continue };
        for row in rows(c, ty, Some(state)).await? {
            let id = row["id"].as_str().unwrap_or_default().to_string();
            let since = entered(c, &id, row["created_at"].as_i64().unwrap_or(now)).await;
            let waited = (now - since).div_euclid(86_400_000);
            if waited < i64::from(days) {
                continue;
            }
            let mut body = format!(
                "{} has been {} for {waited} days. {}",
                title_of(&row),
                state.replace('_', " "),
                st.exit
            );
            if let Some(m) = &st.follow_up {
                let ctx = live::record(c, pb, &id, &params, None).await?;
                match crate::runtime::render(pb, m, &ctx) {
                    Ok(r) => body.push_str(&format!("\n\nA follow-up is ready to send:\n\n{}", r.body)),
                    Err(e) => body.push_str(&format!("\n\nThe follow-up {m} could not be written: {e}.")),
                }
            }
            let suggestion = st.if_silent.as_ref().map(|ev| {
                json!({"title": format!("Mark it {}", ev.replace('_', " ")), "op": "playbooks.move",
                       "input": {"installation": inst.id, "record": id, "event": ev}})
            });
            let r = Raise {
                kind: "playbook.wait",
                key: format!("{}:{}:{id}:{since}", inst.id, st.id),
                title: format!("{}: no answer for {waited} days", title_of(&row)),
                body,
                severity: "medium",
                evidence: vec![id.clone()],
                suggestion,
            };
            if raise(c, r).await? {
                raised.push(json!({"kind": "wait", "stage": st.id, "record": id}));
            }
        }
    }
    // Exceptions that waited past their hours.
    for ex in &pb.delivery.exceptions {
        let (Some(d), Some(hours)) = (&ex.detect, ex.raise_after_hours) else { continue };
        for row in rows(c, &d.object_type, d.state.as_deref()).await? {
            let id = row["id"].as_str().unwrap_or_default().to_string();
            if let Some(rule) = &d.rule {
                let mut ctx = live::record(c, pb, &id, &params, None).await?;
                if !holds(c, pb, rule, &mut ctx).await? {
                    continue;
                }
            }
            let since = entered(c, &id, row["created_at"].as_i64().unwrap_or(now)).await;
            if now - since < i64::from(hours) * 3_600_000 {
                continue;
            }
            let r = Raise {
                kind: "playbook.exception",
                key: format!("{}:{}:{id}:{since}", inst.id, ex.id),
                title: format!("{}: {}", title_of(&row), ex.when),
                body: format!("Waiting more than {hours} hours. {}", ex.action),
                severity: "high",
                evidence: vec![id.clone()],
                suggestion: None,
            };
            if raise(c, r).await? {
                raised.push(json!({"kind": "exception", "exception": ex.id, "record": id}));
            }
        }
    }
    // Retention and upsell.
    let default_type = pb.sales.onboarding.object_type.clone();
    for (kind, plays) in [("retention", &pb.sales.retention), ("upsell", &pb.sales.upsell)] {
        for p in plays {
            let ty = p.object_type.clone().unwrap_or_else(|| default_type.clone());
            for row in rows(c, &ty, None).await? {
                let id = row["id"].as_str().unwrap_or_default().to_string();
                let mut ctx = live::record(c, pb, &id, &params, None).await?;
                if !holds(c, pb, &p.when, &mut ctx).await? {
                    continue;
                }
                let when = match p.every {
                    Every::Month => today[..7].to_string(),
                    Every::Once => "once".into(),
                };
                let mut body = p.action.clone();
                if let Some(m) = &p.message {
                    match crate::runtime::render(pb, m, &ctx) {
                        Ok(r) => body.push_str(&format!("\n\nA message is ready:\n\n{}", r.body)),
                        Err(e) => body.push_str(&format!("\n\nThe message {m} could not be written: {e}.")),
                    }
                }
                let r = Raise {
                    kind: if kind == "retention" { "playbook.retention" } else { "playbook.upsell" },
                    key: format!("{}:{}:{id}:{when}", inst.id, p.id),
                    title: format!("{}: {}", title_of(&row), p.action.split('.').next().unwrap_or(&p.action)),
                    body,
                    severity: "low",
                    evidence: vec![id.clone()],
                    suggestion: None,
                };
                if raise(c, r).await? {
                    raised.push(json!({"kind": kind, "play": p.id, "record": id}));
                }
            }
        }
    }
    Ok(raised)
}

pub fn register(s: &mut Setup, parsed: std::sync::Arc<super::Parsed>) {
    s.ops.add(
        Op::write("playbooks.tick", "Run the playbooks' daily clock")
            .describe("Look at every record of the installed playbooks and tell the owner, as insights with the next step ready, about stages that waited too long, exceptions past their hours, retention or upsell plays whose rule holds, and billed months whose payments changed since. Each is raised once. Nothing is sent or moved.")
            .timeout(300),
        move |c: Ctx, i: TickInput| {
            let parsed = parsed.clone();
            async move {
                let mut out = vec![];
                for inst in installed(&c)? {
                    if i.installation.as_ref().is_some_and(|x| x != &inst.id) {
                        continue;
                    }
                    let Some(pb) = parsed.get(&inst) else { continue };
                    out.extend(tick(&c, &inst, &pb).await?);
                }
                // Months already billed, compared with payments recorded or refunded since.
                let changed = super::billing::review_all(&c, &parsed).await?;
                Ok(json!({"raised": out, "billing_changed": changed}))
            }
        },
    );
}
