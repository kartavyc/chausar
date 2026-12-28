//! A live table stores only the query and column keys. Use a distinct query
//! shape so older clients cannot interpret this as an exportable table.
use crate::doc::Widget;
use chausar_kernel::{Ctx, Error, Result};
use serde_json::{Map, Value, json};

fn bad() -> Error {
    Error::invalid("Choose up to six current fields and a live record list with at most 100 rows.")
}

pub(super) fn source(w: &Widget) -> Result<(&str, &Map<String, Value>)> {
    let q = w.query.as_ref().and_then(Value::as_object).filter(|q| q.len() == 1).ok_or_else(bad)?;
    let input = q.get("records").and_then(Value::as_object).ok_or_else(bad)?;
    let name = input
        .get("type")
        .and_then(Value::as_str)
        .filter(|n| !n.is_empty() && *n != "saved_view")
        .ok_or_else(bad)?;
    let columns = w.options.get("columns").and_then(Value::as_array).ok_or_else(bad)?;
    if columns.len() > 6
        || w.options.keys().any(|k| !matches!(k.as_str(), "columns" | "change"))
        || input.keys().any(|k| !matches!(k.as_str(), "type" | "search" | "where" | "sort" | "limit"))
        || input.get("limit").is_some_and(|n| !matches!(n.as_u64(), Some(1..=100)))
        || input.get("sort").is_some_and(|s| s.as_array().is_none_or(|a| a.len() > 1))
    {
        return Err(bad());
    }
    Ok((name, input))
}

pub(super) fn columns<'a>(w: &'a Widget, kind: &Value) -> Result<Vec<&'a str>> {
    let columns = w.options.get("columns").and_then(Value::as_array).ok_or_else(bad)?;
    let fields = kind["fields"].as_array().ok_or_else(bad)?;
    let mut keys = Vec::new();
    for k in columns {
        let key = k.as_str().ok_or_else(bad)?;
        if keys.contains(&key)
            || kind["title_field"] == key
            || !fields.iter().any(|f| {
                f["key"] == key
                    && f["removed"] != true
                    && !matches!(f["kind"].as_str(), None | Some("json" | "file" | "computed" | "relation"))
            })
        {
            return Err(bad());
        }
        keys.push(key);
    }
    // The binding names one field. Agent ownership protects the schema.
    // Row edits still go through the reader's objects.update.
    if let Some(action) = w.options.get("change") {
        let change = action.as_str().ok_or_else(bad)?;
        let field = fields.iter().find(|f| f["key"] == change).ok_or_else(bad)?;
        if !keys.contains(&change)
            || kind["managed"] == true
            || kind["builtin"] == true
            || !kind["managed_by"].is_null()
            || !kind["change_with"].is_null()
            || !(field["kind"] == "boolean"
                || (field["kind"] == "select" && field["options"].as_array().is_some_and(|a| !a.is_empty())))
        {
            return Err(Error::invalid("Choose a visible checkbox or choice field on your own record type."));
        }
    }
    Ok(keys)
}

pub async fn read(c: &Ctx, w: &Widget) -> Result<Value> {
    let (name, input) = source(w)?;
    let kind = Box::pin(c.call("objects.type_get", json!({"name":name}))).await?;
    let keys = columns(w, &kind)?;
    let mut data = Box::pin(c.call("objects.query", Value::Object(input.clone()))).await?;
    for row in data["rows"].as_array_mut().ok_or_else(bad)? {
        if row["type"] != name || row["workspace_id"] != c.workspace()? {
            return Err(bad());
        }
        row.as_object_mut().ok_or_else(bad)?.retain(|k, _| {
            matches!(
                k.as_str(),
                "type" | "id" | "workspace_id" | "title" | "fields" | "version" | "updated_at"
            )
        });
        row["fields"].as_object_mut().ok_or_else(bad)?.retain(|key, _| keys.contains(&key.as_str()));
    }
    Ok(data)
}
