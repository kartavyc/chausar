//! What a playbook does by itself once it is installed, in code: totals kept on records
//! (`rollup`), the daily clock (waits, exceptions, retention and upsell), billing, and reading
//! onboarding answers. Every playbook gets these; none is written per playbook.

pub mod billing;
pub mod clock;
pub mod form;
pub mod rollup;
pub mod time;

use crate::format::Playbook;
use crate::{load, report::Report, store};
use chausar_kernel::{Ctx, Error, Result};
use serde_json::{Map, Value};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// Installed playbooks, parsed once per version of their files.
#[derive(Default)]
pub struct Parsed(Mutex<HashMap<String, (i64, Arc<Playbook>)>>);

impl Parsed {
    pub fn get(&self, inst: &store::Installation) -> Option<Arc<Playbook>> {
        if let Some((at, pb)) = self.0.lock().ok()?.get(&inst.id)
            && *at == inst.updated_at
        {
            return Some(pb.clone());
        }
        let mut r = Report::default();
        let pb = Arc::new(load::load(&inst.files, &mut r)?);
        self.0.lock().ok()?.insert(inst.id.clone(), (inst.updated_at, pb.clone()));
        Some(pb)
    }
}

/// The installations in a workspace that are still in place.
pub fn installed(c: &Ctx) -> Result<Vec<store::Installation>> {
    let ws = c.workspace()?.to_string();
    let all = c.read(|db| store::list(db, &ws, Some("playbook")))?;
    Ok(all.into_iter().filter(|x| matches!(x.state.as_str(), "installed" | "active" | "paused")).collect())
}

/// A rule over a record. Each `metrics.<id>` it names is worked out in code for the record (when
/// the metric is counted per record) and for `scope`'s days (when it is counted per period).
pub async fn rule_holds(
    c: &Ctx,
    pb: &Playbook,
    rule: &str,
    ctx: &mut Value,
    scope: &crate::metrics::Scope,
) -> Result<bool> {
    let parsed = crate::expr::parse(rule).map_err(Error::invalid)?;
    let rec = ctx.pointer("/record/id").and_then(Value::as_str).map(str::to_string);
    let mut ms = Map::new();
    for p in crate::expr::paths(&parsed) {
        let Some(id) = p.strip_prefix("metrics.").map(|x| x.split('.').next().unwrap_or(x).to_string())
        else {
            continue;
        };
        let def = pb
            .measure
            .metrics
            .iter()
            .find(|m| m.id == id)
            .ok_or_else(|| Error::invalid(format!("There is no metric {id}.")))?;
        let mut sc = scope.clone();
        sc.record = def.per.as_ref().and(rec.clone());
        if def.period.is_none() {
            (sc.from, sc.to, sc.period, sc.last_days) = (None, None, None, None);
        }
        let v = crate::metrics::scoped(c, pb, &id, &crate::live::today(c), &sc, 0).await?;
        ms.insert(id, v.get("value").cloned().unwrap_or(Value::Null));
    }
    if let Value::Object(o) = ctx {
        o.insert("metrics".into(), Value::Object(ms));
    }
    crate::expr::eval(&parsed, ctx).map(|v| v.truthy()).map_err(Error::invalid)
}

/// Every row a query matches, a page at a time: the objects module returns at most 1,000 a call,
/// and stopping there would leave clients unbilled and payments uncounted without a word.
pub async fn all_rows(c: &Ctx, mut q: Value) -> Result<Vec<Value>> {
    const PAGE: u64 = 1000;
    let mut out = vec![];
    let mut offset = 0u64;
    loop {
        q["limit"] = serde_json::json!(PAGE);
        q["offset"] = serde_json::json!(offset);
        let v = c.call("objects.query", q.clone()).await?;
        let rows = v.get("rows").and_then(Value::as_array).cloned().unwrap_or_default();
        let total = v.get("total").and_then(Value::as_u64).unwrap_or(0);
        let n = rows.len() as u64;
        out.extend(rows);
        offset += n;
        if n == 0 || offset >= total {
            return Ok(out);
        }
    }
}

/// One amount of money in the playbook's currency, from what a query or a record holds: a
/// `{minor, currency}` value or the per-currency list a money sum gives. Money in another
/// currency, or in more than one, is refused rather than read as if it were the playbook's.
pub fn money_in(v: &Value, currency: &str) -> std::result::Result<Option<crate::expr::Num>, String> {
    let one = |m: &Value| -> std::result::Result<Option<crate::expr::Num>, String> {
        let minor = m.get("minor").and_then(Value::as_i64).ok_or("a money value without an amount")?;
        let cur = m.get("currency").and_then(Value::as_str).unwrap_or(currency);
        if cur != currency {
            return Err(format!("an amount in {cur}, where this playbook works in {currency}"));
        }
        Ok(Some(crate::expr::Num::int(minor).div_pow10(chausar_kernel::money::exponent(cur))))
    };
    match v {
        Value::Null => Ok(None),
        Value::Array(a) if a.is_empty() => Ok(None),
        Value::Array(a) if a.len() > 1 => {
            let curs: Vec<&str> =
                a.iter().filter_map(|m| m.get("currency").and_then(Value::as_str)).collect();
            Err(format!("amounts in more than one currency ({})", curs.join(", ")))
        }
        Value::Array(a) => one(&a[0]),
        Value::Object(m) if m.contains_key("minor") => one(v),
        x => Ok(crate::runtime::number(x)),
    }
}

/// Raise something for the owner to see, from the playbook engine itself.
pub async fn raise(c: &Ctx, f: Value) -> Result<bool> {
    if c.k.ops().get("insights.raise").is_none() {
        return Ok(false);
    }
    let sys = c.k.ctx(chausar_kernel::Actor::system("market"), Some(c.workspace()?));
    let out = sys.call("insights.raise", f).await?;
    Ok(out["new"] == true)
}
