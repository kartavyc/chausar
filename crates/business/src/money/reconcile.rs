//! Bank statement reconciliation: import a CSV (preview first), suggest which invoice each credit
//! settles, and record the payment only when the owner confirms. Lines are deduplicated, so the
//! same statement can be imported twice.

use super::docs::{minor, text};
use super::machines::{BankLineEvent, BankLineMachine};
use super::payments::{self, Allocation, Amount, ExpenseInput, PaymentInput};
use super::reports::of_type;
use crate::objects::Object;
use crate::util;
use chausar_kernel::{Code, Error, Money, Result, Tx, new_id};
use chrono::NaiveDate;
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema, PartialEq)]
pub struct Mapping {
    /// Column holding the date.
    pub date: usize,
    /// One signed amount column, or separate credit and debit columns.
    #[serde(default)]
    pub amount: Option<usize>,
    #[serde(default)]
    pub credit: Option<usize>,
    #[serde(default)]
    pub debit: Option<usize>,
    pub description: usize,
    /// A column that says `Dr` or `Cr` for the amount beside it, when the amount itself has no sign.
    #[serde(default)]
    pub mark: Option<usize>,
    #[serde(default)]
    pub reference: Option<usize>,
    /// `dmy` (31/12/2026, the default for India) or `mdy`. ISO dates always work.
    #[serde(default)]
    pub day_first: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ImportInput {
    pub csv: String,
    #[serde(default)]
    pub mapping: Option<Mapping>,
    #[serde(default)]
    pub currency: Option<String>,
    /// Only show what would be imported.
    #[serde(default)]
    pub preview: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct BankLine {
    pub id: String,
    pub on_date: String,
    /// Money in is positive, money out negative.
    pub amount_minor: i64,
    pub currency: String,
    pub description: String,
    pub reference: Option<String>,
    pub state: String,
    pub payment_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ImportResult {
    pub headers: Vec<String>,
    pub mapping: Mapping,
    pub lines: Vec<BankLine>,
    /// Rows that could not be read, with the reason.
    pub problems: Vec<String>,
    pub added: usize,
    pub already_there: usize,
}

fn guess(headers: &[String]) -> Result<Mapping> {
    let find =
        |words: &[&str]| headers.iter().position(|h| words.iter().any(|w| h.to_lowercase().contains(w)));
    let date = find(&["date"]).ok_or_else(|| {
        Error::invalid("No date column found.").recovery("Give a mapping with the date column.")
    })?;
    let description =
        find(&["description", "narration", "particular", "details", "remarks"]).unwrap_or(date + 1);
    let mark = find(&["dr/cr", "dr / cr", "cr/dr", "debit/credit", "debit / credit"]);
    let credit = find(&["credit", "deposit", "paid in"]).filter(|c| Some(*c) != mark);
    let debit = find(&["debit", "withdrawal", "paid out"]).filter(|c| Some(*c) != mark);
    let amount = if credit.is_none() { find(&["amount", "value"]) } else { None };
    if amount.is_none() && credit.is_none() {
        return Err(Error::invalid("No amount column found.")
            .recovery("Give a mapping with amount, or credit and debit columns."));
    }
    Ok(Mapping {
        date,
        amount,
        credit,
        debit,
        description,
        mark,
        reference: find(&["ref", "cheque", "utr"]),
        day_first: None,
    })
}

pub fn parse_day(s: &str, day_first: bool) -> Result<NaiveDate> {
    let s = s.trim();
    if let Ok(d) = util::parse_date(s) {
        return Ok(d);
    }
    for f in if day_first {
        ["%d/%m/%Y", "%d-%m-%Y", "%d.%m.%Y", "%d %b %Y"]
    } else {
        ["%m/%d/%Y", "%m-%d-%Y", "%m.%d.%Y", "%b %d %Y"]
    } {
        if let Ok(d) = NaiveDate::parse_from_str(s, f) {
            return Ok(d);
        }
    }
    Err(Error::invalid(format!("\"{s}\" is not a date I can read.")))
}

/// Bank figures come as `1,234.50`, `-20.00` or `(20.00)`; an empty cell or a dash is no amount.
pub fn parse_amount(s: &str, cur: &str) -> Result<Option<i64>> {
    match s.trim() {
        "" | "-" => Ok(None),
        t => Ok(Some(Money::parse(t, cur)?.minor)),
    }
}

/// An amount as a bank writes it: signed (`-20.00`, `(20.00)`), or marked `DR` (money out) or
/// `CR` (money in), in the cell or in a column beside it. A statement is a customer's view, so DR is out.
pub fn parse_marked(cell: &str, mark: &str, cur: &str) -> Result<Option<i64>> {
    let cell = cell.trim();
    if matches!(cell, "" | "-") {
        return Ok(None);
    }
    let whole = if mark.trim().is_empty() { cell.to_string() } else { format!("{cell} {}", mark.trim()) };
    Ok(Some(super::amount::marked(&whole, cur, true)?.minor))
}

fn to_line(r: &rusqlite::Row) -> rusqlite::Result<BankLine> {
    Ok(BankLine {
        id: r.get(0)?,
        on_date: r.get(1)?,
        amount_minor: r.get(2)?,
        currency: r.get(3)?,
        description: r.get(4)?,
        reference: r.get(5)?,
        state: r.get(6)?,
        payment_id: r.get(7)?,
    })
}
const LINE_COLS: &str = "id, on_date, amount_minor, currency, description, reference, state, payment_id";

pub fn import(tx: &Tx, ws: &str, i: ImportInput) -> Result<ImportResult> {
    let place = util::place(tx, ws)?;
    let cur = i.currency.unwrap_or(place.currency.clone()).to_uppercase();
    let rows = util::csv_parse(&i.csv)?;
    let (headers, body) = rows.split_first().ok_or_else(|| Error::invalid("The file is empty."))?;
    if body.len() > 20_000 {
        return Err(Error::invalid("At most 20,000 lines at a time."));
    }
    let map = match i.mapping {
        Some(m) => m,
        None => guess(headers)?,
    };
    let day_first = map.day_first.unwrap_or(place.currency == "INR" || place.tz.name() != "America/New_York");
    let cell = |r: &Vec<String>, c: Option<usize>| {
        c.and_then(|c| r.get(c)).map(|s| s.trim().to_string()).unwrap_or_default()
    };
    let mut lines = Vec::new();
    let mut problems = Vec::new();
    let mut seen: std::collections::HashMap<String, usize> = Default::default();
    let (mut added, mut already) = (0, 0);
    for (n, r) in body.iter().enumerate() {
        if r.iter().all(|c| c.trim().is_empty()) {
            continue;
        }
        let parsed = (|| -> Result<Option<(NaiveDate, i64)>> {
            let d = parse_day(&cell(r, Some(map.date)), day_first)?;
            let a = match map.amount {
                Some(c) => parse_marked(&cell(r, Some(c)), &cell(r, map.mark), &cur)?,
                None => {
                    let cr = parse_amount(&cell(r, map.credit), &cur)?.unwrap_or(0).abs();
                    let dr = parse_amount(&cell(r, map.debit), &cur)?.unwrap_or(0).abs();
                    (cr != 0 || dr != 0).then_some(cr - dr)
                }
            };
            Ok(a.filter(|a| *a != 0).map(|a| (d, a)))
        })();
        let (day, amount) = match parsed {
            Ok(Some(x)) => x,
            Ok(None) => continue,
            Err(e) => {
                problems.push(format!("Row {}: {}", n + 2, e.message));
                continue;
            }
        };
        let desc = cell(r, Some(map.description)).chars().take(500).collect::<String>();
        let reference = Some(cell(r, map.reference)).filter(|s| !s.is_empty());
        let base = format!(
            "{}|{amount}|{cur}|{desc}|{}",
            util::fmt_date(day),
            reference.clone().unwrap_or_default()
        );
        let k = seen.entry(base.clone()).or_insert(0);
        *k += 1;
        let digest = util::sha256_hex(format!("{base}|{k}").as_bytes());
        let existing: Option<BankLine> = tx
            .query_row(
                &format!("SELECT {LINE_COLS} FROM bank_lines WHERE workspace_id=? AND digest=?"),
                params![ws, digest],
                to_line,
            )
            .optional()?;
        if let Some(l) = existing {
            already += 1;
            lines.push(l);
            continue;
        }
        let line = BankLine {
            id: new_id("bnk"),
            on_date: util::fmt_date(day),
            amount_minor: amount,
            currency: cur.clone(),
            description: desc,
            reference,
            state: "unmatched".into(),
            payment_id: None,
        };
        if !i.preview {
            tx.execute(
                &format!("INSERT INTO bank_lines(workspace_id, digest, created_at, updated_at, {LINE_COLS}) VALUES(?,?,?,?,?,?,?,?,?,?,?,NULL)"),
                params![ws, digest, tx.now, tx.now, line.id, line.on_date, line.amount_minor, line.currency, line.description, line.reference, line.state],
            )?;
            added += 1;
        }
        lines.push(line);
    }
    if added > 0 {
        // Screens showing the statement need to know new lines came in.
        tx.emit(chausar_kernel::NewEvent::new(
            ws,
            "money",
            "statement_imported",
            ws,
            json!({"added": added, "already_there": already}),
        ))?;
    }
    Ok(ImportResult {
        headers: headers.clone(),
        mapping: map,
        lines,
        problems,
        added,
        already_there: already,
    })
}

pub fn line(c: &Connection, ws: &str, id: &str) -> Result<BankLine> {
    c.query_row(
        &format!("SELECT {LINE_COLS} FROM bank_lines WHERE workspace_id=? AND id=?"),
        params![ws, id],
        to_line,
    )
    .optional()?
    .ok_or_else(|| Error::not_found("statement line", id))
}

pub fn list(c: &Connection, ws: &str, state: Option<&str>) -> Result<Vec<BankLine>> {
    let mut q = c.prepare(&format!("SELECT {LINE_COLS} FROM bank_lines WHERE workspace_id=?1 AND (?2 IS NULL OR state=?2) ORDER BY on_date DESC, id LIMIT 2000"))?;
    Ok(q.query_map(params![ws, state], to_line)?.collect::<rusqlite::Result<_>>()?)
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Suggestion {
    pub line: String,
    pub invoice: String,
    pub number: Option<String>,
    pub balance_minor: i64,
    /// 0 to 100.
    pub score: u32,
    pub reasons: Vec<String>,
}

fn score(l: &BankLine, inv: &Object, customer: Option<&str>) -> (u32, Vec<String>) {
    let mut s = 0;
    let mut why = Vec::new();
    let bal = minor(&inv.fields, "balance");
    let total = minor(&inv.fields, "total");
    if l.amount_minor == bal {
        s += 60;
        why.push("The amount is exactly what is left to pay.".to_string());
    } else if l.amount_minor == total {
        s += 45;
        why.push("The amount is the invoice total.".into());
    } else if l.amount_minor < bal && bal > 0 {
        s += 15;
        why.push("Could be a part payment.".into());
    }
    let text_l = format!("{} {}", l.description, l.reference.clone().unwrap_or_default()).to_lowercase();
    if let Some(n) = text(&inv.fields, "number") {
        let tail = n.rsplit('/').next().unwrap_or(n).trim_start_matches('0');
        if text_l.contains(&n.to_lowercase())
            || (!tail.is_empty() && tail.len() >= 2 && text_l.contains(&format!("inv{tail}")))
        {
            s += 30;
            why.push(format!("The description mentions {n}."));
        }
    }
    if let Some(name) = customer {
        let first = name.split_whitespace().find(|w| w.len() >= 3).unwrap_or("").to_lowercase();
        if !first.is_empty() && text_l.contains(&first) {
            s += 20;
            why.push(format!("The description mentions {name}."));
        }
    }
    (s.min(100), why)
}

/// Up to three likely invoices for each unmatched money-in line. Nothing is recorded.
pub fn suggest(c: &Connection, ws: &str, only: Option<&str>) -> Result<Vec<Suggestion>> {
    let open = of_type(c, ws, "invoice", &["issued", "part_paid"], None)?;
    let mut names = std::collections::HashMap::new();
    for i in &open {
        if let Some(cu) = text(&i.fields, "customer")
            && !names.contains_key(cu)
        {
            let t = crate::objects::load_visible(c, ws, cu).map(|o| o.title).ok();
            names.insert(cu.to_string(), t);
        }
    }
    let mut out = Vec::new();
    for l in list(c, ws, Some("unmatched"))? {
        if l.amount_minor <= 0 || only.is_some_and(|o| o != l.id) {
            continue;
        }
        let mut cands: Vec<Suggestion> = open
            .iter()
            .filter(|i| text(&i.fields, "currency") == Some(l.currency.as_str()))
            .filter_map(|i| {
                let cu = text(&i.fields, "customer").and_then(|c| names.get(c).cloned().flatten());
                let (s, reasons) = score(&l, i, cu.as_deref());
                (s >= 30).then(|| Suggestion {
                    line: l.id.clone(),
                    invoice: i.id.clone(),
                    number: text(&i.fields, "number").map(str::to_string),
                    balance_minor: minor(&i.fields, "balance"),
                    score: s,
                    reasons,
                })
            })
            .collect();
        cands.sort_by(|a, b| b.score.cmp(&a.score).then(a.invoice.cmp(&b.invoice)));
        out.extend(cands.into_iter().take(3));
    }
    Ok(out)
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ConfirmInput {
    pub line: String,
    /// Money in: the invoice it pays, or a split.
    #[serde(default)]
    pub invoice: Option<String>,
    #[serde(default)]
    pub allocations: Vec<Allocation>,
    /// Money out: record it as an expense in this category.
    #[serde(default)]
    pub category: Option<String>,
    #[serde(default)]
    pub about: Option<String>,
}

/// The owner's yes: record the payment (or expense) for a statement line and mark it matched.
pub fn confirm(tx: &Tx, ws: &str, i: ConfirmInput) -> Result<Object> {
    let l = line(tx, ws, &i.line)?;
    if l.state != "unmatched" {
        return Err(Error::new(Code::NotAllowedNow, "That line is already matched or ignored."));
    }
    let made = if l.amount_minor > 0 {
        payments::record(
            tx,
            ws,
            PaymentInput {
                amount: Amount { amount_minor: Some(l.amount_minor), amount: None },
                currency: Some(l.currency.clone()),
                method: Some("bank_transfer".into()),
                received_on: Some(l.on_date.clone()),
                invoice: i.invoice,
                allocations: i.allocations,
                reference: l.reference.clone().or_else(|| Some(l.description.chars().take(80).collect())),
                bank_line: Some(l.id.clone()),
                ..Default::default()
            },
        )?
    } else {
        payments::expense(
            tx,
            ws,
            ExpenseInput {
                description: l.description.clone(),
                amount: Amount { amount_minor: Some(-l.amount_minor), amount: None },
                currency: Some(l.currency.clone()),
                spent_on: Some(l.on_date.clone()),
                category: i.category,
                about: i.about,
                ..Default::default()
            },
        )?
    };
    tx.advance::<BankLineMachine>(&l.id, BankLineEvent::Match, Some("confirmed by the owner"))?;
    tx.execute("UPDATE bank_lines SET payment_id=? WHERE id=?", params![made.id, l.id])?;
    tx.emit(chausar_kernel::NewEvent::new(
        ws,
        "money",
        "reconciled",
        &l.id,
        json!({"record": made.id, "amount_minor": l.amount_minor}),
    ))?;
    Ok(made)
}

pub fn ignore(tx: &Tx, ws: &str, id: &str, restore: bool) -> Result<BankLine> {
    line(tx, ws, id)?;
    tx.advance::<BankLineMachine>(
        id,
        if restore { BankLineEvent::Restore } else { BankLineEvent::Ignore },
        None,
    )?;
    tx.emit(chausar_kernel::NewEvent::new(
        ws,
        "money",
        if restore { "line_restored" } else { "line_set_aside" },
        id,
        json!({}),
    ))?;
    line(tx, ws, id)
}
