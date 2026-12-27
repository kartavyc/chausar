//! Numbers that no single `objects.query` can give, worked out here in code from the operations that
//! own them, as the person who asks. Each answers in the shape of a grouped query, so a widget draws it
//! like any other, and none of them changes anything. What they read is counted, not guessed.

use chausar_kernel::{Ctx, Error, Op, Result, op::Registry};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;

const DAY: i64 = 86_400_000;

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct Window {
    /// How many days back to look. Defaults to 30.
    #[serde(default)]
    pub days: Option<i64>,
    /// What to group by: `state`, `day`, `agent` or `model` where the measure has it.
    #[serde(default)]
    pub by: Option<String>,
}
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct Conversion {
    /// `steps` (how many reached each step) or `rate` (the share that became customers).
    #[serde(default)]
    pub show: Option<String>,
}

fn days(w: &Window) -> i64 {
    w.days.unwrap_or(30).clamp(1, 366)
}
fn group(key: Value, count: i64, measures: Value) -> Value {
    json!({"key": key, "count": count, "measures": measures})
}
fn grouped(groups: Vec<Value>) -> Value {
    json!({"total": groups.iter().map(|g| g["count"].as_i64().unwrap_or(0)).sum::<i64>(), "groups": groups})
}
fn day_of(ms: i64, zone: chrono_tz::Tz) -> String {
    chrono::DateTime::from_timestamp_millis(ms)
        .map(|t| t.with_timezone(&zone).format("%Y-%m-%d").to_string())
        .unwrap_or_default()
}
/// "done" reads as "Done", "over_budget" as "Over budget": the label a chart shows.
fn word(s: &str) -> String {
    let s = s.replace('_', " ");
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

/// Use the caller's ordinary permissions. Keep only one page in memory. A timestamp
/// alone would skip every remaining run on the boundary millisecond.
async fn in_window(c: &Ctx, since: i64, workflows: bool, mut add: impl FnMut(&Value)) -> Result<()> {
    let (op, limit) = if workflows { ("workflows.runs", 200) } else { ("runs.list", 500) };
    let mut cursor: Option<String> = None;
    let invalid = || Error::invalid("Could not count these runs. Refresh the dashboard.");
    loop {
        let page = Box::pin(c.call(op, json!({"limit":limit, "before_id": cursor}))).await?;
        let rows = if workflows { &page["runs"] } else { &page };
        let rows = rows.as_array().ok_or_else(invalid)?;
        for r in rows {
            if r["created_at"].as_i64().ok_or_else(invalid)? >= since {
                add(r);
            }
        }
        if rows.len() < limit || rows.last().and_then(|r| r["created_at"].as_i64()).is_some_and(|t| t < since)
        {
            return Ok(());
        }
        let last = rows.last().and_then(|r| r["id"].as_str()).ok_or_else(invalid)?;
        if cursor.as_deref() == Some(last) {
            return Err(invalid());
        }
        cursor = Some(last.to_owned());
    }
}

/// What agents did in the window: runs by how they ended, by day, or by agent.
pub async fn agent_work(c: &Ctx, w: Window) -> Result<Value> {
    let since = c.k.now() - days(&w) * DAY;
    let ws = c.workspace()?;
    let zone =
        c.read(|db| Ok(chausar_kernel::base::workspace(db, ws)?.timezone))?.parse().unwrap_or(chrono_tz::UTC);
    let mut by: BTreeMap<String, (i64, i64, i64)> = BTreeMap::new();
    in_window(c, since, false, |r| {
        if r["kind"] == "check" {
            return;
        }
        let key = match w.by.as_deref() {
            Some("day") => day_of(r["created_at"].as_i64().unwrap_or(0), zone),
            Some("agent") => r["agent_id"].as_str().unwrap_or("").to_string(),
            _ => word(r["state"].as_str().unwrap_or("")),
        };
        let e = by.entry(key).or_default();
        e.0 += 1;
        e.1 += i64::from(r["state"] == "done");
        e.2 += i64::from(matches!(r["state"].as_str(), Some("failed" | "blocked" | "over_budget")));
    })
    .await?;
    let field = match w.by.as_deref() {
        Some("day") => "day",
        Some("agent") => "agent",
        _ => "state",
    };
    Ok(grouped(
        by.into_iter()
            .map(|(k, (n, done, bad))| {
                group(json!({field: k}), n, json!({"runs": n, "done": done, "stuck": bad}))
            })
            .collect(),
    ))
}

/// What AI providers used: tokens and, where it is known, cost. Cost is in US cents.
pub async fn ai_usage(c: &Ctx, w: Window) -> Result<Value> {
    let to = c.k.now();
    let by = match w.by.as_deref() {
        Some("model") => "model",
        Some("agent") => "agent",
        _ => "day",
    };
    let rows = Box::pin(c.call(
        "usage.summary",
        json!({"from": to - days(&w) * DAY, "to": to + 1, "by": by, "workspace_id": c.workspace()?}),
    ))
    .await?;
    Ok(grouped(
        rows.as_array()
            .into_iter()
            .flatten()
            .map(|r| {
                let label =
                    r["label"].as_str().filter(|l| !l.is_empty()).unwrap_or(r["key"].as_str().unwrap_or(""));
                let mut m = json!({"turns": r["turns"]});
                if r["turns_without_tokens"].as_i64() == Some(0)
                    && let (Some(input), Some(output)) = (r["tokens_in"].as_i64(), r["tokens_out"].as_i64())
                    && let Some(sum) = input.checked_add(output)
                {
                    m["tokens"] = json!(sum);
                }
                if r["turns_without_cost"].as_i64() == Some(0)
                    && let Some(micros) = r["cost_micros"].as_i64()
                {
                    m["cost"] = json!({"minor": micros / 10_000, "currency": "USD"});
                }
                group(json!({by: label}), r["turns"].as_i64().unwrap_or(0), m)
            })
            .collect(),
    ))
}

/// Workflow runs in the window by how they ended, with the cost of the model work in each.
pub async fn workflow_health(c: &Ctx, w: Window) -> Result<Value> {
    let since = c.k.now() - days(&w) * DAY;
    let mut by: BTreeMap<String, (i64, i64)> = BTreeMap::new();
    in_window(c, since, true, |r| {
        let key = match w.by.as_deref() {
            Some("workflow") => r["title"].as_str().unwrap_or("").to_string(),
            _ => word(r["state"].as_str().unwrap_or("")),
        };
        let e = by.entry(key).or_default();
        e.0 += 1;
        e.1 += i64::from(r["state"] == "failed");
    })
    .await?;
    let field = if w.by.as_deref() == Some("workflow") { "workflow" } else { "state" };
    Ok(grouped(
        by.into_iter()
            .map(|(k, (n, failed))| group(json!({field: k}), n, json!({"runs": n, "failed": failed})))
            .collect(),
    ))
}

/// Earned, costs and profit by customer: the money module's own figures, one group per customer.
pub async fn margins(c: &Ctx, _: Window) -> Result<Value> {
    let lines = Box::pin(c.call("money.profit_by_customer", json!({}))).await?;
    Ok(grouped(
        lines
            .as_array()
            .into_iter()
            .flatten()
            .map(|l| {
                let cur = l["currency"].as_str().unwrap_or("INR");
                let m = |minor: i64| json!({"minor": minor, "currency": cur});
                let mut ms = json!({
                    "earned": m(l["earned"]["minor"].as_i64().unwrap_or(0)),
                    "costs": m(l["costs"]["minor"].as_i64().unwrap_or(0)),
                    "profit": m(l["profit"].as_i64().unwrap_or(0)),
                });
                if let Some(b) = l["margin_bps"].as_i64() {
                    ms["margin_percent"] = json!(b / 100);
                }
                let name = l["title"].as_str().filter(|t| !t.is_empty()).unwrap_or("Not linked");
                group(json!({"customer": name}), l["orders"].as_i64().unwrap_or(0), ms)
            })
            .collect(),
    ))
}

/// Leads that moved on: how many are at each step or past it, and the share that became customers.
/// A lead that was lost is counted only among all leads, because its state no longer says how far it got.
pub async fn conversion(c: &Ctx, i: Conversion) -> Result<Value> {
    let r = Box::pin(
        c.call("objects.query", json!({"type": "lead", "group_by": [{"field": "state"}], "measures": []})),
    )
    .await?;
    let n = |states: &[&str]| -> i64 {
        r["groups"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|g| g["key"]["state"].as_str().is_some_and(|s| states.contains(&s)))
            .map(|g| g["count"].as_i64().unwrap_or(0))
            .sum()
    };
    let all = n(&["new", "contacted", "qualified", "converted", "lost"]);
    let reached = n(&["contacted", "qualified", "converted"]);
    let qualified = n(&["qualified", "converted"]);
    let won = n(&["converted"]);
    if i.show.as_deref() == Some("rate") {
        if all == 0 {
            return Ok(json!({"total": 0, "groups": []}));
        }
        // Of every hundred leads, how many became customers: whole percent, rounded down.
        return Ok(
            json!({"total": won, "groups": [group(json!({}), won, json!({"percent": won * 100 / all}))]}),
        );
    }
    let step = |name: &str, n: i64| group(json!({"step": name}), n, json!({}));
    Ok(json!({"total": all, "groups": [
        step("All leads", all), step("Being worked or won", reached), step("Qualified or won", qualified), step("Became customers", won),
    ]}))
}

pub fn register(o: &mut Registry) {
    let say = |name: &'static str| crate::says::of(name);
    o.add(
        Op::read("dashboards.agent_work", "What agents did").facts_in(say("dashboards.agent_work")),
        |c: Ctx, i: Window| async move { agent_work(&c, i).await },
    );
    o.add(
        Op::read("dashboards.ai_usage", "What AI used").facts_in(say("dashboards.ai_usage")),
        |c: Ctx, i: Window| async move { ai_usage(&c, i).await },
    );
    o.add(
        Op::read("dashboards.workflow_health", "How workflows ended")
            .facts_in(say("dashboards.workflow_health")),
        |c: Ctx, i: Window| async move { workflow_health(&c, i).await },
    );
    o.add(
        Op::read("dashboards.margins", "Margins by customer").facts_in(say("dashboards.margins")),
        |c: Ctx, i: Window| async move { margins(&c, i).await },
    );
    o.add(
        Op::read("dashboards.conversion", "How leads become customers")
            .facts_in(say("dashboards.conversion")),
        |c: Ctx, i: Conversion| async move { conversion(&c, i).await },
    );
}
