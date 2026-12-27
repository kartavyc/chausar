//! The values a step may use, read from the journal.

use super::store::Run;
use crate::graph::Plan;
use chausar_kernel::rusqlite::{Connection, OptionalExtension, params};
use chausar_kernel::{Ms, Result, base};
use chrono_tz::Tz;
use serde_json::{Map, Value, json};
use std::collections::BTreeSet;

pub fn zone(c: &Connection, run: &Run, plan: &Plan) -> Result<Tz> {
    let ws = base::workspace(c, &run.workspace_id)?.timezone;
    crate::schedule::zone(plan.def.settings.timezone.as_deref().unwrap_or(&ws))
}
pub fn iso(t: Ms, tz: Tz) -> String {
    crate::schedule::at(t, tz)
        .map(|d| d.to_rfc3339_opts(chrono::SecondsFormat::Secs, false))
        .unwrap_or_default()
}
pub fn day_and_time(t: Ms, tz: Tz) -> String {
    crate::schedule::at(t, tz).map(|d| d.format("%-d %b %Y, %H:%M").to_string()).unwrap_or_default()
}
/// A moment on the owner's clock.
pub fn local(c: &Connection, run: &Run, plan: &Plan, t: Ms) -> String {
    iso(t, zone(c, run, plan).unwrap_or(chrono_tz::UTC))
}

/// Steps whose results a piece of configuration mentions.
pub fn wanted(v: &Value) -> BTreeSet<String> {
    fn walk(key: &str, v: &Value, out: &mut BTreeSet<String>) {
        match v {
            Value::String(s) => {
                let found = if key == "expression" {
                    crate::expr::expression_paths(s)
                } else {
                    crate::expr::paths(s)
                };
                for p in found.unwrap_or_default() {
                    let mut parts = p.split('.');
                    if parts.next() == Some("nodes") {
                        out.extend(parts.next().map(String::from));
                    }
                }
            }
            Value::Array(a) => a.iter().for_each(|x| walk(key, x, out)),
            Value::Object(o) => o.iter().for_each(|(k, x)| walk(k, x, out)),
            _ => {}
        }
    }
    let mut out = BTreeSet::new();
    walk("", v, &mut out);
    out
}

/// Everything `{{ }}` can reach from round `iter`: the trigger, results of the steps
/// in `wanted`, the items of the loops around it, and a few facts about the workspace and the day.
pub fn values(
    c: &Connection,
    run: &Run,
    plan: &Plan,
    iter: &str,
    wanted: &BTreeSet<String>,
    now: Ms,
) -> Result<Value> {
    let tz = zone(c, run, plan)?;
    let ws = base::workspace(c, &run.workspace_id)?;
    let rounds: Vec<&str> = iter.split('/').filter(|s| !s.is_empty()).collect();
    let mut nodes = Map::new();
    for id in wanted {
        let Some(n) = plan.find(id) else { continue };
        // A step in an outer round is found by the first part of our own address.
        let depth = plan.around(n).len().min(rounds.len());
        let output: Option<String> = c
            .prepare_cached("SELECT output FROM workflow_steps WHERE run_id=? AND node_id=? AND iter=?")?
            .query_row([&run.id, id, &rounds[..depth].join("/")], |r| r.get(0))
            .optional()?
            .flatten();
        // A step that was skipped is there but empty, so a fallback can be given for it.
        let v = output.map(|s| serde_json::from_str::<Value>(&s)).transpose()?;
        nodes.insert(id.clone(), v.map_or_else(|| json!({}), |v| json!({"output": v})));
    }
    let mut out = json!({
        "trigger": run.input,
        "settings": plan.def.settings.values,
        "nodes": nodes,
        "workflow": {"id": run.workflow_id, "title": run.title},
        "run": {"id": run.id, "dry": run.mode == super::store::Mode::Dry},
        "workspace": {"id": ws.id, "name": ws.name, "currency": ws.currency, "timezone": ws.timezone, "language": ws.language},
        "now": iso(now, tz),
        "today": crate::schedule::at(now, tz)?.format("%Y-%m-%d").to_string(),
    });
    let mut loops = Map::new();
    for (d, r) in rounds.iter().enumerate() {
        let (id, n) = r.split_once(':').unwrap_or((r, "0"));
        let n: u32 = n.parse().unwrap_or(0);
        let item = item(c, run, id, &rounds[..d].join("/"), n)?;
        let mine = json!({"item": item, "index": n});
        if d + 1 == rounds.len() {
            out["item"] = mine["item"].clone();
            out["index"] = json!(n);
        }
        loops.insert(id.into(), mine);
    }
    out["loops"] = Value::Object(loops);
    Ok(out)
}
/// One item of a list, or for "until" loops the result of the round before.
fn item(c: &Connection, run: &Run, each: &str, outer: &str, n: u32) -> Result<Value> {
    let row: Option<(String, Option<String>)> = c
        .prepare_cached("SELECT id, input -> ('$.items[' || ?4 || ']') FROM workflow_steps WHERE run_id=?1 AND node_id=?2 AND iter=?3")?
        .query_row(params![run.id, each, outer, n], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?;
    let text = match row {
        Some((_, Some(item))) => Some(item),
        Some((step, None)) if n > 0 => c
            .query_row(
                "SELECT result FROM workflow_rounds WHERE step_id=? AND n=?",
                params![step, n - 1],
                |r| r.get(0),
            )
            .optional()?
            .flatten(),
        _ => None,
    };
    Ok(text.map(|s| serde_json::from_str(&s)).transpose()?.unwrap_or(Value::Null))
}
