//! What changed between two versions, worked out from the versions themselves and never told by
//! whoever changed them.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// One place that changed. With only `before` it was taken out; with only `after` it is new.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "PlanChange")]
pub struct Change {
    /// The section, such as `price` or `against`.
    pub section: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<Value>,
}

fn nothing(v: &Value) -> bool {
    match v {
        Value::Null => true,
        Value::Array(a) => a.is_empty(),
        Value::String(s) => s.is_empty(),
        Value::Object(m) => m.is_empty(),
        _ => false,
    }
}
fn some(v: Option<&Value>) -> Option<Value> {
    v.filter(|v| !nothing(v)).cloned()
}

/// Section by section, in the order the newer one has them. The figures are taken apart, so that a
/// changed price is shown as a price. Lists are compared as lists of things: moving one is no change.
pub fn changes(old: &Value, new: &Value) -> Vec<Change> {
    let mut out = vec![];
    let empty = serde_json::Map::new();
    let (a, b) = (old.as_object().unwrap_or(&empty), new.as_object().unwrap_or(&empty));
    let gone = a.keys().filter(|k| !b.contains_key(*k));
    for key in b.keys().chain(gone) {
        let (x, y) = (a.get(key), b.get(key));
        if x == y {
            continue;
        }
        match (x, y) {
            _ if key == "figures" => {
                let (x, y) = (x.unwrap_or(&Value::Null), y.unwrap_or(&Value::Null));
                out.extend(changes(x, y));
            }
            (Some(Value::Array(x)), Some(Value::Array(y))) => {
                let mut left: Vec<&Value> = x.iter().filter(|v| !y.contains(v)).collect();
                for v in y.iter().filter(|v| !x.contains(v)) {
                    // The one that was in the same place, if it went, is what this one replaces.
                    let at = y.iter().position(|w| w == v).and_then(|i| x.get(i));
                    let was = at.and_then(|w| left.iter().position(|l| *l == w)).map(|i| left.remove(i));
                    out.push(Change { section: key.clone(), before: was.cloned(), after: Some(v.clone()) });
                }
                out.extend(left.into_iter().map(|v| Change {
                    section: key.clone(),
                    before: Some(v.clone()),
                    after: None,
                }));
            }
            _ => {
                let c = Change { section: key.clone(), before: some(x), after: some(y) };
                if c.before.is_some() || c.after.is_some() {
                    out.push(c);
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_what_changed_is_shown_in_its_place() {
        let old = json!({
            "title": "Evening classes", "against": ["Parents pay late", "Exams stop it in March"],
            "figures": {"price": {"amount": "1500"}, "customers": {"number": 10}, "costs_monthly": [{"what": "Room", "amount": "2000"}]},
        });
        let new = json!({
            "title": "Evening classes", "against": ["Parents pay late", "A coaching centre is near", "It takes every evening"],
            "figures": {"price": {"amount": "1200"}, "customers": {"number": 10}, "costs_monthly": []},
        });
        let c = changes(&old, &new);
        let line = |s: &str| c.iter().filter(|x| x.section == s).collect::<Vec<_>>();
        assert_eq!(line("against").len(), 2);
        assert_eq!(line("against")[0].before, Some(json!("Exams stop it in March")));
        assert_eq!(line("against")[1].before, None);
        assert_eq!(line("price")[0].after, Some(json!({"amount": "1200"})));
        assert_eq!(line("costs_monthly")[0].after, None);
        assert!(line("title").is_empty() && line("customers").is_empty());
        assert!(changes(&old, &old).is_empty());
        assert!(changes(&json!({"playbook": null}), &json!({})).is_empty());
    }
}
