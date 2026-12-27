//! A confirmed layout applied to every row of a table, in code. Nothing is written here: the result
//! is the records the file would become, or every problem, row by row, in the client's words.

use super::spec::{Layout, OnExisting, Unmatched, When, norm};
use super::table::{Row, Table};
use super::values::{self, How};
use crate::objects::Fields;
use crate::types::{FieldKind, TypeDef};
use chausar_kernel::Money;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "FileProblem")]
pub struct Problem {
    /// The row of the file, counted from 1 as the client sees it; none for the file as a whole.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub row: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub column: Option<String>,
    /// The whole sentence, with the row and column in it.
    pub message: String,
}
impl Problem {
    pub fn file(message: String) -> Self {
        Problem { row: None, column: None, message }
    }
    pub fn at(row: usize, column: Option<&str>, why: &str) -> Self {
        let message = match column {
            Some(c) => format!("Row {row}, column {c}: {why}"),
            None => format!("Row {row}: {why}"),
        };
        Problem { row: Some(row), column: column.map(str::to_string), message }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct LeftOut {
    pub row: usize,
    pub why: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct NoMatch {
    pub row: usize,
    /// The relation that was not filled.
    pub field: String,
    pub value: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct FormulaCell {
    pub row: usize,
    pub column: String,
}

/// One record the file becomes, and the rows it came from.
#[derive(Debug, Clone)]
pub struct Planned {
    pub rows: Vec<usize>,
    pub fields: Fields,
    /// The record that already has this key, when it is to be updated.
    pub existing: Option<String>,
}

#[derive(Debug, Default)]
pub struct Plan {
    pub records: Vec<Planned>,
    pub problems: Vec<Problem>,
    pub left_out: Vec<LeftOut>,
    pub unmatched: Vec<NoMatch>,
    pub formulas: Vec<FormulaCell>,
    /// Rows whose key a record already had, left out as the layout says.
    pub skipped: usize,
}

/// What the store already holds, looked up once for the whole file.
#[derive(Debug, Default)]
pub struct World {
    pub currency: String,
    /// Key (see [`key_of`]) to the id of the record that has it.
    pub existing: HashMap<String, String>,
    /// For each of the layout's links, the looked-up value to the ids that have it.
    pub links: Vec<HashMap<String, Vec<String>>>,
}

/// A value as text, the same for a field's JSON and for SQLite's `json_extract` of it.
pub fn text_of(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        v => v.to_string(),
    }
}
pub fn key_of(fields: &Fields, key: &[String]) -> String {
    serde_json::to_string(
        &key.iter().map(|k| fields.get(k).map(text_of).unwrap_or_default()).collect::<Vec<_>>(),
    )
    .unwrap_or_default()
}

/// Columns the layout needs that the file lacks, and columns the file has that the layout does not
/// know. Either refuses the file: a changed file is never read by guessing.
pub fn changed_columns(l: &Layout, table: &Table) -> Vec<Problem> {
    let have: Vec<String> = table.columns.iter().map(|c| norm(c)).collect();
    let missing: Vec<&str> =
        l.columns.iter().filter(|c| !have.contains(&norm(&c.name))).map(|c| c.name.as_str()).collect();
    let new: Vec<&str> = table.columns.iter().filter(|c| l.column(c).is_none()).map(String::as_str).collect();
    let mut out = vec![];
    let list = |v: &[&str]| v.iter().map(|c| format!("\"{c}\"")).collect::<Vec<_>>().join(", ");
    if !missing.is_empty() {
        out.push(Problem::file(format!(
            "The file does not have the column{} {} that files of this kind have had.",
            if missing.len() == 1 { "" } else { "s" },
            list(&missing)
        )));
    }
    if !new.is_empty() {
        out.push(Problem::file(format!(
            "The file has {} that files of this kind have not had: {}.",
            if new.len() == 1 { "a column" } else { "columns" },
            list(&new)
        )));
    }
    out
}

struct Ctx<'a> {
    l: &'a Layout,
    t: &'a TypeDef,
    idx: HashMap<String, usize>,
    currency: &'a str,
}
impl Ctx<'_> {
    fn cell<'r>(&self, r: &'r Row, column: &str) -> Option<&'r super::table::Cell> {
        self.idx.get(&norm(column)).and_then(|i| r.cells.get(*i))
    }
    fn how(&self, column: &str) -> How<'_> {
        let c = self.l.column(column);
        How {
            currency: self.currency,
            amounts: c.and_then(|c| c.amounts).unwrap_or(self.l.amounts),
            dates: c.and_then(|c| c.dates).or(self.l.dates),
        }
    }
    fn column_of(&self, field: &str) -> Option<&str> {
        self.l.columns.iter().find(|c| c.field.as_deref() == Some(field)).map(|c| c.name.as_str())
    }
}

fn leave_out(cx: &Ctx, r: &Row) -> Option<String> {
    let first = r.cells.iter().find(|c| !c.v.trim().is_empty()).map(|c| c.v.as_str()).unwrap_or("");
    if crate::intake::totals_word(first) {
        return Some(format!("a row of totals (\"{}\")", first.trim()));
    }
    for o in &cx.l.leave_out {
        let v = cx.cell(r, &o.column).map(|c| c.v.trim()).unwrap_or("");
        let hit = match &o.when {
            When::Empty => v.is_empty(),
            When::Equals(x) => v.eq_ignore_ascii_case(x.trim()),
            When::StartsWith(x) => v.to_lowercase().starts_with(&x.trim().to_lowercase()),
        };
        if hit {
            return Some(match &o.when {
                When::Empty => format!("{} is empty", o.column),
                When::Equals(x) => format!("{} is \"{x}\"", o.column),
                When::StartsWith(x) => format!("{} starts with \"{x}\"", o.column),
            });
        }
    }
    None
}

/// The fields one row gives, or its problems.
fn read_row(cx: &Ctx, r: &Row, plan: &mut Plan) -> Option<Fields> {
    let mut f = Fields::new();
    let mut ok = true;
    for c in &cx.l.columns {
        let Some(key) = &c.field else { continue };
        let Some(def) = cx.t.field(key) else { continue };
        let Some(cell) = cx.cell(r, &c.name) else { continue };
        if cell.formula && !cell.v.trim().is_empty() {
            plan.formulas.push(FormulaCell { row: r.n, column: c.name.clone() });
        }
        match values::value(def, cell, &cx.how(&c.name)) {
            Ok(Value::Null) => {}
            Ok(v) => {
                f.insert(key.clone(), v);
            }
            Err(why) => {
                plan.problems.push(Problem::at(r.n, Some(&c.name), &why));
                ok = false;
            }
        }
    }
    ok.then_some(f)
}

/// Applies the layout to every row. `set` holds the caller's fields, already checked.
pub fn plan(l: &Layout, t: &TypeDef, table: &Table, set: &Fields, world: &World) -> Plan {
    let mut plan = Plan::default();
    plan.problems.extend(changed_columns(l, table));
    if !plan.problems.is_empty() {
        return plan;
    }
    let idx = table.columns.iter().enumerate().map(|(i, c)| (norm(c), i)).collect();
    let cx = Ctx { l, t, idx, currency: &world.currency };
    let rows = table.all.as_deref().unwrap_or(&table.sample);
    // Rows of one record, in the order they first appear.
    let mut groups: Vec<(String, Vec<usize>, Fields)> = Vec::new();
    let mut by_key: HashMap<String, usize> = HashMap::new();
    let mut long_sums: Vec<HashMap<String, i64>> = Vec::new();
    for r in rows {
        if let Some(why) = leave_out(&cx, r) {
            plan.left_out.push(LeftOut { row: r.n, why });
            continue;
        }
        let Some(mut f) = read_row(&cx, r, &mut plan) else { continue };
        for (k, v) in set {
            f.insert(k.clone(), v.clone());
        }
        let key = if l.key.is_empty() { format!("row {}", r.n) } else { key_of(&f, &l.key) };
        let Some(long) = &l.long else {
            if let Some(first) = by_key.get(&key) {
                plan.problems.push(Problem::at(
                    r.n,
                    None,
                    &format!("it has the same {} as row {}.", key_words(&cx), groups[*first].1[0]),
                ));
                continue;
            }
            by_key.insert(key.clone(), groups.len());
            groups.push((key, vec![r.n], f));
            long_sums.push(HashMap::new());
            continue;
        };
        // Long format: the row's kind of amount and its amount, added to the record of its key.
        let name: String = long
            .name_columns
            .iter()
            .map(|c| cx.cell(r, c).map(|x| x.v.trim().to_string()).unwrap_or_default())
            .collect::<Vec<_>>()
            .join(" / ");
        let target = long.fields.iter().find(|(k, _)| norm(k) == norm(&name)).map(|(_, v)| v.clone());
        let Some(target) = target else {
            plan.problems.push(Problem::at(
                r.n,
                None,
                &format!("\"{name}\" is a kind of amount that files of this kind have not had."),
            ));
            continue;
        };
        let gi = match by_key.get(&key) {
            Some(gi) => {
                let (_, rows_of, first) = &mut groups[*gi];
                for (k, v) in &f {
                    if first.get(k).is_some_and(|x| x != v) {
                        let col = cx.column_of(k).unwrap_or(k);
                        plan.problems.push(Problem::at(
                            r.n,
                            Some(col),
                            &format!(
                                "\"{}\" differs from row {} of the same record (\"{}\").",
                                text_of(v),
                                rows_of[0],
                                text_of(&first[k])
                            ),
                        ));
                    }
                }
                for (k, v) in f {
                    first.entry(k).or_insert(v);
                }
                rows_of.push(r.n);
                *gi
            }
            None => {
                by_key.insert(key.clone(), groups.len());
                groups.push((key, vec![r.n], f));
                long_sums.push(HashMap::new());
                groups.len() - 1
            }
        };
        let Some(field) = target else { continue };
        let Some(cell) = cx.cell(r, &long.value_column) else { continue };
        if cell.formula {
            plan.formulas.push(FormulaCell { row: r.n, column: long.value_column.clone() });
        }
        match values::amount(&cell.v, &cx.how(&long.value_column)) {
            Ok(m) => {
                let sum = long_sums[gi].entry(field).or_insert(0);
                match sum.checked_add(m.minor) {
                    Some(s) => *sum = s,
                    None => plan.problems.push(Problem::at(
                        r.n,
                        Some(&long.value_column),
                        "the amounts of this record add up to more than can be kept.",
                    )),
                }
            }
            Err(why) => plan.problems.push(Problem::at(r.n, Some(&long.value_column), &why)),
        }
    }
    for (gi, (key, rows_of, mut fields)) in groups.into_iter().enumerate() {
        for (field, minor) in &long_sums[gi] {
            match Money::new(*minor, &world.currency) {
                Ok(m) => {
                    fields.insert(field.clone(), json!({"minor": m.minor, "currency": m.currency}));
                }
                Err(e) => plan.problems.push(Problem::at(rows_of[0], None, &e.message)),
            }
        }
        let n = rows_of[0];
        let mut fine = true;
        for d in t.live_fields().filter(|d| d.required && d.kind != FieldKind::Computed) {
            if fields.get(&d.key).is_none_or(Value::is_null) && d.default.is_none() {
                plan.problems.push(Problem::at(
                    n,
                    cx.column_of(&d.key),
                    &format!("{} is empty, and every {} needs it.", d.title, t.title.to_lowercase()),
                ));
                fine = false;
            }
        }
        for (i, link) in l.links.iter().enumerate() {
            let v = fields.get(&link.from).map(text_of).unwrap_or_default();
            if v.is_empty() {
                continue;
            }
            match world.links.get(i).and_then(|m| m.get(&v)).map(Vec::as_slice) {
                Some([id]) => {
                    fields.insert(link.field.clone(), json!(id));
                }
                Some(many) if many.len() > 1 => {
                    plan.problems.push(Problem::at(
                        n,
                        cx.column_of(&link.from),
                        &format!(
                            "\"{v}\" matches {} records, so it cannot be told which one is meant.",
                            many.len()
                        ),
                    ));
                    fine = false;
                }
                _ if link.unmatched == Unmatched::Refuse => {
                    plan.problems.push(Problem::at(
                        n,
                        cx.column_of(&link.from),
                        &format!("\"{v}\" matches no record on file."),
                    ));
                    fine = false;
                }
                _ => plan.unmatched.push(NoMatch { row: n, field: link.field.clone(), value: v }),
            }
        }
        let existing = if l.key.is_empty() { None } else { world.existing.get(&key).cloned() };
        match (existing, l.on_existing) {
            (Some(_), OnExisting::Refuse) => {
                plan.problems.push(Problem::at(
                    n,
                    None,
                    &format!("a {} with this {} is already on file.", t.title.to_lowercase(), key_words(&cx)),
                ));
            }
            (Some(_), OnExisting::Skip) => plan.skipped += 1,
            (existing, _) if fine => plan.records.push(Planned { rows: rows_of, fields, existing }),
            _ => {}
        }
    }
    plan
}

fn key_words(cx: &Ctx) -> String {
    let names: Vec<String> =
        cx.l.key
            .iter()
            .filter(|k| !cx.l.set.contains(k))
            .map(|k| cx.column_of(k).map(str::to_string).unwrap_or_else(|| k.replace('_', " ")))
            .collect();
    if names.is_empty() { "key".into() } else { names.join(" and ") }
}
