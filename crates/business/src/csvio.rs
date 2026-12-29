//! CSV import with a mapping preview, and CSV export of any query.

use crate::objects::{self, Fields, Managed, NewObject, Source};
use crate::query::{self, Query};
use crate::types::{self, FieldKind};
use crate::util;
use chausar_kernel::{Error, Ms, Result, Tx};
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ImportInput {
    #[serde(rename = "type")]
    pub type_: String,
    pub csv: String,
    /// Column header to field key. Guessed from the headers when left out.
    #[serde(default)]
    pub mapping: Option<BTreeMap<String, String>>,
    /// Only check and show what would happen.
    #[serde(default)]
    pub preview: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct RowProblem {
    pub row: usize,
    pub message: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ImportResult {
    pub headers: Vec<String>,
    pub mapping: BTreeMap<String, String>,
    /// Headers that match no field and will be left out.
    pub unmapped: Vec<String>,
    /// The first rows as they would be saved.
    pub sample: Vec<Fields>,
    pub problems: Vec<RowProblem>,
    pub created: Vec<String>,
    pub rows: usize,
}

fn norm(s: &str) -> String {
    s.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect()
}

fn value(kind: FieldKind, raw: &str, cur: &str) -> Value {
    let t = raw.trim();
    if t.is_empty() {
        return Value::Null;
    }
    match kind {
        FieldKind::Integer => t.replace(',', "").parse::<i64>().map(Value::from).unwrap_or_else(|_| json!(t)),
        FieldKind::Number => t.replace(',', "").parse::<f64>().map(Value::from).unwrap_or_else(|_| json!(t)),
        FieldKind::Boolean => json!(matches!(t.to_lowercase().as_str(), "yes" | "true" | "1" | "y")),
        FieldKind::Money => chausar_kernel::Money::parse(t, cur)
            .map(|m| json!({"minor": m.minor, "currency": cur}))
            .unwrap_or_else(|_| json!(t)),
        FieldKind::MultiSelect => {
            json!(t.split([';', '|']).map(str::trim).filter(|s| !s.is_empty()).collect::<Vec<_>>())
        }
        _ => json!(t),
    }
}

pub fn import(tx: &Tx, ws: &str, i: ImportInput) -> Result<ImportResult> {
    let t = types::get(tx, ws, &i.type_)?;
    if t.managed || t.managed_by.is_some() {
        return Err(Error::invalid(format!(
            "{} cannot be imported here; they are kept by their own tools.",
            t.plural
        )));
    }
    let rows = util::csv_parse(&i.csv)?;
    let (headers, body) = rows.split_first().ok_or_else(|| Error::invalid("The file is empty."))?;
    if body.len() > 50_000 {
        return Err(Error::invalid("At most 50,000 rows at a time."));
    }
    let mapping = match i.mapping {
        Some(m) => m,
        None => headers
            .iter()
            .filter_map(|h| {
                t.fields
                    .iter()
                    .filter(|f| !f.removed && f.kind != FieldKind::Computed)
                    .find(|f| norm(&f.key) == norm(h) || norm(&f.title) == norm(h))
                    .map(|f| (h.clone(), f.key.clone()))
            })
            .collect(),
    };
    for k in mapping.values() {
        if t.field(k).is_none() {
            return Err(Error::invalid(format!("{} have no field called \"{k}\".", t.plural)));
        }
    }
    let unmapped = headers.iter().filter(|h| !mapping.contains_key(*h)).cloned().collect();
    let cur = util::place(tx, ws)?.currency;
    let mut out = ImportResult {
        headers: headers.clone(),
        mapping: mapping.clone(),
        unmapped,
        sample: vec![],
        problems: vec![],
        created: vec![],
        rows: 0,
    };
    let src = Source { source: Some("import:csv".into()) };
    for (n, r) in body.iter().enumerate() {
        if r.iter().all(|c| c.trim().is_empty()) {
            continue;
        }
        out.rows += 1;
        let mut f = Fields::new();
        for (col, h) in headers.iter().enumerate() {
            if let (Some(key), Some(raw)) = (mapping.get(h), r.get(col)) {
                let fd = t.field(key).expect("checked above");
                let v = value(fd.kind, raw, &cur);
                if !v.is_null() {
                    f.insert(key.clone(), v);
                }
            }
        }
        if out.sample.len() < 5 {
            out.sample.push(f.clone());
        }
        // Each row is its own savepoint, so one bad row does not undo the others.
        let sp = format!("row{n}");
        tx.execute_batch(&format!("SAVEPOINT {sp}"))?;
        match objects::create(
            tx,
            ws,
            NewObject {
                type_: t.name.clone(),
                fields: f,
                links: vec![],
                origin: Some("import".into()),
                state: None,
            },
            &src,
            Managed::No,
        ) {
            Ok(o) if !i.preview => {
                tx.execute_batch(&format!("RELEASE {sp}"))?;
                out.created.push(o.id);
            }
            Ok(_) => tx.execute_batch(&format!("ROLLBACK TO {sp}; RELEASE {sp}"))?,
            Err(e) => {
                tx.execute_batch(&format!("ROLLBACK TO {sp}; RELEASE {sp}"))?;
                if out.problems.len() < 200 {
                    out.problems.push(RowProblem { row: n + 2, message: e.message });
                }
            }
        }
    }
    Ok(out)
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Exported {
    pub filename: String,
    pub csv: String,
    pub rows: usize,
}

/// Export the rows of a query (up to 50,000) as CSV. Cells that look like formulas are made safe.
pub fn export(c: &Connection, ws: &str, q: Query, now: Ms) -> Result<Exported> {
    export_visible(c, ws, q, now, &Default::default())
}

pub(crate) fn export_visible(
    c: &Connection,
    ws: &str,
    mut q: Query,
    now: Ms,
    hidden: &std::collections::BTreeSet<String>,
) -> Result<Exported> {
    let t = types::get(c, ws, &q.type_)?;
    q.group_by.clear();
    q.measures.clear();
    let cols: Vec<_> = t.fields.iter().filter(|f| !f.removed).collect();
    let mut out = String::from("id,");
    out += &cols.iter().map(|f| util::csv_cell(&f.title)).collect::<Vec<_>>().join(",");
    out += ",state,created_at\n";
    let mut rows = 0;
    q.offset = Some(0);
    q.limit = Some(1000);
    loop {
        let r = query::run_visible(c, ws, &q, now, hidden)?;
        let page = r.rows.unwrap_or_default();
        for o in &page {
            let cell = |v: Option<&Value>| match v {
                None | Some(Value::Null) => String::new(),
                Some(Value::String(s)) => util::csv_cell(s),
                Some(Value::Object(m)) if m.contains_key("minor") => {
                    let cur = m.get("currency").and_then(Value::as_str).unwrap_or("INR");
                    chausar_kernel::Money::new(m["minor"].as_i64().unwrap_or(0), cur)
                        .map(|x| util::csv_cell(&x.display()))
                        .unwrap_or_default()
                }
                Some(Value::Array(a)) => util::csv_cell(
                    &a.iter()
                        .map(|x| x.as_str().map(str::to_string).unwrap_or_else(|| x.to_string()))
                        .collect::<Vec<_>>()
                        .join("; "),
                ),
                Some(v) => util::csv_cell(&v.to_string()),
            };
            out += &o.id;
            for f in &cols {
                out.push(',');
                out += &cell(o.fields.get(&f.key));
            }
            out += &format!(",{},{}\n", o.state.clone().unwrap_or_default(), o.created_at);
            rows += 1;
        }
        if page.len() < 1000 || rows >= 50_000 {
            break;
        }
        q.offset = Some(q.offset.unwrap_or(0) + 1000);
    }
    Ok(Exported { filename: format!("{}.csv", t.plural.to_lowercase().replace(' ', "-")), csv: out, rows })
}
