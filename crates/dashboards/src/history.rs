//! Compact snapshot history. The first query fetches only dates; the next
//! reads at most two sets of figures, never the underlying customer rows.
use crate::{chat, hash, store};
use chausar_kernel::{Error, Result};
use rusqlite::{Connection, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SnapshotList {
    pub id: String,
    /// Omit for the original full snapshots. Pass [] for dates only, or up
    /// to two snapshot ids for just their figures, labelled as at that date.
    #[serde(default)]
    pub figures: Option<Vec<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SavedFigure {
    pub id: String,
    pub title: String,
    pub page: String,
    /// Only compare a card with itself when its source and units still match.
    pub source: String,
    pub values: Value,
}

pub fn load(c: &Connection, ws: &str, input: SnapshotList, now: i64) -> Result<Vec<store::Snapshot>> {
    store::get(c, now, ws, &input.id)?;
    let Some(ids) = input.figures else { return store::snapshots(c, ws, &input.id, 60) };
    if ids.len() > 2 {
        return Err(Error::invalid("Choose up to two saved dates to compare."));
    }
    let mut q = c.prepare(
        "SELECT id, version, at, CASE WHEN id IN (?3,?4) THEN data END
         FROM dashboard_snapshots WHERE dashboard_id=?1 AND workspace_id=?2
         ORDER BY at DESC, rowid DESC LIMIT 60",
    )?;
    let mut rows = q.query(params![input.id, ws, ids.first(), ids.get(1)])?;
    let mut result = Vec::new();
    while let Some(r) = rows.next()? {
        let version = r.get(1)?;
        let data = if let Some(raw) = r.get::<_, Option<String>>(3)? {
            let doc = store::version_doc(c, ws, &input.id, version)?;
            let data: Value = serde_json::from_str(&raw)?;
            let mut cards = vec![];
            for p in doc.pages {
                for w in p.widgets {
                    if matches!(w.kind.as_str(), "text" | "records") || chat::pinned(&w) {
                        continue;
                    }
                    let numbers = project(data.get(&w.id));
                    cards.push(SavedFigure {
                        source: hash(&json!([w.query, w.options.get("unit")]).to_string()),
                        page: p.title.clone(),
                        id: w.id,
                        title: w.title,
                        values: Value::Object(numbers),
                    });
                }
            }
            serde_json::to_value(cards)?
        } else {
            Value::Null
        };
        result.push(store::Snapshot {
            id: r.get(0)?,
            dashboard_id: input.id.clone(),
            version,
            data,
            at: r.get(2)?,
        });
    }
    Ok(result)
}

// Preserve group labels and units. Discard record ids, raw rows, private
// report details and error messages, even if older saves include them.
fn project(value: Option<&Value>) -> Map<String, Value> {
    let mut output = Map::new();
    let Some(v) = value.filter(|v| v.get("error").is_none()) else { return output };
    for key in ["total", "paid", "owed", "groups_total"] {
        if let Some(value) = v.get(key) {
            if let Some(n) = numeric(value) {
                output.insert(key.into(), n);
            } else if key == "total"
                && let Some(by_currency) = value.as_object()
            {
                let amounts: Map<String, Value> = by_currency
                    .iter()
                    .filter_map(|(code, amount)| {
                        let m = numeric(amount)?;
                        (m.get("currency")?.as_str()? == code).then(|| (code.clone(), m))
                    })
                    .collect();
                output.insert(key.into(), Value::Object(amounts));
            }
        }
    }
    if let Some(groups) = v.get("groups").and_then(Value::as_array) {
        let trimmed = groups
            .iter()
            .filter_map(|g| {
                let key = g.get("key")?.as_object()?;
                let measures: Map<String, Value> = g
                    .get("measures")?
                    .as_object()?
                    .iter()
                    .filter_map(|(k, x)| {
                        let val = if let Some(all) = x.as_array() {
                            Value::Array(all.iter().filter_map(numeric).collect())
                        } else {
                            numeric(x)?
                        };
                        Some((k.clone(), val))
                    })
                    .collect();
                Some(json!({"key":key,"measures":measures}))
            })
            .collect();
        output.insert("groups".into(), Value::Array(trimmed));
    }
    output
}

fn numeric(v: &Value) -> Option<Value> {
    if v.is_number() {
        return Some(v.clone());
    }
    Some(json!({"minor":v.get("minor")?.as_i64()?,"currency":v.get("currency")?.as_str()?}))
}

#[test]
fn compact_values_omit_source_ids_and_internals() {
    let value = json!({"groups":[{"key":{"source":"referral"},"ids":["private"],"measures":{"sales":[{"minor":0,"currency":"INR","id":"private"}],"amount":3}}],
      "total":{"USD":{"minor":21,"currency":"USD","name":"private"}},"rows":[{"id":"private"}]});
    let kept = Value::Object(project(Some(&value)));
    assert_eq!(kept["groups"][0]["measures"]["sales"][0]["minor"], 0);
    assert_eq!(kept["total"]["USD"]["minor"], 21);
    assert!(!kept.to_string().contains("private"));
}

// The previous timer might still be waiting seven days when a person switches
// to daily. Retire its job before enqueueing the replacement under the same key.
pub fn cancel_timer(tx: &chausar_kernel::Tx, ws: &str, id: &str) -> Result<()> {
    use rusqlite::OptionalExtension;
    let job:Option<String>=tx.query_row(
        "SELECT id FROM jobs WHERE workspace_id=? AND kind=? AND dedupe=? AND state IN ('queued','running','waiting')",
        params![ws,super::SNAPSHOT_JOB,format!("{}:{id}",super::SNAPSHOT_JOB)],|r|r.get(0)).optional()?;
    if let Some(job) = job {
        tx.cancel_job(&job, "Dashboard schedule changed.")?;
    }
    Ok(())
}
