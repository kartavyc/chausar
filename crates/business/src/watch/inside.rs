//! Watching what Chausar keeps itself: a record, a conversation, a record's date. Read straight from
//! the workspace's own tables, with no reader, no agent and no allowance; looked at every hour, and a
//! change is told once with what it was before and what it is now.

use super::Watched;
use crate::types::{self, FieldKind};
use crate::{objects, util};
use chausar_kernel::{Error, Ms, Result};
use chrono::TimeZone;
use rusqlite::{Connection, OptionalExtension};
use serde_json::Value;
use std::collections::BTreeMap;

pub const KINDS: &[&str] = &["record", "conversation", "due"];

pub fn is_inside(kind: &str) -> bool {
    KINDS.contains(&kind)
}

fn shown(c: &Connection, ws: &str, kind: &FieldKind, v: &Value) -> Option<String> {
    let s = match v {
        Value::Null => return None,
        Value::String(s) if s.trim().is_empty() => return None,
        Value::String(s) if matches!(kind, FieldKind::Relation) => {
            objects::load_visible(c, ws, s).map(|o| o.title).unwrap_or_else(|_| s.clone())
        }
        Value::String(s) => s.clone(),
        Value::Bool(b) => if *b { "Yes" } else { "No" }.into(),
        Value::Number(n) if matches!(kind, FieldKind::Datetime) => match n.as_i64() {
            Some(ms) => util::fmt_date(util::place(c, ws).ok()?.day(ms)),
            None => n.to_string(),
        },
        Value::Number(n) => n.to_string(),
        Value::Object(o) if o.contains_key("minor") => {
            let minor = o.get("minor")?.as_i64()?;
            let cur = o.get("currency")?.as_str()?;
            chausar_kernel::Money::new(minor, cur).map(|m| m.display()).ok()?
        }
        Value::Array(a) => a.iter().filter_map(|x| shown(c, ws, kind, x)).collect::<Vec<_>>().join(", "),
        other => other.to_string(),
    };
    Some(s.chars().take(200).collect())
}

/// The thing as it is now, line by line, or `None` when it is gone.
pub fn look(c: &Connection, ws: &str, w: &Watched, today: &str) -> Result<Option<BTreeMap<String, String>>> {
    let target = w.target.as_deref().unwrap_or_default();
    let mut lines = BTreeMap::new();
    match w.kind.as_str() {
        "record" | "due" => {
            let Ok(o) = objects::load_visible(c, ws, target) else { return Ok(None) };
            if o.merged_into.is_some() {
                return Ok(None);
            }
            let t = types::get(c, ws, &o.type_)?;
            if w.kind == "due" {
                let field = w.field.as_deref().unwrap_or_default();
                let Some(f) = t.fields.iter().find(|f| f.key == field && !f.removed) else { return Ok(None) };
                let day = o.fields.get(field).and_then(Value::as_str).unwrap_or_default().to_string();
                let come = !day.is_empty() && day.as_str() <= today;
                lines.insert(f.title.clone(), if day.is_empty() { "None".into() } else { day });
                // The day itself is news once, when it comes.
                lines.insert("Come".into(), if come { "Yes" } else { "No" }.into());
            } else {
                lines.insert("Name".into(), o.title.clone());
                if let Some(s) = &o.state {
                    lines.insert("Stage".into(), s.clone());
                }
                lines.insert("Archived".into(), if o.archived { "Yes" } else { "No" }.into());
                let skip =
                    |k: &FieldKind| matches!(k, FieldKind::Computed | FieldKind::File | FieldKind::Json);
                for f in t.fields.iter().filter(|f| !f.removed && !skip(&f.kind)) {
                    if let Some(v) = o.fields.get(&f.key).and_then(|v| shown(c, ws, &f.kind, v)) {
                        lines.insert(f.title.clone(), v);
                    }
                }
            }
        }
        "conversation" => {
            let Some((last_in, last_out)) = c
                .query_row(
                    "SELECT last_in, last_out FROM insight_threads WHERE workspace_id=? AND thread_id=?",
                    [ws, target],
                    |r| Ok((r.get::<_, Option<Ms>>(0)?, r.get::<_, Option<Ms>>(1)?)),
                )
                .optional()?
            else {
                return Ok(None);
            };
            let p = util::place(c, ws)?;
            let when = |t: Option<Ms>| {
                t.and_then(|t| p.tz.timestamp_millis_opt(t).single())
                    .map(|d| d.format("%Y-%m-%d %H:%M").to_string())
                    .unwrap_or_else(|| "Never".into())
            };
            lines.insert("Last message to you".into(), when(last_in));
            lines.insert("Last reply from you".into(), when(last_out));
        }
        _ => return Err(Error::invalid("That kind of watch is not looked at here.")),
    }
    Ok(Some(lines))
}

/// What changed, line by line: (name, before, after).
pub fn changes(
    before: &BTreeMap<String, String>,
    after: &BTreeMap<String, String>,
) -> Vec<(String, String, String)> {
    let mut out = Vec::new();
    for (k, v) in after {
        let was = before.get(k).cloned().unwrap_or_else(|| "nothing".into());
        if &was != v {
            out.push((k.clone(), was, v.clone()));
        }
    }
    for (k, was) in before.iter().filter(|(k, _)| !after.contains_key(*k)) {
        out.push((k.clone(), was.clone(), "nothing".into()));
    }
    out
}
