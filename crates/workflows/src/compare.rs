//! Comparisons people write: "total is more than 100", "city is Pune". Deterministic, and the same
//! for conditions, switches, trigger filters and event waits.

use crate::def::{Compare, ConditionConfig, Match, Needs};
use crate::expr;
use chausar_kernel::{DAY, Error, Money, Ms, Result};
use minijinja::Value as Mini;
use serde_json::Value;
use std::cmp::Ordering;

fn number(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse().ok().filter(|n: &f64| n.is_finite()),
        _ => None,
    }
}
fn money(v: &Value) -> Option<Money> {
    v.get("minor")?;
    serde_json::from_value(v.clone()).ok()
}
fn words(v: &Value) -> Option<String> {
    v.as_str().map(|s| s.trim().to_lowercase())
}
fn moment(v: &Value) -> Option<Ms> {
    // A bare number is a number, not a date.
    let s = v.as_str().filter(|s| s.contains('-'))?;
    crate::schedule::moment(s, chrono_tz::UTC).ok()
}
fn order(a: &Value, b: &Value) -> Result<Option<Ordering>> {
    if let (Some(x), Some(y)) = (money(a), money(b)) {
        if x.currency != y.currency {
            return Err(Error::invalid(format!("{} and {} cannot be compared.", x.display(), y.display()))
                .recovery("They are in different currencies."));
        }
        return Ok(Some(x.minor.cmp(&y.minor)));
    }
    if money(a).is_some() != money(b).is_some() && !a.is_null() && !b.is_null() {
        return Err(Error::invalid("An amount of money can only be compared with another amount.")
            .recovery("Choose an amount with a currency."));
    }
    if let (Some(x), Some(y)) = (a.as_i64(), b.as_i64()) {
        return Ok(Some(x.cmp(&y)));
    }
    if let (Some(x), Some(y)) = (number(a), number(b)) {
        return Ok(x.partial_cmp(&y));
    }
    if let (Some(x), Some(y)) = (moment(a), moment(b)) {
        return Ok(Some(x.cmp(&y)));
    }
    Ok(match (words(a), words(b)) {
        (Some(x), Some(y)) => Some(x.cmp(&y)),
        _ => None,
    })
}
fn same(a: &Value, b: &Value) -> bool {
    if a == b {
        return true;
    }
    match (a, b) {
        // `true` and "yes" mean the same to the person who wrote the check.
        (Value::Bool(x), Value::String(s)) | (Value::String(s), Value::Bool(x)) => {
            matches!((x, s.trim().to_lowercase().as_str()), (true, "true" | "yes") | (false, "false" | "no"))
        }
        _ => order(a, b).ok().flatten() == Some(Ordering::Equal),
    }
}
fn empty(v: &Value) -> bool {
    match v {
        Value::Null => true,
        Value::String(s) => s.trim().is_empty(),
        Value::Array(a) => a.is_empty(),
        Value::Object(o) => o.is_empty(),
        _ => false,
    }
}
fn contains(a: &Value, b: &Value) -> bool {
    match a {
        Value::Array(items) => items.iter().any(|x| same(x, b)),
        Value::Object(o) => b.as_str().is_some_and(|k| o.contains_key(k)),
        _ => expr::text(a).to_lowercase().contains(&expr::text(b).trim().to_lowercase()),
    }
}

/// Whether `left op right` holds. A missing value is empty and equals nothing.
pub fn holds(left: &Value, op: Compare, right: &Value, now: Ms) -> Result<bool> {
    use Ordering::*;
    let ord =
        |want: &[Ordering]| -> Result<bool> { Ok(order(left, right)?.is_some_and(|o| want.contains(&o))) };
    Ok(match op {
        Compare::Eq => same(left, right),
        Compare::Ne => !same(left, right),
        Compare::Gt => ord(&[Greater])?,
        Compare::Gte => ord(&[Greater, Equal])?,
        Compare::Lt => ord(&[Less])?,
        Compare::Lte => ord(&[Less, Equal])?,
        Compare::Contains => !empty(left) && contains(left, right),
        Compare::NotContains => empty(left) || !contains(left, right),
        Compare::In => match right {
            Value::Array(a) => a.iter().any(|x| same(left, x)),
            Value::String(s) => s.split(',').any(|x| same(left, &Value::String(x.trim().into()))),
            _ => false,
        },
        Compare::Empty => empty(left),
        Compare::NotEmpty => !empty(left),
        Compare::IsTrue => same(left, &Value::Bool(true)),
        Compare::IsFalse => same(left, &Value::Bool(false)),
        Compare::WithinDays => {
            let when = moment(left).or_else(|| left.as_i64());
            match (when, number(right)) {
                (Some(t), Some(d)) => (t - now).abs() as f64 <= d * DAY as f64,
                _ => false,
            }
        }
    })
}

/// Check a condition against the values of a run. A value that is not there counts as empty.
pub fn condition(c: &ConditionConfig, ctx: &Mini, now: Ms) -> Result<bool> {
    if let Some(e) = c.expression.as_deref().filter(|e| !e.trim().is_empty()) {
        return Ok(match expr::eval_or_null(e, ctx)? {
            Value::Bool(b) => b,
            other => !empty(&other) && other != 0,
        });
    }
    let mut any = false;
    for r in &c.rules {
        let (l, to) = (expr::fill_or_null(&r.value, ctx)?, expr::fill_or_null(&r.to, ctx)?);
        let ok = holds(&l, r.op, &to, now)?;
        match c.needs {
            Needs::All if !ok => return Ok(false),
            Needs::Any if ok => return Ok(true),
            _ => any = any || ok,
        }
    }
    Ok(match c.needs {
        Needs::All => !c.rules.is_empty(),
        Needs::Any => any,
    })
}

/// Whether a record or event matches every filter. `status` is looked for in the record's own
/// fields first.
pub fn matches(filter: &[Match], v: &Value, now: Ms) -> bool {
    filter.iter().all(|m| {
        let find = |root: &Value| {
            m.field.split('.').try_fold(root.clone(), |at, k| match at {
                Value::Object(mut o) => o.shift_remove(k),
                Value::Array(mut a) => {
                    k.parse::<usize>().ok().filter(|i| *i < a.len()).map(|i| a.swap_remove(i))
                }
                _ => None,
            })
        };
        let left = v.get("fields").and_then(find).or_else(|| find(v)).unwrap_or(Value::Null);
        holds(&left, m.op, &m.value, now).unwrap_or(false)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use Compare::*;
    use serde_json::json;
    fn h(l: Value, op: Compare, r: Value) -> bool {
        holds(&l, op, &r, 1_767_587_400_000).unwrap()
    }
    #[test]
    fn people_compare_loosely_but_money_does_not() {
        assert!(h(json!(101), Gt, json!(100)) && !h(json!(100), Gt, json!(100)));
        assert!(h(json!("101"), Gt, json!(100)) && h(json!(1.5), Lt, json!(2)));
        assert!(h(json!(" Pune"), Eq, json!("pune")) && h(json!(true), Eq, json!("yes")));
        assert!(h(json!("2026-03-02"), Gt, json!("2026-03-01T10:00")));
        assert!(h(json!({"minor": 500, "currency": "INR"}), Gte, json!({"minor": 500, "currency": "INR"})));
        let usd = json!({"minor": 1, "currency": "USD"});
        assert!(holds(&json!({"minor": 500, "currency": "INR"}), Gt, &usd, 0).is_err());
        assert!(holds(&usd, Gt, &json!(5), 0).is_err());
    }
    #[test]
    fn lists_text_and_nothing() {
        assert!(h(json!(["a", "b"]), Contains, json!("B")) && h(json!("Late fee"), Contains, json!("late")));
        assert!(h(json!("paid"), In, json!(["sent", "paid"])) && h(json!("paid"), In, json!("sent, paid")));
        assert!(
            h(json!(null), Empty, json!(null))
                && h(json!(null), Ne, json!("x"))
                && !h(json!(null), Gt, json!(1))
        );
        assert!(
            h(json!("2026-01-06"), WithinDays, json!(2)) && !h(json!("2026-02-06"), WithinDays, json!(2))
        );
    }
    #[test]
    fn filters_read_fields_first() {
        let o = json!({"type": "lead", "state": "new", "fields": {"city": "Pune", "score": 80}});
        let f = |s: Value| serde_json::from_value::<Vec<Match>>(s).unwrap();
        assert!(matches(
            &f(
                json!([{"field": "city", "value": "pune"}, {"field": "score", "op": "gt", "value": 50}, {"field": "state", "value": "new"}])
            ),
            &o,
            0
        ));
        assert!(!matches(&f(json!([{"field": "zip", "value": "1"}])), &o, 0));
    }
}
