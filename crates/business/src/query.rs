//! The one query language. Lists, dashboards, triggers and agents all use it.
//!
//! Safety: every field name is checked against the type definition (and `valid_key`) before it is
//! written into SQL, operators and buckets come from closed enums, and every value is a bound
//! parameter. Nothing a caller sends is ever spliced into the SQL text.

use crate::objects::{self, Object};
use crate::types::{self, Cardinality, FieldDef, FieldKind, TypeDef};
use crate::util::{self, Place};
use chausar_kernel::{Error, Money, Ms, Result};
use chrono::{Datelike, NaiveDate, TimeZone};
use rusqlite::functions::FunctionFlags;
use rusqlite::types::Value as Sql;
use rusqlite::{Connection, ToSql};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FilterOp {
    Eq,
    Ne,
    Gt,
    Gte,
    Lt,
    Lte,
    In,
    Contains,
    Empty,
    NotEmpty,
    /// `value: 7` is the last 7 days up to today; `{"next": 7}` the coming 7 days; `{"past": 7}` the last 7.
    WithinDays,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Filter {
    /// A field key, a built-in column (`title`, `state`, `created_at`, `updated_at`, `id`), or
    /// `relation.field` to filter through one relation.
    pub field: String,
    pub op: FilterOp,
    #[serde(default)]
    pub value: Value,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Dir {
    #[default]
    Asc,
    Desc,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Sort {
    /// A field, built-in column, or for grouped queries a measure's `as` name or `count`.
    pub field: String,
    #[serde(default)]
    pub dir: Dir,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Bucket {
    Day,
    Week,
    Month,
    Quarter,
    Year,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct GroupBy {
    pub field: String,
    /// For dates and times, counted in the workspace's time zone. Weeks start on Monday.
    #[serde(default)]
    pub bucket: Option<Bucket>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Agg {
    Count,
    Sum,
    Avg,
    Min,
    Max,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Measure {
    #[serde(rename = "fn")]
    pub fn_: Agg,
    #[serde(default)]
    pub field: Option<String>,
    #[serde(rename = "as")]
    pub as_: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct Query {
    #[serde(rename = "type")]
    pub type_: String,
    #[serde(default, rename = "where")]
    pub where_: Vec<Filter>,
    /// Words to find anywhere in the record's text.
    #[serde(default)]
    pub search: Option<String>,
    #[serde(default)]
    pub sort: Vec<Sort>,
    /// Rows to return, 50 unless given, at most 1000. With `group_by`, groups to return, at most
    /// 2000; they are sorted over all groups first, so the first ones are the true first ones.
    #[serde(default)]
    pub limit: Option<u32>,
    #[serde(default)]
    pub offset: Option<u32>,
    #[serde(default)]
    pub group_by: Vec<GroupBy>,
    #[serde(default)]
    pub measures: Vec<Measure>,
    #[serde(default)]
    pub include_archived: bool,
    /// Return the ids of the records behind each group, so any figure can be opened.
    #[serde(default)]
    pub with_ids: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Group {
    /// The group's values by field, ready to use as `eq` filters for drilling down.
    pub key: Map<String, Value>,
    pub count: u64,
    /// Numbers for plain measures; a list of `{minor, currency}` for money, one per currency.
    pub measures: Map<String, Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ids: Option<Vec<String>>,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct QueryResult {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rows: Option<Vec<Object>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub groups: Option<Vec<Group>>,
    /// Records matching the filters, before limit and offset.
    pub total: u64,
    /// With `group_by`: how many groups there are. When `groups` holds fewer, the list is cut and
    /// must say so, as "2,000 of 7,412 groups shown". Every figure in a group counts all its
    /// records, and `total` counts every record, cut or not; never add the groups up for a total.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub groups_total: Option<u64>,
}

/// The most groups a query returns.
pub const GROUPS_SHOWN: u64 = 2000;
/// The most groups a query adds up before sorting; more is refused rather than cut unsorted.
pub const GROUPS_READ: u64 = 100_000;

/// A resolved column: SQL text built only from checked names, plus its kind.
struct Col {
    alias: &'static str,
    sql: String,
    kind: FieldKind,
    field: Option<FieldDef>,
}

fn builtin_col(name: &str, alias: &'static str) -> Option<Col> {
    let (sql, kind) = match name {
        "id" => ("id", FieldKind::Text),
        "title" => ("title", FieldKind::Text),
        "state" => ("state", FieldKind::Select),
        "created_at" => ("created_at", FieldKind::Datetime),
        "updated_at" => ("updated_at", FieldKind::Datetime),
        "version" => ("version", FieldKind::Integer),
        _ => return None,
    };
    Some(Col { alias, sql: format!("{alias}.{sql}"), kind, field: None })
}

fn col(t: &TypeDef, name: &str, alias: &'static str) -> Result<Col> {
    if let Some(c) = builtin_col(name, alias) {
        return Ok(c);
    }
    let f = t.field(name).filter(|_| types::valid_key(name)).ok_or_else(|| {
        Error::invalid(format!("{} have no field called \"{name}\".", t.plural)).recovery(format!(
            "Use one of: title, state, created_at, updated_at, {}.",
            t.live_fields().map(|f| f.key.as_str()).collect::<Vec<_>>().join(", ")
        ))
    })?;
    if f.kind == FieldKind::Computed {
        return Err(Error::invalid(format!(
            "\"{}\" is worked out when read, so it cannot be filtered, sorted or grouped.",
            f.title
        )));
    }
    let part = (f.kind == FieldKind::Money).then_some("minor");
    Ok(Col {
        alias,
        sql: format!("json_extract({alias}.fields, {})", types::json_path(&f.key, part)),
        kind: f.kind,
        field: Some(f.clone()),
    })
}
fn currency_sql(f: &FieldDef, alias: &str) -> String {
    format!("json_extract({alias}.fields, {})", types::json_path(&f.key, Some("currency")))
}

fn sql_value(kind: FieldKind, v: &Value, place: &Place) -> Result<Sql> {
    use FieldKind::*;
    let bad = || Error::invalid(format!("{v} is not a value that field can hold."));
    Ok(match (kind, v) {
        (_, Value::Null) => Sql::Null,
        (Money, Value::Object(o)) => Sql::Integer(o.get("minor").and_then(Value::as_i64).ok_or_else(bad)?),
        (Money | Integer | Datetime, Value::Number(n)) => Sql::Integer(n.as_i64().ok_or_else(bad)?),
        (Number, Value::Number(n)) => {
            n.as_i64().map_or_else(|| Sql::Real(n.as_f64().unwrap_or(0.0)), Sql::Integer)
        }
        (Boolean, Value::Bool(b)) => Sql::Integer(i64::from(*b)),
        (Date, Value::String(s)) => Sql::Text(util::fmt_date(util::parse_date(s)?)),
        (Datetime, Value::String(s)) => Sql::Integer(place.moment(s, true)?),
        (_, Value::String(s)) => Sql::Text(s.clone()),
        (_, Value::Number(n)) => {
            n.as_i64().map_or_else(|| Sql::Real(n.as_f64().unwrap_or(0.0)), Sql::Integer)
        }
        (_, Value::Bool(b)) => Sql::Integer(i64::from(*b)),
        _ => return Err(bad()),
    })
}

struct Built {
    sql: String,
    params: Vec<Sql>,
}

fn many(c: &Col) -> bool {
    matches!(c.kind, FieldKind::MultiSelect)
        || c.field
            .as_ref()
            .is_some_and(|f| f.kind == FieldKind::Relation && f.cardinality == Cardinality::Many)
}

fn condition(
    c: &Col,
    flt: &Filter,
    place: &Place,
    today: NaiveDate,
    params: &mut Vec<Sql>,
) -> Result<String> {
    use FilterOp::*;
    let s = &c.sql;
    let bind = |v: &Value, params: &mut Vec<Sql>| -> Result<()> {
        params.push(sql_value(c.kind, v, place)?);
        Ok(())
    };
    let base = match flt.op {
        Eq | Ne | Gt | Gte | Lt | Lte if many(c) && matches!(flt.op, Eq) => {
            bind(&flt.value, params)?;
            format!("EXISTS (SELECT 1 FROM json_each({s}) WHERE value = ?)")
        }
        Eq => {
            bind(&flt.value, params)?;
            format!("{s} = ?")
        }
        Ne => {
            bind(&flt.value, params)?;
            if many(c) {
                format!("NOT EXISTS (SELECT 1 FROM json_each({s}) WHERE value = ?)")
            } else {
                format!("({s} IS NULL OR {s} <> ?)")
            }
        }
        Gt | Gte | Lt | Lte => {
            bind(&flt.value, params)?;
            let op = match flt.op {
                Gt => ">",
                Gte => ">=",
                Lt => "<",
                _ => "<=",
            };
            format!("{s} {op} ?")
        }
        In => {
            let items = flt.value.as_array().ok_or_else(|| Error::invalid("`in` needs a list of values."))?;
            if items.is_empty() || items.len() > 500 {
                return Err(Error::invalid("`in` takes between 1 and 500 values."));
            }
            for v in items {
                bind(v, params)?;
            }
            let marks = vec!["?"; items.len()].join(",");
            if many(c) {
                format!("EXISTS (SELECT 1 FROM json_each({s}) WHERE value IN ({marks}))")
            } else {
                format!("{s} IN ({marks})")
            }
        }
        Contains => {
            let v = flt.value.as_str().ok_or_else(|| Error::invalid("`contains` needs some text."))?;
            params.push(Sql::Text(v.to_lowercase()));
            if many(c) {
                format!("EXISTS (SELECT 1 FROM json_each({s}) WHERE lower(value) = ?)")
            } else {
                format!("instr(lower({s}), ?) > 0")
            }
        }
        Empty => {
            if many(c) {
                format!("coalesce(json_array_length({s}),0) = 0")
            } else {
                format!("({s} IS NULL OR {s} = '')")
            }
        }
        NotEmpty => {
            if many(c) {
                format!("coalesce(json_array_length({s}),0) > 0")
            } else {
                format!("({s} IS NOT NULL AND {s} <> '')")
            }
        }
        WithinDays => {
            let (past, n) = match &flt.value {
                Value::Number(n) => (true, n.as_i64()),
                Value::Object(o) => match (o.get("past"), o.get("next")) {
                    (Some(p), _) => (true, p.as_i64()),
                    (_, Some(x)) => (false, x.as_i64()),
                    _ => (true, None),
                },
                _ => (true, None),
            };
            let n = n
                .filter(|n| (0..=3650).contains(n))
                .ok_or_else(|| Error::invalid("`within_days` needs a number of days, 0 to 3650."))?;
            let (from, to) = if past {
                (today - chrono::Days::new(n as u64), today)
            } else {
                (today, today + chrono::Days::new(n as u64))
            };
            match c.kind {
                FieldKind::Date => {
                    params.push(Sql::Text(util::fmt_date(from)));
                    params.push(Sql::Text(util::fmt_date(to)));
                }
                FieldKind::Datetime => {
                    params.push(Sql::Integer(place.start_of(from)));
                    params.push(Sql::Integer(place.start_of(to + chrono::Days::new(1)) - 1));
                }
                _ => return Err(Error::invalid("`within_days` works on dates and times.")),
            }
            format!("{s} BETWEEN ? AND ?")
        }
    };
    // A money filter given as {minor, currency} also checks the currency.
    let cur = match (&c.field, &flt.value) {
        (Some(f), Value::Object(o)) if f.kind == FieldKind::Money => {
            o.get("currency").and_then(Value::as_str).map(|cy| {
                params.push(Sql::Text(cy.to_uppercase()));
                format!(" AND {} = ?", currency_sql(f, c.alias))
            })
        }
        _ => None,
    };
    Ok(format!("{base}{}", cur.unwrap_or_default()))
}

/// FTS5 query from plain words: each word is quoted and prefix-matched, all must appear.
pub fn fts_query(text: &str) -> Option<String> {
    let words: Vec<String> = text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .take(12)
        .map(|w| format!("\"{}\"*", w.to_lowercase()))
        .collect();
    (!words.is_empty()).then(|| words.join(" "))
}

fn where_clause(
    c: &Connection,
    ws: &str,
    t: &TypeDef,
    q: &Query,
    place: &Place,
    today: NaiveDate,
    hidden: &BTreeSet<String>,
) -> Result<Built> {
    let mut params: Vec<Sql> = vec![Sql::Text(ws.into()), Sql::Text(t.name.clone())];
    let mut parts = vec!["o.workspace_id = ?".to_string(), "o.type = ?".into(), objects::live_sql("o")];
    let mut relation_scope = "";
    if !hidden.is_empty() {
        params.push(Sql::Text(serde_json::to_string(hidden)?));
        parts.push("o.id NOT IN (SELECT value FROM json_each(?3))".into());
        relation_scope = "AND r.id NOT IN (SELECT value FROM json_each(?3))";
    }
    if !q.include_archived {
        parts.push("o.archived_at IS NULL".into());
    }
    if q.where_.len() > 20 {
        return Err(Error::invalid("Use at most 20 filters."));
    }
    for flt in &q.where_ {
        if let Some((rel, sub)) = flt.field.split_once('.') {
            let f =
                t.field(rel).filter(|f| f.kind == FieldKind::Relation && types::valid_key(rel)).ok_or_else(
                    || Error::invalid(format!("\"{rel}\" is not a link of {}.", t.plural.to_lowercase())),
                )?;
            let target = match f.to.as_slice() {
                [] => None,
                many => {
                    let found: Vec<TypeDef> = many
                        .iter()
                        .filter_map(|n| types::get(c, ws, n).ok())
                        .filter(|tt| builtin_col(sub, "r").is_some() || tt.field(sub).is_some())
                        .collect();
                    Some(found.into_iter().next().ok_or_else(|| {
                        Error::invalid(format!("Records linked by \"{rel}\" have no field \"{sub}\"."))
                    })?)
                }
            };
            let rc = match &target {
                Some(tt) => col(tt, sub, "r")?,
                None => builtin_col(sub, "r")
                    .ok_or_else(|| Error::invalid(format!("Filter \"{rel}\" by title or state.")))?,
            };
            let cond = condition(&rc, flt, place, today, &mut params)?;
            parts.push(format!(
                "EXISTS (SELECT 1 FROM object_links l JOIN objects r ON r.id = l.to_id
                WHERE l.from_id = o.id AND l.workspace_id = o.workspace_id AND r.workspace_id = o.workspace_id
                AND l.rel = '{rel}' {relation_scope} AND {} AND {cond})",
                objects::live_sql("r")
            ));
        } else {
            let cc = col(t, &flt.field, "o")?;
            parts.push(condition(&cc, flt, place, today, &mut params)?);
        }
    }
    if let Some(m) = q.search.as_deref().and_then(fts_query) {
        params.push(Sql::Text(m));
        parts.push("o.seq IN (SELECT rowid FROM objects_fts WHERE objects_fts MATCH ?)".into());
    }
    Ok(Built { sql: parts.join(" AND "), params })
}

fn bucket_sql(cc: &Col, b: Option<Bucket>, tz: &str) -> Result<String> {
    match (b, cc.kind) {
        (None, _) => Ok(cc.sql.clone()),
        (Some(b), FieldKind::Date | FieldKind::Datetime) => {
            let unit = match b {
                Bucket::Day => "day",
                Bucket::Week => "week",
                Bucket::Month => "month",
                Bucket::Quarter => "quarter",
                Bucket::Year => "year",
            };
            // `tz` comes from chrono-tz's own name list, so it is a safe literal.
            Ok(format!("chausar_bucket({}, '{unit}', '{tz}')", cc.sql))
        }
        _ => Err(Error::invalid("Only dates and times can be grouped by day, week, month, quarter or year.")),
    }
}

/// `chausar_bucket(value, unit, tz)`: the calendar bucket of a date or a millisecond time, in the
/// workspace's time zone.
pub fn register(c: &Connection) -> Result<()> {
    c.create_scalar_function(
        "chausar_bucket",
        3,
        FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC,
        |ctx| {
            let unit: String = ctx.get(1)?;
            let tz: chrono_tz::Tz = ctx.get::<String>(2)?.parse().unwrap_or(chrono_tz::UTC);
            let day = match ctx.get_raw(0) {
                rusqlite::types::ValueRef::Integer(ms) => {
                    tz.timestamp_millis_opt(ms).single().map(|d| d.date_naive())
                }
                rusqlite::types::ValueRef::Text(t) => {
                    std::str::from_utf8(t).ok().and_then(|s| NaiveDate::parse_from_str(s, "%Y-%m-%d").ok())
                }
                _ => None,
            };
            Ok(day.map(|d| bucket_label(d, &unit)))
        },
    )?;
    Ok(())
}
pub fn bucket_label(d: NaiveDate, unit: &str) -> String {
    match unit {
        "week" => util::fmt_date(d - chrono::Days::new(d.weekday().num_days_from_monday() as u64)),
        "month" => format!("{:04}-{:02}", d.year(), d.month()),
        "quarter" => format!("{:04}-Q{}", d.year(), (d.month() - 1) / 3 + 1),
        "year" => format!("{:04}", d.year()),
        _ => util::fmt_date(d),
    }
}

fn to_json(v: rusqlite::types::Value) -> Value {
    match v {
        Sql::Null => Value::Null,
        Sql::Integer(i) => json!(i),
        Sql::Real(f) => json!(f),
        Sql::Text(s) => json!(s),
        Sql::Blob(_) => Value::Null,
    }
}
struct P<'a>(&'a [Sql]);
impl P<'_> {
    fn refs(&self) -> Vec<&dyn ToSql> {
        self.0.iter().map(|v| v as &dyn ToSql).collect()
    }
}

pub fn run(c: &Connection, ws: &str, q: &Query, now: Ms) -> Result<QueryResult> {
    run_visible(c, ws, q, now, &BTreeSet::new())
}

pub(crate) fn run_visible(
    c: &Connection,
    ws: &str,
    q: &Query,
    now: Ms,
    hidden: &BTreeSet<String>,
) -> Result<QueryResult> {
    register(c)?;
    let t = types::get(c, ws, &q.type_)?;
    let place = util::place(c, ws)?;
    let today = place.day(now);
    let w = where_clause(c, ws, &t, q, &place, today, hidden)?;
    let total: u64 = c.query_row(
        &format!("SELECT count(*) FROM objects o WHERE {}", w.sql),
        P(&w.params).refs().as_slice(),
        |r| r.get::<_, i64>(0),
    )? as u64;
    if q.group_by.is_empty() && q.measures.is_empty() {
        let mut order: Vec<String> = Vec::new();
        for s in q.sort.iter().take(4) {
            let cc = col(&t, &s.field, "o")?;
            order.push(format!("{} {}", cc.sql, if s.dir == Dir::Desc { "DESC" } else { "ASC" }));
        }
        if order.is_empty() {
            order.push("o.updated_at DESC".into());
        }
        order.push("o.seq DESC".into());
        let limit = q.limit.unwrap_or(50).min(1000);
        let mut params = w.params.clone();
        params.push(Sql::Integer(limit as i64));
        params.push(Sql::Integer(q.offset.unwrap_or(0) as i64));
        let cols = objects::COLS.split(", ").map(|c| format!("o.{c}")).collect::<Vec<_>>().join(", ");
        let mut st = c.prepare(&format!(
            "SELECT {cols} FROM objects o WHERE {} ORDER BY {} LIMIT ? OFFSET ?",
            w.sql,
            order.join(", ")
        ))?;
        let mut rows: Vec<Object> =
            st.query_map(P(&params).refs().as_slice(), objects::row)?.collect::<rusqlite::Result<_>>()?;
        for r in &mut rows {
            objects::present(r, &t, today);
        }
        return Ok(QueryResult { rows: Some(rows), groups: None, total, groups_total: None });
    }
    if q.group_by.len() > 3 || q.measures.len() > 12 {
        return Err(Error::invalid("Group by at most 3 fields and use at most 12 measures."));
    }
    let tz = place.tz.name();
    let mut keys: Vec<(String, String)> = Vec::new();
    for g in &q.group_by {
        let cc = col(&t, &g.field, "o")?;
        if many(&cc) {
            return Err(Error::invalid("Lists and multi-links cannot be grouped."));
        }
        keys.push((g.field.clone(), bucket_sql(&cc, g.bucket, tz)?));
    }
    let key_sql: Vec<&str> = keys.iter().map(|k| k.1.as_str()).collect();
    let group_clause =
        if keys.is_empty() { String::new() } else { format!(" GROUP BY {}", key_sql.join(", ")) };
    let select_keys = if keys.is_empty() { String::new() } else { format!("{}, ", key_sql.join(", ")) };
    // Plain measures in one pass.
    let mut plain: Vec<(&Measure, String)> = Vec::new();
    let mut money: Vec<(&Measure, Col)> = Vec::new();
    for m in &q.measures {
        if !types::valid_key(&m.as_.replace('-', "_")) {
            return Err(Error::invalid("Name each measure with letters, digits and underscores."));
        }
        match (m.fn_, &m.field) {
            (Agg::Count, None) => plain.push((m, "count(*)".into())),
            (Agg::Count, Some(f)) => plain.push((m, format!("count({})", col(&t, f, "o")?.sql))),
            (_, None) => return Err(Error::invalid(format!("\"{}\" needs a field to add up.", m.as_))),
            (agg, Some(f)) => {
                let cc = col(&t, f, "o")?;
                if !cc.kind.numeric()
                    && !(matches!(agg, Agg::Min | Agg::Max)
                        && matches!(cc.kind, FieldKind::Date | FieldKind::Datetime))
                {
                    return Err(Error::invalid(format!(
                        "\"{f}\" is not a number, so it cannot be added up."
                    )));
                }
                if cc.kind == FieldKind::Money {
                    money.push((m, cc));
                } else {
                    let func = match agg {
                        Agg::Sum => "sum",
                        Agg::Avg => "avg",
                        Agg::Min => "min",
                        _ => "max",
                    };
                    plain.push((m, format!("{func}({})", cc.sql)));
                }
            }
        }
    }
    let ids_sql = if q.with_ids {
        if total > 20_000 {
            return Err(Error::invalid("That is too many records to list behind each figure.")
                .recovery("Add a filter, then open the figure again."));
        }
        ", group_concat(o.id)"
    } else {
        ""
    };
    let groups_total: u64 = if keys.is_empty() {
        1
    } else {
        c.query_row(
            &format!("SELECT count(*) FROM (SELECT 1 FROM objects o WHERE {}{group_clause})", w.sql),
            P(&w.params).refs().as_slice(),
            |r| r.get::<_, i64>(0),
        )? as u64
    };
    if groups_total > GROUPS_READ {
        return Err(Error::invalid(format!(
            "These records make {groups_total} groups, more than {GROUPS_READ} can be added up and sorted at once."
        ))
        .recovery("Add a filter, or group by a longer period."));
    }
    let measure_sql: String = plain.iter().map(|(_, s)| format!(", {s}")).collect();
    let sql = format!(
        "SELECT {select_keys}count(*){measure_sql}{ids_sql} FROM objects o WHERE {}{group_clause} ORDER BY {}",
        w.sql,
        if keys.is_empty() { "1".into() } else { key_sql.join(", ") }
    );
    let n = keys.len();
    let mut groups: Vec<Group> = Vec::new();
    let mut index: BTreeMap<String, usize> = BTreeMap::new();
    {
        let mut st = c.prepare(&sql)?;
        let mut rows = st.query(P(&w.params).refs().as_slice())?;
        while let Some(r) = rows.next()? {
            let mut key = Map::new();
            for (i, (name, _)) in keys.iter().enumerate() {
                key.insert(name.clone(), to_json(r.get(i)?));
            }
            let count: i64 = r.get(n)?;
            let mut measures = Map::new();
            for (j, (m, _)) in plain.iter().enumerate() {
                measures.insert(m.as_.clone(), to_json(r.get(n + 1 + j)?));
            }
            let ids = q.with_ids.then(|| {
                r.get::<_, Option<String>>(n + 1 + plain.len())
                    .ok()
                    .flatten()
                    .map(|s| s.split(',').map(str::to_string).collect())
                    .unwrap_or_default()
            });
            index.insert(Value::Object(key.clone()).to_string(), groups.len());
            groups.push(Group { key, count: count as u64, measures, ids });
        }
    }
    // Money measures: one pass each, split by currency, never converted.
    for (m, cc) in money {
        let f = cc.field.clone().ok_or_else(|| Error::internal("money column without field"))?;
        let cur = currency_sql(&f, "o");
        let st_sql = format!(
            "SELECT {select_keys}{cur}, sum({c}), count({c}), min({c}), max({c}) FROM objects o WHERE {} AND {c} IS NOT NULL{} ORDER BY 1",
            w.sql,
            if keys.is_empty() { format!(" GROUP BY {cur}") } else { format!("{group_clause}, {cur}") },
            c = cc.sql,
        );
        let mut st = c.prepare(&st_sql)?;
        let mut rows = st.query(P(&w.params).refs().as_slice())?;
        while let Some(r) = rows.next()? {
            let mut key = Map::new();
            for (i, (name, _)) in keys.iter().enumerate() {
                key.insert(name.clone(), to_json(r.get(i)?));
            }
            let currency: String = r.get::<_, Option<String>>(n)?.unwrap_or_default();
            let (sum, cnt, min, max): (i64, i64, i64, i64) =
                (r.get(n + 1)?, r.get(n + 2)?, r.get(n + 3)?, r.get(n + 4)?);
            let minor = match m.fn_ {
                Agg::Sum => sum,
                Agg::Avg => chausar_kernel::money::div_round(sum as i128, cnt.max(1) as i128)?,
                Agg::Min => min,
                _ => max,
            };
            let money = Money::new(minor, &currency)?;
            let Some(&gi) = index.get(&Value::Object(key).to_string()) else { continue };
            let slot = groups[gi].measures.entry(m.as_.clone()).or_insert_with(|| json!([]));
            if let Value::Array(a) = slot {
                a.push(serde_json::to_value(money)?);
            }
        }
        for g in &mut groups {
            g.measures.entry(m.as_.clone()).or_insert_with(|| json!([]));
        }
    }
    if let Some(s) = q.sort.first() {
        let desc = s.dir == Dir::Desc;
        let num = |g: &Group| -> f64 {
            if s.field == "count" {
                return g.count as f64;
            }
            match g.measures.get(&s.field).or_else(|| g.key.get(&s.field)) {
                Some(Value::Number(n)) => n.as_f64().unwrap_or(0.0),
                Some(Value::Array(a)) => {
                    a.first().and_then(|m| m.get("minor")).and_then(Value::as_f64).unwrap_or(0.0)
                }
                _ => 0.0,
            }
        };
        let is_key = keys.iter().any(|k| k.0 == s.field);
        if is_key {
            groups.sort_by(|a, b| {
                let o =
                    a.key.get(&s.field).map(Value::to_string).cmp(&b.key.get(&s.field).map(Value::to_string));
                if desc { o.reverse() } else { o }
            });
        } else {
            groups.sort_by(|a, b| {
                let o = num(a).partial_cmp(&num(b)).unwrap_or(std::cmp::Ordering::Equal);
                if desc { o.reverse() } else { o }
            });
        }
    }
    groups.truncate(q.limit.map_or(GROUPS_SHOWN, |l| u64::from(l).min(GROUPS_SHOWN)) as usize);
    Ok(QueryResult { rows: None, groups: Some(groups), total, groups_total: Some(groups_total) })
}
