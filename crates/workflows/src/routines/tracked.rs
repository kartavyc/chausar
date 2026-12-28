//! A scheduled reading is a multiset of item fingerprints. Neither record IDs
//! nor field values belong in the saved baseline.
use super::{OnlyIf, RoutineBody, RoutineCheck, task_review};
use crate::compare;
use chausar_kernel::{Error, Ms, Result, shown::Shown};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

const MAX_ITEMS: usize = 2_000;

impl RoutineBody {
    pub(super) fn tracked(&self) -> Option<&RoutineCheck> {
        self.check.as_ref().filter(|c| !c.track.is_empty())
    }

    pub(super) fn validate_tracking(&self) -> Result<()> {
        let Some(c) = self.tracked() else { return Ok(()) };
        if self.schedule.at.is_some()
            || c.script.is_some()
            || c.mcp_event.is_some()
            || self.file_watch().is_some()
            || task_review::is_check(Some(c))
            || c.only_if == OnlyIf::NotEmpty
        {
            return Err(Error::invalid(
                "Track items in a repeating check for changes to records or a read result.",
            ));
        }
        let invalid = |path: &str| {
            path.chars().count() > 100
                || path.chars().any(char::is_control)
                || path.split('.').any(|key| key.trim().is_empty() || key != key.trim())
        };
        if c.track.len() > 5
            || c.track.iter().enumerate().any(|(i, path)| invalid(path) || c.track[..i].contains(path))
            || c.filter.iter().any(|rule| invalid(&rule.field))
        {
            return Err(Error::invalid("Check the item field names.").recovery(
                "Use one ID and up to 4 different fields. Each name can have up to 100 characters.",
            ));
        }
        Ok(())
    }
}

impl RoutineCheck {
    pub(super) fn tracking_line(&self) -> Option<Shown> {
        let (id, fields) = self.track.split_first()?;
        let settings = json!({"id": id, "fields": fields, "where": self.filter, "look_at": self.look_at});
        Some(Shown::new(
            "Tracked items",
            format!(
                "After the first check, only new or updated items that meet these conditions count. {settings}"
            ),
        ))
    }
}

fn field<'a>(item: &'a Value, path: &str) -> &'a Value {
    path.split('.').fold(item, |value, key| &value[key])
}

pub(super) fn read(c: &RoutineCheck, result: &Value, seen: Option<&str>, now: Ms) -> Result<(String, bool)> {
    // A missing or unrecognised baseline cannot be evidence of a change.
    let previous = seen.and_then(|s| serde_json::from_str::<BTreeMap<String, usize>>(s).ok());
    let mut groups: BTreeMap<String, Vec<&Value>> = BTreeMap::new();
    let mut count = 0;
    let mut pending = vec![result];
    while let Some(item) = pending.pop() {
        match item {
            Value::Array(rows) => pending.extend(rows),
            Value::Object(record) => {
                pending.extend(record.values());
                let id = match field(item, &c.track[0]) {
                    Value::String(id) => id.clone(),
                    Value::Number(id) => id.to_string(),
                    _ => continue,
                };
                count += 1;
                if count > MAX_ITEMS {
                    return Err(Error::invalid("The check found too many items.")
                        .recovery("Narrow the result to 2000 items or fewer."));
                }
                let mut fields = Value::Array(c.track[1..].iter().map(|p| field(item, p).clone()).collect());
                fields.sort_all_objects();
                let key = hex::encode(Sha256::digest(serde_json::to_vec(&(id, fields))?));
                groups.entry(key).or_default().push(item);
            }
            _ => {}
        }
    }
    let mut counts = BTreeMap::new();
    let mut go = false;
    for (key, items) in groups {
        let copies = items.len();
        if !go && let Some(old) = &previous {
            // Identical tracked values are indistinguishable. Discount old copies
            // first so reordering them cannot make an unchanged match count.
            let before = old.get(&key).copied().unwrap_or(0);
            go = copies > before
                && items
                    .into_iter()
                    .filter(|item| compare::matches(&c.filter, item, now))
                    .nth(before)
                    .is_some();
        }
        counts.insert(key, copies);
    }
    Ok((serde_json::to_string(&counts)?, go))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_only_the_changed_copy_and_remembers_nonmatches_and_removals() {
        let check: RoutineCheck = serde_json::from_value(json!({
            "track":["id","fields.stage"],
            "where":[{"field":"stage","value":"ready"},{"field":"region","value":"east"}]
        }))
        .unwrap();
        let item = |stage, region| json!({"id":"order-private","fields":{"stage":stage,"region":region}});
        let ready = item("ready", "east");
        let initial = json!({"rows":[ready,item("held","east")]});
        let (first, go) = read(&check, &initial, None, 0).unwrap();
        assert!(!go && !first.contains("order-private") && !first.contains("ready"));
        let reordered = json!([item("held", "east"), ready]);
        assert_eq!(read(&check, &reordered, Some(&first), 0).unwrap(), (first.clone(), false));
        let changed = json!([ready, item("ready", "west")]);
        let (second, go) = read(&check, &changed, Some(&first), 0).unwrap();
        assert!(!go && first != second);
        // Only an untracked field changed. It cannot make an earlier change qualify.
        let (third, go) = read(&check, &json!([ready, ready]), Some(&second), 0).unwrap();
        assert!(!go && second == third);
        let (removed, go) = read(&check, &json!([]), Some(&third), 0).unwrap();
        assert!(!go);
        assert!(read(&check, &initial, Some(&removed), 0).unwrap().1);
    }

    #[test]
    fn canonical_fields_identity_only_and_bounded_results() {
        let mut check: RoutineCheck = serde_json::from_value(json!({"track":["id","info"]})).unwrap();
        let a = json!({"id":1,"info":{"a":2,"b":3}});
        let b = json!({"id":"1","info":{"b":3,"a":2},"title":"changed"});
        let (first, go) = read(&check, &a, Some("old fingerprint"), 0).unwrap();
        assert!(!go);
        assert!(!read(&check, &b, Some(&first), 0).unwrap().1);
        check.track.truncate(1);
        let (first, _) = read(&check, &a, None, 0).unwrap();
        assert!(!read(&check, &json!({"id":1}), Some(&first), 0).unwrap().1);
        assert!(read(&check, &json!({"id":2}), Some(&first), 0).unwrap().1);
        assert!(read(&check, &Value::Array(vec![a; MAX_ITEMS + 1]), Some(&first), 0).is_err());
    }
}
