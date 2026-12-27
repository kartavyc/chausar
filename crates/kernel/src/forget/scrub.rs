//! Clearing a person's values from free text and JSON, wherever a module keeps them. All matching
//! is `Who`'s: whole words, any capitals, numbers however they were spaced, JSON keys included.

use super::who::Who;
use crate::{Result, Tx};
use rusqlite::params;
use serde_json::{Value, json};

pub const GONE: &str = "[forgotten]";

/// The text with every value (address, number, full name) replaced. `None` when none was there.
/// Builds the matcher each call: for many texts, build one `Who` and use it.
pub fn scrub(text: &str, values: &[String]) -> Option<String> {
    Who::of(values).ok()?.text(text)
}

/// Clear values from every string and key inside a JSON value. True when something changed.
pub fn scrub_json(v: &mut Value, values: &[String]) -> bool {
    Who::of(values).is_ok_and(|w| w.data(v))
}

/// Clear values from text columns of `table` in rows of the workspace, JSON-aware where the text
/// is JSON. Returns the number of rows changed.
pub fn scrub_table(
    tx: &Tx,
    table: &str,
    key: &str,
    cols: &[&str],
    ws: Option<&str>,
    values: &[String],
) -> Result<usize> {
    if values.is_empty() {
        return Ok(0);
    }
    scrub_table_with(tx, table, key, cols, ws, &Who::of(values)?)
}

/// `scrub_table` with a matcher already built, such as `Who::new(&forget)`. Rows are chosen here,
/// not by SQLite, whose `lower()` only knows ASCII.
pub fn scrub_table_with(
    tx: &Tx,
    table: &str,
    key: &str,
    cols: &[&str],
    ws: Option<&str>,
    who: &Who,
) -> Result<usize> {
    scrub_table_where(tx, table, key, cols, ws, who, "1")
}
/// `scrub_table_with` on the rows that also match `filter`, an SQL condition of the caller's own.
pub fn scrub_table_where(
    tx: &Tx,
    table: &str,
    key: &str,
    cols: &[&str],
    ws: Option<&str>,
    who: &Who,
    filter: &str,
) -> Result<usize> {
    let ws_clause = if ws.is_some() { "(workspace_id = ?1 OR workspace_id IS NULL)" } else { "?1 IS NULL" };
    let sql = format!("SELECT {key}, {} FROM {table} WHERE {ws_clause} AND ({filter})", cols.join(", "));
    let mut changes: Vec<(Value, Vec<Option<String>>)> = Vec::new();
    {
        let mut q = tx.prepare(&sql)?;
        let mut rows = q.query([&ws])?;
        while let Some(r) = rows.next()? {
            let texts = (1..=cols.len())
                .map(|i| r.get::<_, Option<String>>(i))
                .collect::<rusqlite::Result<Vec<_>>>()?;
            if !texts.iter().flatten().any(|t| who.is_in(t)) {
                continue;
            }
            let k = match r.get::<_, rusqlite::types::Value>(0)? {
                rusqlite::types::Value::Integer(i) => json!(i),
                rusqlite::types::Value::Text(t) => json!(t),
                _ => Value::Null,
            };
            let new = texts
                .iter()
                .map(|t| {
                    t.as_deref().and_then(|t| match serde_json::from_str::<Value>(t) {
                        Ok(mut v) if v.is_object() || v.is_array() || v.is_string() => {
                            who.data(&mut v).then(|| v.to_string())
                        }
                        _ => who.text(t),
                    })
                })
                .collect();
            changes.push((k, new));
        }
    }
    let mut changed = 0;
    for (k, new) in changes {
        for (c, n) in cols.iter().zip(&new) {
            if let Some(n) = n {
                let key_val: Box<dyn rusqlite::ToSql> = match &k {
                    Value::Number(n) => Box::new(n.as_i64()),
                    other => Box::new(other.as_str().map(str::to_string)),
                };
                tx.execute(&format!("UPDATE {table} SET {c} = ?1 WHERE {key} = ?2"), params![n, key_val])?;
            }
        }
        if new.iter().any(Option::is_some) {
            changed += 1;
        }
    }
    Ok(changed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::forget::Forget;

    #[test]
    fn scrubs_without_regard_to_case_and_keeps_the_rest() {
        let v = vec!["Riya Quartermaine".to_string(), "riya.q@example.test".to_string()];
        assert_eq!(
            scrub("Reply to RIYA.Q@example.test for riya quartermaine", &v).unwrap(),
            "Reply to [forgotten] for [forgotten]"
        );
        assert!(scrub("Nothing here", &v).is_none());
        let mut j = json!({"to": ["riya.q@example.test"], "n": 3, "who": {"name": "Riya Quartermaine"}});
        assert!(scrub_json(&mut j, &v));
        assert_eq!(j, json!({"to": ["[forgotten]"], "n": 3, "who": {"name": "[forgotten]"}}));
    }

    #[test]
    fn short_names_are_left_alone() {
        let f = Forget {
            names: vec!["Al".into(), "Riya Q".into()],
            addresses: vec!["+919800000001".into()],
            ..Default::default()
        };
        assert_eq!(
            f.values(),
            ["+919800000001", "09800000001", "98000 00001", "9800000001", "Riya Q"]
                .map(String::from)
                .to_vec()
        );
    }
}
