//! A table is a reference to the receiving workspace's records, not a copy
//! of the publisher's data. Never broaden a filtered query by dropping terms.
use super::preview::MarketNeed;
use chausar_kernel::{Ctx, Error, Result};
use serde_json::{Value, json};
use std::collections::BTreeMap;

fn private() -> Error {
    Error::invalid(
        "Remove private links, chat pins and personal search filters before sharing this dashboard.",
    )
}

fn widgets(d: &Value) -> impl Iterator<Item = &Value> {
    d["pages"].as_array().into_iter().flatten().flat_map(|p| p["widgets"].as_array().into_iter().flatten())
}

fn private_filter(key: &str, v: &Value) -> bool {
    match key {
        "search" => !v.is_null() && v != "",
        "where" => v.as_array().is_none_or(|a| {
            a.iter().any(|f| {
                f.as_object()
                    .is_none_or(|o| o.keys().any(|k| !matches!(k.as_str(), "field" | "op" | "value")))
                    || match f["op"].as_str() {
                        Some("empty" | "not_empty") => !f["value"].is_null(),
                        Some("eq" | "ne") => !f["value"].is_boolean(),
                        _ => true,
                    }
            })
        }),
        _ => false,
    }
}

fn local(v: &Value) -> bool {
    match v {
        Value::String(s) => {
            let s = s.to_ascii_lowercase();
            ["://", "mailto:", "](/", "/records?", "/chat/", "?panel=", "&panel="]
                .iter().any(|p| s.contains(p))
                // Engine IDs have a typed prefix and 32 hex digits.
                || s.match_indices('_').any(|(i,_)| s.as_bytes().get(i+1..i+33).is_some_and(|id|id.iter().all(u8::is_ascii_hexdigit)))
        }
        Value::Object(o) => o.iter().any(|(k, v)| {
            matches!(k.as_str(), "id" | "ids" | "fingerprint" | "link" | "url" | "href")
                || k.ends_with("_id")
                || (k.ends_with("_ids") && k != "with_ids")
                || private_filter(k, v)
                || local(v)
        }),
        Value::Array(a) => a.iter().any(local),
        _ => false,
    }
}

/// Page and card IDs are local navigation details. Recreate them on install.
/// This path also runs for the community review file before signing.
pub async fn portable(c: &Ctx, d: &Value) -> Result<Value> {
    let mut doc = json!({"title":d["title"],"pages":d["pages"]});
    for page in doc["pages"].as_array_mut().into_iter().flatten() {
        if let Some(o) = page.as_object_mut() {
            o.remove("id");
        }
        for w in page["widgets"].as_array_mut().into_iter().flatten() {
            if let Some(o) = w.as_object_mut() {
                o.remove("id");
            }
        }
    }
    exportable(c, &doc).await?;
    Ok(doc)
}

/// A copy of a signed installation must remain byte-for-byte unchanged.
/// Inspect the original data structure, including IDs a legacy export kept.
pub async fn exportable(c: &Ctx, d: &Value) -> Result<()> {
    check(d)?;
    let mut probe = d.clone();
    let mut types = BTreeMap::new();
    for page in probe["pages"].as_array_mut().into_iter().flatten() {
        for w in page["widgets"].as_array_mut().into_iter().flatten() {
            // Preserve built-in status queries such as outstanding invoices.
            // Only the schema's exact state names qualify, never free text.
            let Some(q) = w.get_mut("query") else { continue };
            let Some(name) = q["type"].as_str().map(str::to_owned) else { continue };
            let Some(filters) = q.get_mut("where").and_then(Value::as_array_mut) else { continue };
            for f in filters.iter_mut().filter(|f| f["field"] == "state") {
                let schema = match types.entry(name.clone()) {
                    std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
                    std::collections::btree_map::Entry::Vacant(entry) => entry.insert(
                        c.call("objects.type_get", json!({"name":name})).await.map_err(|_| private())?,
                    ),
                };
                let known = |v: &Value| {
                    schema["builtin"] == true
                        && v.is_string()
                        && schema["states"]["states"]
                            .as_array()
                            .is_some_and(|a| a.iter().any(|x| &x["name"] == v))
                };
                let safe = match f["op"].as_str() {
                    Some("eq" | "ne") => known(&f["value"]),
                    Some("in") => f["value"].as_array().is_some_and(|a| !a.is_empty() && a.iter().all(known)),
                    _ => false,
                };
                if safe {
                    // Exempt just this verified value from the free-text test on
                    // the temporary probe. The bytes to export are unchanged.
                    f["op"] = json!("eq");
                    f["value"] = json!(true);
                }
            }
        }
    }
    if local(&probe) {
        return Err(private());
    }
    Ok(())
}

pub fn check(d: &Value) -> Result<()> {
    if d["pages"].as_array().is_none_or(|a| {
        a.len() > 20 || a.iter().any(|p| p["widgets"].as_array().is_some_and(|w| w.len() > 40))
    }) {
        return Err(private());
    }
    for w in widgets(d) {
        let q = &w["query"];
        if q["op"] == "dashboards.chat_data" {
            return Err(private());
        }
        if w["kind"] != "records" && q.get("records").is_none() {
            continue;
        }
        let r = &q["records"];
        if w["kind"] != "records"
            || q.as_object().is_none_or(|o| o.len() != 1)
            || r["type"].as_str().is_none_or(|s| s.is_empty() || s.len() > 100)
            || local(q)
            || local(&w["options"])
            || w["options"]
                .as_object()
                .is_none_or(|o| o.keys().any(|k| !matches!(k.as_str(), "columns" | "change")))
            || w["options"].get("change").is_some_and(|a| {
                !a.is_string() || w["options"]["columns"].as_array().is_none_or(|cols| !cols.contains(a))
            })
            || w["options"]["columns"]
                .as_array()
                .is_none_or(|a| a.len() > 6 || !a.iter().all(Value::is_string))
        {
            return Err(private());
        }
    }
    Ok(())
}

/// Check only schemas, never sample someone else's rows at install preview.
pub async fn needs(c: &Ctx, d: &Value) -> Vec<MarketNeed> {
    let mut types = BTreeMap::new();
    let mut needs = vec![];
    for w in widgets(d).filter(|w| w["kind"] == "records") {
        let name = w["query"]["records"]["type"].as_str().unwrap_or_default();
        let schema = match types.entry(name) {
            std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::btree_map::Entry::Vacant(entry) => {
                entry.insert(c.call("objects.type_get", json!({"name":name})).await.unwrap_or_default())
            }
        };
        let fields = schema["fields"].as_array();
        let mut ready = fields.is_some();
        let mut names = vec![];
        let action = w["options"].get("change");
        for col in w["options"]["columns"].as_array().into_iter().flatten() {
            let f = fields.and_then(|a| a.iter().find(|f| f["key"] == *col && f["removed"] != true));
            ready &= f.is_some_and(|f| {
                !matches!(f["kind"].as_str(), None | Some("file" | "computed" | "relation" | "json"))
                    && f["key"] != schema["title_field"]
            });
            if action == Some(col) {
                ready &= schema["builtin"] != true
                    && schema["managed"] != true
                    && schema["managed_by"].is_null()
                    && schema["schema_agent_id"].is_null()
                    && schema["change_with"].is_null()
                    && f.is_some_and(|f| {
                        f["kind"] == "boolean"
                            || (f["kind"] == "select"
                                && f["options"].as_array().is_some_and(|a| !a.is_empty()))
                    });
            }
            let title = f.and_then(|f| f["title"].as_str()).or_else(|| col.as_str()).unwrap_or_default();
            names.push(if action == Some(col) { format!("✎ {title}") } else { title.to_owned() });
        }
        let mut title = name.to_owned();
        if !names.is_empty() {
            title.push_str(" · ");
            title.push_str(&names.join(", "));
        }
        needs.push(MarketNeed {
            kind: if fields.is_none() { "record_type" } else { "records" }.into(),
            id: name.to_owned(),
            title,
            ready,
            words: (if !ready {
                "Create the missing record type or fields in Records, then check again."
            } else if action.is_some() {
                "People who can edit records can also change one field from this table."
            } else {
                "Reads the record name and chosen fields in this workspace."
            })
            .into(),
        });
    }
    needs
}
