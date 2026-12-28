//! A target is a measure in a named group, in exactly one unit. Group order can
//! change on every refresh. Do not substitute another row when this one disappears.
use crate::store::{self, Alert, Dashboard};
use chausar_kernel::{Error, Money, Result, Tx};
use rusqlite::{OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AlertTarget {
    /// Omit for a top-level figure, including the total of all records.
    #[serde(default)]
    pub group: Option<Map<String, Value>>,
    /// Omit for a count. Money thresholds are in this currency's minor units.
    #[serde(default)]
    pub currency: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct Stored {
    measure: String,
    target: AlertTarget,
}

// Keep existing simple measure names. A structured value fits the same column
// and is covered by the same workspace transfer and forgetting rules.
pub fn encode(a: &Alert) -> Result<Option<String>> {
    let invalid = || Error::invalid("Choose one number, group and currency to watch.");
    let Some(t) = &a.target else {
        if a.measure.as_ref().is_some_and(|s| s.trim_start().starts_with('{')) {
            return Err(invalid());
        }
        return Ok(a.measure.clone());
    };
    let measure = a.measure.as_deref().unwrap_or("total");
    if measure.trim().is_empty()
        || t.group.as_ref().is_some_and(|g| g.len() > 3 || g.values().any(|v| v.is_array() || v.is_object()))
        || t.currency.as_ref().is_some_and(|cur| {
            cur.len() != 3
                || !cur.bytes().all(|c| c.is_ascii_uppercase())
                || a.value.checked_abs().is_none()
                || Money::new(a.value, cur).is_err()
        })
    {
        return Err(invalid());
    }
    let text = serde_json::to_string(&Stored { measure: measure.into(), target: t.clone() })?;
    if text.len() > 8192 {
        return Err(invalid());
    }
    Ok(Some(text))
}

pub fn decode(value: Option<String>) -> (Option<String>, Option<AlertTarget>) {
    if let Some(ref text) = value
        && let Ok(stored) = serde_json::from_str::<Stored>(text)
    {
        return (Some(stored.measure), Some(stored.target));
    }
    (value, None)
}

fn one<T>(mut values: impl Iterator<Item = T>) -> Option<T> {
    let first = values.next()?;
    values.next().is_none().then_some(first)
}

fn number(v: &Value, target: Option<&AlertTarget>) -> Option<i64> {
    let cur = target.and_then(|t| t.currency.as_deref());
    if let Some(n) = v.as_i64() {
        return cur.is_none().then_some(n);
    }
    if target.is_some() && cur.is_none() {
        return None;
    }
    let amount = |v: &Value| {
        let code = v.get("currency")?.as_str()?;
        if cur.is_some_and(|expected| expected != code) {
            return None;
        }
        v.get("minor")?.as_i64()
    };
    match v {
        Value::Array(list) => one(list.iter().filter_map(amount)),
        Value::Object(map) if !map.contains_key("minor") => one(map.iter().filter_map(|(k, v)| {
            if v["currency"] != *k {
                return None;
            }
            amount(v)
        })),
        _ => amount(v),
    }
}

pub fn reading(data: &Value, a: &Alert) -> Option<i64> {
    let m = a.measure.as_deref().unwrap_or("total");
    let target = a.target.as_ref();
    let groups = data.get("groups").and_then(Value::as_array);
    let value = if let Some(key) = target.and_then(|t| t.group.as_ref()) {
        return one(groups?.iter().filter(|g| g["key"].as_object() == Some(key)).filter_map(|g| {
            let fields = g.get("measures")?.as_object()?;
            let n = if fields.is_empty() && m == "count" { g.get("count")? } else { fields.get(m)? };
            number(n, target)
        }));
    } else if let Some(v) = data.get(m) {
        v
    } else if target.is_none() {
        // Older alerts named a measure only. Continue when unambiguous.
        let row = one(groups?.iter())?;
        if !row.get("key")?.as_object()?.is_empty() {
            return None;
        }
        row.get("measures")?.get(m)?
    } else {
        return None;
    };
    number(value, target)
}

/// Record a successful reading only if the watch and dashboard that produced it
/// are both still current. Missing readings never reset a crossing. A dismissed
/// notice stays dismissed until a reading on the other side re-arms the watch.
pub fn crossed(tx: &Tx, ws: &str, d: &Dashboard, a: &Alert, got: i64) -> Result<bool> {
    let previous: Option<Option<i64>> = tx.query_row(
        "SELECT last_value FROM dashboard_alerts
         WHERE workspace_id=?1 AND dashboard_id=?2 AND id=?3 AND enabled=1
         AND widget_id=?4 AND title=?5 AND measure IS ?6 AND op=?7 AND value=?8
         AND EXISTS(SELECT 1 FROM dashboards WHERE workspace_id=?1 AND id=?2 AND version=?9 AND archived_at IS NULL AND reviewer_revision IS NULL)",
        params![ws,d.id,a.id,a.widget_id,a.title,encode(a)?,a.op,a.value,d.version],|r| r.get(0),
    ).optional()?;
    let Some(previous) = previous else {
        return Ok(false);
    };
    if previous != Some(got) {
        tx.execute(
            "UPDATE dashboard_alerts SET last_value=? WHERE id=? AND workspace_id=?",
            params![got, a.id, ws],
        )?;
    }
    let meets = |n| store::fires(&a.op, n, a.value);
    Ok(meets(got) && !previous.is_some_and(meets))
}

/// Allow a later save to retry an undelivered crossing. Leave newer readings
/// and changed or disabled watches alone.
pub fn retry(tx: &Tx, ws: &str, a: &Alert, got: i64) -> Result<()> {
    tx.execute(
        "UPDATE dashboard_alerts SET last_value=NULL WHERE workspace_id=? AND id=? AND enabled=1
        AND widget_id=? AND measure IS ? AND op=? AND value=? AND last_value=?",
        params![ws, a.id, a.widget_id, encode(a)?, a.op, a.value, got],
    )?;
    Ok(())
}

pub fn display(a: &Alert, value: i64) -> String {
    if let Some(code) = a.target.as_ref().and_then(|t| t.currency.as_deref())
        && value.checked_abs().is_some()
        && let Ok(m) = Money::new(value, code)
    {
        return format!("{} {code}", m.display());
    }
    value.to_string()
}

pub fn label(a: &Alert, title: String) -> String {
    let mut name = match &a.measure {
        Some(m) => format!("{title} ({m})"),
        None => title,
    };
    if let Some(key) = a.target.as_ref().and_then(|t| t.group.as_ref()) {
        for (k, v) in key {
            name.push_str(&format!(" · {k} = {v}"));
        }
    }
    name
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn alert(measure: &str, target: Value) -> Alert {
        serde_json::from_value(json!({"widget_id":"w","title":"Watch paid","measure":measure,"target":target,"op":"gt","value":14500})).unwrap()
    }

    #[test]
    fn a_group_is_not_an_index_or_a_default_currency() {
        let group = json!({"source":"web"});
        let target = json!({"group":group, "currency":"USD"});
        let a = alert("paid", target);
        let saved = encode(&a).unwrap();
        let (name, t) = decode(saved);
        let a = Alert { measure: name, target: t, ..a };
        let web = json!({"key":group,"measures":{"paid":[{"minor":100,"currency":"INR"},{"minor":14501,"currency":"USD"}]}});
        let store = json!({"key":{"source":"shop"},"measures":{"paid":{"minor":99999,"currency":"USD"}}});
        for rows in [json!([web, store]), json!([store, web])] {
            assert_eq!(reading(&json!({"groups":rows}), &a), Some(14501));
        }
        for rows in [
            json!([store]),
            json!([web, web]),
            json!([{"key":group,"measures":{"paid":0}}]),
            json!([{"key":group,"measures":{"paid":[{"minor":0,"currency":"INR"}]}}]),
        ] {
            assert_eq!(reading(&json!({"groups":rows}), &a), None);
        }
        assert!(display(&a, a.value).contains("USD"));
        assert!(label(&a, "Amount".into()).contains("web"));
    }
    #[test]
    fn count_and_money_targets_never_substitute_for_each_other() {
        let count = alert("total", json!({}));
        let usd = alert("total", json!({"currency":"USD"}));
        let legacy = alert("total", Value::Null);
        let per = json!({"total":{"INR":{"minor":500,"currency":"INR"},"USD":{"minor":0,"currency":"USD"}}});
        assert_eq!(reading(&per, &count), None);
        assert_eq!(reading(&per, &legacy), None);
        assert_eq!(reading(&per, &usd), Some(0));
        assert_eq!(reading(&json!({"total":0}), &count), Some(0));
        assert_eq!(reading(&json!({"total":0}), &usd), None);
        assert_eq!(reading(&json!({"total":null}), &count), None);
        assert_eq!(reading(&json!({"total":12}), &legacy), Some(12));
        let named = alert("paid", Value::Null);
        let row = json!({"key":{"region":"West"},"measures":{"paid":592}});
        assert_eq!(reading(&json!({"groups":[row]}), &named), None);
        assert_eq!(
            reading(
                &json!({"groups":[{"key":{},"measures":{"paid":[{"minor":140,"currency":"USD"}]}}]}),
                &named
            ),
            Some(140)
        );
    }
}
