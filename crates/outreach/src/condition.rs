//! A message that goes only while something is still true: an appointment still at the same hour,
//! an invoice still unpaid. The condition is written down with the message and approved with it,
//! and code looks at the records again at the last moment. Nothing here asks a model.

use chausar_kernel::rusqlite::{Connection, OptionalExtension};
use chausar_kernel::{Error, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

fn is_false(value: &bool) -> bool {
    !*value
}

/// How many a message may have.
pub const MOST: usize = 5;

/// One thing that has to stay true: this record's field still holds this value.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "StepCondition")]
pub struct Condition {
    /// A record of this workspace.
    pub id: String,
    /// One of its fields, or `state`, or `title`.
    pub field: String,
    /// The value it holds now, as the message was written. The message goes only while it still does.
    pub is: Value,
    /// The same in plain words for whoever approves, such as "the appointment is still at 10:30 on
    /// 17 December". Shown beside the exact condition, never instead of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub words: Option<String>,
    /// The condition can become true after the draft is written. It must hold before approval and
    /// sending, just like any other condition.
    #[serde(default, skip_serializing_if = "is_false")]
    pub after_draft: bool,
}

struct Seen {
    title: String,
    state: Option<String>,
    fields: serde_json::Map<String, Value>,
    gone: Option<&'static str>,
}

fn look(c: &Connection, ws: &str, id: &str) -> Result<Option<Seen>> {
    let row = c
        .query_row(
            "SELECT title, state, fields, archived_at IS NOT NULL, merged_into IS NOT NULL FROM objects WHERE id=? AND workspace_id=?",
            [id, ws],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, Option<String>>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, bool>(3)?,
                    r.get::<_, bool>(4)?,
                ))
            },
        )
        .optional()
        .map_err(|e| Error::internal(format!("The records could not be read: {e}")))?;
    Ok(row.map(|(title, state, fields, archived, merged)| Seen {
        title,
        state,
        fields: match serde_json::from_str(&fields) {
            Ok(Value::Object(m)) => m,
            _ => serde_json::Map::new(),
        },
        gone: if merged {
            Some("was merged into another record")
        } else if archived {
            Some("was archived")
        } else {
            None
        },
    }))
}

fn value(seen: &Seen, field: &str) -> Value {
    match field {
        "state" => seen.state.clone().map_or(Value::Null, Value::String),
        "title" => Value::String(seen.title.clone()),
        k => seen.fields.get(k).cloned().unwrap_or(Value::Null),
    }
}

/// The same value, however it was typed: 10 and 10.0 are one number.
fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => x.as_f64() == y.as_f64(),
        _ => a == b,
    }
}

/// A value as a person reads it: a moment in the workspace's own time, text in quotes.
fn shown(c: &Connection, ws: &str, field: &str, v: &Value) -> String {
    if let Value::Number(n) = v
        && let Some(ms) = n.as_i64()
        && ms >= 100_000_000_000
        && (field.ends_with("_at") || field.ends_with("_on") || field.ends_with("_time"))
        && let Ok(tz) = crate::calendar::zone(c, ws, None)
    {
        return crate::calendar::local(ms, tz).format("%-d %b %Y %H:%M").to_string();
    }
    match v {
        Value::String(s) => format!("\"{s}\""),
        Value::Null => "empty".into(),
        o => o.to_string(),
    }
}

/// Why the message must not go, or `None` while every condition holds. A record that cannot be
/// found, was archived or was merged away is a reason too.
pub fn broken(c: &Connection, ws: &str, all: &[Condition]) -> Result<Option<String>> {
    for k in all {
        let Some(seen) = look(c, ws, &k.id)? else {
            return Ok(Some("A record this message depends on no longer exists, so it was not sent.".into()));
        };
        if let Some(how) = seen.gone {
            return Ok(Some(format!("\"{}\" {how}, so this message was not sent.", seen.title)));
        }
        let now = value(&seen, &k.field);
        if !same(&now, &k.is) {
            return Ok(Some(format!(
                "\"{}\" changed: {} was {} and is now {}, so this message was not sent.",
                seen.title,
                k.field,
                shown(c, ws, &k.field, &k.is),
                shown(c, ws, &k.field, &now)
            )));
        }
    }
    Ok(None)
}

/// When a condition is written: every record has to exist, be in use, and hold that value now. A
/// record in another workspace is refused, even for a condition that can become true after drafting.
pub fn check_write(c: &Connection, ws: &str, all: &[Condition]) -> Result<()> {
    if all.len() > MOST {
        return Err(Error::invalid(format!("A message may depend on at most {MOST} things.")));
    }
    let one_line =
        |x: &str, most: usize| !x.trim().is_empty() && !x.contains(['\r', '\n']) && x.chars().count() <= most;
    for k in all {
        if !one_line(&k.id, 200) || !one_line(&k.field, 100) {
            return Err(Error::invalid("A condition names a record and one of its fields."));
        }
        if k.is.to_string().chars().count() > 500 || k.words.as_deref().is_some_and(|w| !one_line(w, 200)) {
            return Err(Error::invalid(
                "A condition's value and words have to be short, and words one line.",
            ));
        }
        let Some(seen) = look(c, ws, &k.id)? else {
            return Err(Error::invalid("A condition names a record that does not exist here."));
        };
        if let Some(how) = seen.gone {
            return Err(Error::invalid(format!("\"{}\" {how}, so nothing can depend on it.", seen.title)));
        }
        if !k.after_draft && !same(&value(&seen, &k.field), &k.is) {
            return Err(Error::invalid(format!(
                "\"{}\" does not hold that value for {} now. Write the value it holds, as it is.",
                seen.title, k.field
            )));
        }
    }
    Ok(())
}

/// For the person approving: what has to stay true, as the records show it now.
pub fn words(c: &Connection, ws: &str, all: &[Condition]) -> Option<String> {
    if all.is_empty() {
        return None;
    }
    let parts: Vec<String> = all
        .iter()
        .map(|k| {
            let title = look(c, ws, &k.id).ok().flatten().map_or_else(|| "a record".to_string(), |s| s.title);
            let exact = format!("{title}: {} is {}", k.field, shown(c, ws, &k.field, &k.is));
            match &k.words {
                Some(w) => format!("{} ({exact})", w.trim().trim_end_matches('.')),
                None => exact,
            }
        })
        .collect();
    Some(format!(
        "Only while {}. If any of it changes, it is left out and nothing is sent.",
        parts.join(", and ")
    ))
}
