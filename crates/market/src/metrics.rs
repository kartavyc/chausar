//! `playbooks.metric`: metrics that a plain query cannot give, such as a percentage made of two
//! sums, or groups put into bands. Dashboards installed from a playbook read these through the
//! operation.

use crate::format::{Metric, Playbook};
use crate::{expr, runtime};
use chausar_kernel::{Ctx, Error, Result};
use serde_json::{Map, Value, json};

/// One number out of a measure: plain numbers as they are, money as major units of the
/// playbook's currency. Money in another currency, or in several, is refused.
fn number(v: &Value, currency: &str, id: &str) -> Result<Option<expr::Num>> {
    crate::engine::money_in(v, currency).map_err(|e| {
        Error::invalid(format!("{id} cannot be worked out: it found {e}."))
            .recovery("Look at the records it counts and correct the currency, or count them separately.")
    })
}

/// Which records and which days a metric counts.
#[derive(Debug, Clone, Default, serde::Deserialize, schemars::JsonSchema)]
pub struct Scope {
    /// For a metric with `per`: the record it is counted for.
    #[serde(default)]
    pub record: Option<String>,
    /// For a metric with `period`: the first and last day counted, inclusive.
    #[serde(default)]
    pub from: Option<String>,
    #[serde(default)]
    pub to: Option<String>,
    /// Or a calendar month, such as `2026-12`.
    #[serde(default)]
    pub period: Option<String>,
    /// Or the last days up to and including today, such as 7 for the past week.
    #[serde(default)]
    pub last_days: Option<u32>,
    /// For a report to a record: everything recorded since the last report of this message for
    /// this record was prepared, by when it was recorded, whatever day it carries. Rendering
    /// only; see [`crate::since`].
    #[serde(default)]
    pub since_last_report: bool,
    /// Worked out from `since_last_report`: recorded after this moment and up to `recorded_until`.
    #[serde(skip)]
    pub recorded_after: Option<i64>,
    #[serde(skip)]
    pub recorded_until: Option<i64>,
}
impl Scope {
    /// The first and last day, from `period` or `from` and `to`.
    pub fn days(&self, today: &str) -> Result<Option<(String, String)>> {
        if let (Some(n), Some(t)) = (self.last_days, crate::show::day(today)) {
            return Ok(Some((crate::show::iso(t - i64::from(n) + 1), today.to_string())));
        }
        if let Some(p) = &self.period {
            let (a, b) =
                month(p).ok_or_else(|| Error::invalid(format!("{p} is not a month such as 2026-12.")))?;
            return Ok(Some((a, b)));
        }
        Ok(match (&self.from, &self.to) {
            (Some(a), Some(b)) => Some((a.clone(), b.clone())),
            (None, None) => None,
            _ => return Err(Error::invalid("Give both from and to.")),
        })
    }
}

/// The first and last day of a month written `2026-12`.
pub fn month(p: &str) -> Option<(String, String)> {
    let (y, m) = p.split_once('-')?;
    let (y, m): (i64, i64) = (y.parse().ok()?, m.parse().ok()?);
    if !(1..=12).contains(&m) {
        return None;
    }
    let first = crate::show::day(&format!("{y:04}-{m:02}-01"))?;
    let (ny, nm) = if m == 12 { (y + 1, 1) } else { (y, m + 1) };
    let next = crate::show::day(&format!("{ny:04}-{nm:02}-01"))?;
    Some((crate::show::iso(first), crate::show::iso(next - 1)))
}

/// The month before the one `day` is in, as `2026-11`.
pub fn previous_month(day: &str) -> String {
    let (y, m) = (day[..4].parse::<i64>().unwrap_or(2026), day[5..7].parse::<i64>().unwrap_or(1));
    if m == 1 { format!("{:04}-12", y - 1) } else { format!("{y:04}-{:02}", m - 1) }
}

/// The metric's query for one record and period, or for what was recorded in a report's window.
fn query(m: &Metric, scope: &Scope, today: &str) -> Result<Value> {
    let id = &m.id;
    let mut q = m.query.clone().ok_or_else(|| Error::invalid(format!("{id} has no query.")))?;
    let mut wh = q.get("where").and_then(Value::as_array).cloned().unwrap_or_default();
    match (&m.per, &scope.record) {
        (Some(f), Some(r)) => wh.push(json!({"field": f, "op": "eq", "value": r})),
        (None, Some(_)) => return Err(Error::invalid(format!("{id} is not counted per record."))),
        _ => {}
    }
    if scope.recorded_until.is_some() && m.period.is_some() {
        // By when it was recorded, not the day it carries: late news is never lost.
        if let Some(a) = scope.recorded_after {
            wh.push(json!({"field": "created_at", "op": "gt", "value": a}));
        }
        wh.push(json!({"field": "created_at", "op": "lte", "value": scope.recorded_until}));
    } else {
        match (&m.period, scope.days(today)?) {
            (Some(f), Some((a, b))) => {
                wh.push(json!({"field": f, "op": "gte", "value": a}));
                wh.push(json!({"field": f, "op": "lte", "value": b}));
            }
            (None, Some(_)) => return Err(Error::invalid(format!("{id} is not counted per period."))),
            _ => {}
        }
    }
    q["where"] = json!(wh);
    Ok(q)
}

/// The records a metric counts for a scope, oldest day first when it has a period: what a
/// message lists as `listed.<id>`.
pub async fn records(c: &Ctx, pb: &Playbook, id: &str, today: &str, scope: &Scope) -> Result<Vec<Value>> {
    let m: &Metric = pb
        .measure
        .metrics
        .iter()
        .find(|m| m.id == id)
        .ok_or_else(|| Error::invalid(format!("There is no metric {id}.")))?;
    if m.query.is_none() {
        return Err(Error::invalid(format!(
            "{id} is worked out from other metrics, so it lists no records."
        )));
    }
    let mut q = query(m, scope, today)?;
    if let Some(o) = q.as_object_mut() {
        o.remove("measures");
        o.remove("group_by");
        o.remove("bands");
    }
    let mut rows = crate::engine::all_rows(c, q).await?;
    if let Some(rule) = &m.filter {
        let parsed = expr::parse(rule).map_err(Error::invalid)?;
        let mut kept = vec![];
        for r in rows {
            let Some(rid) = r.get("id").and_then(Value::as_str) else { continue };
            let ctx = crate::live::record(c, pb, rid, &Map::new(), None).await?;
            if expr::eval(&parsed, &ctx).map(|v| v.truthy()).unwrap_or(false) {
                kept.push(r);
            }
        }
        rows = kept;
    }
    if let Some(p) = &m.period {
        let day =
            |r: &Value| r.pointer(&format!("/fields/{p}")).and_then(Value::as_str).unwrap_or("").to_string();
        rows.sort_by_key(day);
    }
    Ok(rows)
}

/// A metric's value: `{value}` for a single number, `{rows: [{label, ...measures}]}` for groups.
pub async fn value(c: &Ctx, pb: &Playbook, id: &str, today: &str, depth: u8) -> Result<Value> {
    scoped(c, pb, id, today, &Scope::default(), depth).await
}

/// A metric counted for one record and one period, where the metric allows it.
pub async fn scoped(
    c: &Ctx,
    pb: &Playbook,
    id: &str,
    today: &str,
    scope: &Scope,
    depth: u8,
) -> Result<Value> {
    let m: &Metric = pb
        .measure
        .metrics
        .iter()
        .find(|m| m.id == id)
        .ok_or_else(|| Error::invalid(format!("There is no metric {id}.")))?;
    let currency = pb.manifest.currency.clone().unwrap_or_else(|| "INR".into());
    if let Some(e) = &m.expr {
        // One level only: a metric worked out from others uses metrics that count records.
        // Chains of them could branch at every level and keep the engine busy for ever.
        if depth > 0 {
            return Err(Error::invalid(format!(
                "{id} is worked out from other metrics, so another metric cannot use it. Use the metrics that count records instead."
            )));
        }
        let parsed = expr::parse(e).map_err(Error::invalid)?;
        let mut ms = Map::new();
        let mut wanted = expr::paths(&parsed);
        wanted.sort();
        wanted.dedup();
        for p in wanted {
            if let Some(other) = p.strip_prefix("m.") {
                let v = Box::pin(scoped(c, pb, other, today, scope, depth + 1)).await?;
                let v = v.get("value").cloned().unwrap_or(Value::Null);
                // Not enough records yet to say.
                if v.is_null() {
                    return Ok(json!({"value": null, "unit": m.unit}));
                }
                ms.insert(other.to_string(), v);
            }
        }
        let v = match expr::eval(&parsed, &json!({"m": ms, "today": today})) {
            Ok(v) => v,
            // Nothing to divide by yet.
            Err(e) if e.contains("zero") => return Ok(json!({"value": null, "unit": m.unit})),
            Err(e) => return Err(Error::invalid(e)),
        };
        return Ok(json!({"value": v.to_json(), "unit": m.unit}));
    }
    let q = query(m, scope, today)?;
    if let Some(rule) = &m.filter {
        return filtered(c, pb, m, q, rule, &currency).await;
    }
    let asked = q.get("limit").and_then(Value::as_u64);
    let out = c.call("objects.query", q).await?;
    let groups = out.get("groups").and_then(Value::as_array).cloned().unwrap_or_default();
    // A metric's rows reach reports and messages whole or not at all: a cut list is refused.
    if let Some(n) = out
        .get("groups_total")
        .and_then(Value::as_u64)
        .filter(|n| (groups.len() as u64) < (*n).min(asked.unwrap_or(u64::MAX)))
    {
        return Err(Error::invalid(format!(
            "{id} makes {n} groups, more than the {} a metric can list, so it is not counted.",
            groups.len()
        ))
        .recovery("Narrow the metric's query, or group it by a longer period."));
    }
    let Some(b) = &m.bands else {
        if groups.len() <= 1 {
            let first = groups.first().and_then(|g| g.get("measures")).and_then(Value::as_object);
            let v = match first.and_then(|ms| ms.values().next()) {
                Some(x) => number(x, &currency, id)?,
                None => None,
            };
            return Ok(json!({"value": v.map(|n| n.to_json()), "unit": m.unit}));
        }
        return Ok(json!({"rows": groups, "unit": m.unit}));
    };
    let by = expr::parse(&b.by).map_err(Error::invalid)?;
    let mut rows: Vec<Map<String, Value>> = b
        .labels
        .iter()
        .map(|l| {
            let mut r = Map::new();
            r.insert("label".into(), json!(l));
            r.insert("count".into(), json!(0));
            r
        })
        .collect();
    for g in groups {
        let x = expr::eval(&by, &json!({"key": g.get("key"), "today": today})).map_err(Error::invalid)?;
        let Some(x) = runtime::number(&x.to_json()) else { continue };
        let band = b.edges.iter().position(|e| x <= expr::Num::int(*e)).unwrap_or(b.edges.len());
        let Some(row) = rows.get_mut(band) else { continue };
        let n = row.get("count").and_then(Value::as_u64).unwrap_or(0)
            + g.get("count").and_then(Value::as_u64).unwrap_or(0);
        row.insert("count".into(), json!(n));
        for (k, v) in g.get("measures").and_then(Value::as_object).cloned().unwrap_or_default() {
            if k == "count" {
                continue;
            }
            let add = number(&v, &currency, id)?.unwrap_or(expr::Num::int(0));
            let had = row.get(&k).and_then(runtime::number).unwrap_or(expr::Num::int(0));
            row.insert(k, expr::Num(had.0 + add.0).to_json());
        }
    }
    Ok(json!({"rows": rows, "unit": m.unit}))
}

/// A metric whose rows must each meet a rule that needs their related records: the rows are
/// fetched and the measures worked out here, in code.
async fn filtered(
    c: &Ctx,
    pb: &Playbook,
    m: &Metric,
    mut q: Value,
    rule: &str,
    currency: &str,
) -> Result<Value> {
    let measures = q.get("measures").and_then(Value::as_array).cloned().unwrap_or_default();
    if let Some(o) = q.as_object_mut() {
        o.remove("measures");
        o.remove("group_by");
    }
    let rows = crate::engine::all_rows(c, q).await?;
    let parsed = expr::parse(rule).map_err(Error::invalid)?;
    let first = measures.first().cloned().unwrap_or(json!({"fn": "count"}));
    let f = first.get("fn").and_then(Value::as_str).unwrap_or("count");
    let field = first.get("field").and_then(Value::as_str);
    if !matches!((f, field), ("count", _) | ("sum", Some(_))) {
        return Err(Error::invalid(format!("{} with a filter can count or sum only.", m.id)));
    }
    let mut n = 0i64;
    let mut total = expr::Num::int(0);
    // The records counted, so a bill or a message can list what it was worked out from.
    let mut counted = vec![];
    for r in &rows {
        let Some(rid) = r.get("id").and_then(Value::as_str) else { continue };
        let ctx = crate::live::record(c, pb, rid, &Map::new(), None).await?;
        if !expr::eval(&parsed, &ctx).map(|v| v.truthy()).unwrap_or(false) {
            continue;
        }
        n += 1;
        counted.push(r.clone());
        if let Some(field) = field {
            // From the stored value, which keeps its currency.
            let raw = r.pointer(&format!("/fields/{field}")).cloned().unwrap_or(Value::Null);
            let v = number(&raw, currency, &m.id)?.unwrap_or(expr::Num::int(0));
            total = expr::Num(total.0 + v.0);
        }
    }
    let v = if f == "count" { expr::Num::int(n) } else { total };
    // In the order they happened, when the metric is counted by a day field.
    if let Some(p) = &m.period {
        counted.sort_by(|a, b| {
            let day = |r: &Value| {
                r.pointer(&format!("/fields/{p}")).and_then(Value::as_str).unwrap_or("").to_string()
            };
            day(a).cmp(&day(b))
        });
    }
    Ok(json!({"value": v.to_json(), "unit": m.unit, "rows": n, "counted": counted}))
}
