//! A pin stores a pointer, never a copy of the reply. Resolve it with the reader's
//! permissions every time, including when somebody prepares a public report.

use crate::doc::Widget;
use chausar_kernel::{Ctx, Error, Op, Result, op::Registry};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::HashSet;

pub(super) mod fence;

pub const OP: &str = "dashboards.chat_data";

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ChatSource {
    message_id: String,
    part: u32,
    /// Child indices for a view, or a single one-based opening line for a chart in text.
    #[serde(default)]
    path: Vec<u32>,
    /// A subset of the displayed fields and rows, in their original order. Applies only to views.
    #[serde(default)]
    selection: Option<ChatSelection>,
    /// Omit to preview. Required on the saved widget.
    #[serde(default)]
    fingerprint: Option<String>,
}

#[derive(Deserialize, Serialize, JsonSchema)]
pub struct ChatData {
    spec: Value,
    conversation_id: String,
    created_at: i64,
    fingerprint: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    selection: Option<ChatSelection>,
}

#[derive(Clone, PartialEq, Eq, Hash, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ChatSelection {
    /// Zero-based original row positions. Nonempty and strictly increasing.
    rows: Vec<u32>,
    /// Zero-based displayed columns or series. A chart always keeps its horizontal labels.
    columns: Vec<u32>,
}

fn subset(items: &mut Value, positions: &[u32]) -> Option<()> {
    let source = items.as_array()?;
    if positions.is_empty() || positions.len() > source.len() || positions.windows(2).any(|p| p[0] >= p[1]) {
        return None;
    }
    let keep = positions.iter().map(|n| source.get(*n as usize).cloned()).collect::<Option<Vec<_>>>()?;
    *items = Value::Array(keep);
    Some(())
}

impl ChatSelection {
    fn apply(&self, mut view: Value) -> Option<Value> {
        let (fields, data) = match view["type"].as_str()? {
            "table" => ("columns", "rows"),
            "chart" => ("series", "data"),
            _ => return None,
        };
        // All the data has a single canonical representation, the legacy unfiltered pin.
        if self.rows.len() == view[data].as_array()?.len()
            && self.columns.len() == view[fields].as_array()?.len()
        {
            return None;
        }
        subset(&mut view[fields], &self.columns)?;
        subset(&mut view[data], &self.rows)?;
        // Remove every unselected field from the rows themselves, including exports.
        project(&view)
    }
}

fn unavailable() -> Error {
    Error::invalid("The original chart or table is no longer available.")
}

fn field(v: &Value) -> Option<&str> {
    v.as_str().filter(|s| !s.trim().is_empty() && s.len() <= 512)
}

fn key(v: &Value) -> Option<&str> {
    field(v).filter(|k| !matches!(*k, "__proto__" | "constructor" | "prototype"))
}

// Rebuild this single view. A row in the original message may contain fields
// that the author did not show. Never copy whole rows, siblings or actions.
fn project(view: &Value) -> Option<Value> {
    let mut keys = Vec::new();
    let mut spec = match view["type"].as_str()? {
        "table" => json!({"type":"table"}),
        "chart" => {
            let kind = view["kind"].as_str()?;
            if !matches!(kind, "bar" | "line" | "area" | "pie") {
                return None;
            }
            let x = key(&view["x"])?;
            keys.push(x);
            json!({"type":"chart","kind":kind,"x":x})
        }
        _ => return None,
    };
    let chart = !keys.is_empty();
    let (columns, rows) = if chart { ("series", "data") } else { ("columns", "rows") };
    let fields = view[columns].as_array()?;
    let values = view[rows].as_array()?;
    if !(1..=30).contains(&fields.len()) || !(1..=1000).contains(&values.len()) {
        return None;
    }
    let mut headers = Vec::new();
    for col in fields {
        let k = key(&col["key"])?;
        if keys.contains(&k) {
            return None;
        }
        keys.push(k);
        let mut header = json!({"key":k,"label":field(&col["label"])?});
        if !chart {
            header["numeric"] = json!(col["numeric"] == true);
        }
        headers.push(header);
    }
    spec[columns] = Value::Array(headers);
    let mut displayed = Vec::new();
    let mut any = false;
    for row in values {
        let source = row.as_object()?;
        let mut item = Map::new();
        for (i, k) in keys.iter().enumerate() {
            let cell = source.get(*k).unwrap_or(&Value::Null);
            if cell.is_object() || cell.is_array() || (chart && i > 0 && !cell.is_number() && !cell.is_null())
            {
                return None;
            }
            any |= !cell.is_null() && (!chart || i > 0);
            item.insert((*k).into(), cell.clone());
        }
        displayed.push(Value::Object(item));
    }
    spec[rows] = Value::Array(displayed);
    any.then_some(spec)
}

fn resolve(ws: &str, source: &ChatSource, m: &Value) -> Option<ChatData> {
    if m["id"] != source.message_id
        || m["workspace_id"] != ws
        || m["state"] != "complete"
        || m["sender"]["kind"] != "agent"
        || !m["edited_at"].is_null()
        || source.path.len() > 8
    {
        return None;
    }
    let part = m["parts"].as_array()?.get(source.part as usize)?;
    let spec = match part["type"].as_str()? {
        "text" => {
            let [line] = source.path.as_slice() else { return None };
            fence::read(part["text"].as_str()?, *line)?
        }
        "view" => {
            let mut view = &part["spec"];
            for &index in &source.path {
                if !matches!(view["type"].as_str()?, "stack" | "row") {
                    return None;
                }
                view = view["items"].as_array()?.get(index as usize)?;
            }
            project(view)?
        }
        _ => return None,
    };
    let encoded = serde_json::to_string(&spec).ok()?;
    if encoded.len() > 256 * 1024 {
        return None;
    }
    let (spec, fingerprint) = if let Some(selection) = &source.selection {
        if part["type"] != "view" {
            return None;
        }
        // Bind a preview to the full source and exact selection. Removing the selection
        // or replacing a position with an identical-looking value must invalidate it.
        let input = serde_json::to_string(&(crate::hash(&encoded), selection)).ok()?;
        (selection.apply(spec)?, crate::hash(&input))
    } else {
        (spec, crate::hash(&encoded))
    };
    if source.fingerprint.as_ref().is_some_and(|expected| expected != &fingerprint) {
        return None;
    }
    Some(ChatData {
        spec,
        fingerprint,
        selection: source.selection.clone(),
        conversation_id: field(&m["conversation_id"])?.into(),
        created_at: m["created_at"].as_i64()?,
    })
}

pub fn pinned(w: &Widget) -> bool {
    w.query.as_ref().is_some_and(|q| q["op"] == OP)
}

pub(crate) type PinKey = (String, u32, Vec<u32>, Option<ChatSelection>);

/// Validate stored references before they can be used as dashboard reads.
pub fn check(w: &Widget, seen: &mut HashSet<PinKey>) -> Result<()> {
    let Some(q) = w.query.as_ref().filter(|q| q["op"] == OP) else { return Ok(()) };
    let i: ChatSource = serde_json::from_value(q["input"].clone()).map_err(|_| unavailable())?;
    if q.as_object().is_none_or(|m| m.len() != 2)
        || i.fingerprint.as_deref().is_none_or(str::is_empty)
        || !matches!(w.kind.as_str(), "table" | "bar" | "line" | "area" | "pie")
    {
        return Err(unavailable());
    }
    if !seen.insert((i.message_id, i.part, i.path, i.selection)) {
        return Err(Error::invalid("This chart or table is already on the page."));
    }
    Ok(())
}

pub fn check_kind(w: &Widget, data: &Value) -> Result<()> {
    let spec = &data["spec"];
    if pinned(w) {
        let kind = match spec["type"].as_str() {
            Some("chart") => spec["kind"].as_str(),
            Some("table") => Some(fence::widget(&spec["plot"])),
            _ => None,
        };
        if kind != Some(w.kind.as_str()) {
            return Err(unavailable());
        }
    }
    Ok(())
}

pub fn register(o: &mut Registry) {
    o.add(
        Op::read("dashboards.chat_data", "Read a chart or table from chat").facts_in(crate::says::of(OP)).input_says("The message, part and path select one visible chart or table. Reading it cannot change the chat or publish the data."),
        |c: Ctx, i: ChatSource| async move {
            let m = Box::pin(c.call("messages.get", json!({"id":i.message_id})))
                .await
                .map_err(|_| unavailable())?;
            resolve(c.workspace()?, &i, &m).ok_or_else(unavailable)
        },
    );
}
