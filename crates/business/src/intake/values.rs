//! One cell of a client's file into one field's value, read for certain or refused with words the
//! client understands. Amounts go through `Money::parse` (via `money::amount` where the layout says
//! how they are marked); dates need their order unless they cannot be read two ways.

use super::spec::{Amounts, DateOrder};
use super::table::Cell;
use crate::money::amount;
use crate::types::{FieldDef, FieldKind};
use chausar_kernel::{Money, Result};
use chrono::NaiveDate;
use serde_json::{Value, json};

/// Why a cell could not be read, in a sentence that follows "Row 5, column Amount: ".
pub type Why = String;

pub struct How<'a> {
    pub currency: &'a str,
    pub amounts: Amounts,
    pub dates: Option<DateOrder>,
}

pub fn amount(cell: &str, how: &How) -> std::result::Result<Money, Why> {
    let r: Result<Money> = match how.amounts {
        Amounts::Plain => Money::parse(cell, how.currency),
        Amounts::DrOut => amount::marked(cell, how.currency, true),
        Amounts::DrIn => amount::marked(cell, how.currency, false),
        Amounts::DecimalComma => amount::decimal_comma(cell).and_then(|t| Money::parse(&t, how.currency)),
    };
    r.map_err(|_| format!("\"{}\" is not an amount that can be read for certain.", cell.trim()))
}

const MONTHS: [&str; 12] =
    ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];

fn month_word(s: &str) -> Option<u32> {
    let l = s.to_lowercase();
    if l.len() < 3 {
        return None;
    }
    MONTHS.iter().position(|m| l.starts_with(m)).map(|i| i as u32 + 1)
}

/// A day as clients write it. A workbook's own dates come as `2026-10-03` and are read as they are.
pub fn date(c: &Cell, order: Option<DateOrder>) -> std::result::Result<NaiveDate, Why> {
    let t = c.v.trim();
    let day_part = t.split([' ', 'T']).next().unwrap_or(t);
    if (c.kind.as_deref() == Some("date") || t.len() >= 10 && t.as_bytes().get(4) == Some(&b'-'))
        && let Ok(d) = NaiveDate::parse_from_str(&day_part[..day_part.len().min(10)], "%Y-%m-%d")
    {
        return Ok(d);
    }
    let parts: Vec<&str> = t.split(['/', '-', '.', ' ', ',']).filter(|p| !p.is_empty()).collect();
    let bad = || format!("\"{t}\" is not a date.");
    if parts.len() != 3 {
        return Err(bad());
    }
    let num = |s: &str| s.parse::<u32>().ok();
    let year = |s: &str| (s.len() == 4).then(|| s.parse::<i32>().ok()).flatten();
    let make = |y: i32, m: u32, d: u32| NaiveDate::from_ymd_opt(y, m, d).ok_or_else(bad);
    // A month written as a word cannot be read two ways: 5 Nov 2026, Nov 5 2026, 2026-Nov-05.
    if let Some(i) = parts.iter().position(|p| month_word(p).is_some()) {
        let m = month_word(parts[i]).unwrap_or(0);
        let rest: Vec<&str> = parts.iter().enumerate().filter(|(j, _)| *j != i).map(|(_, p)| *p).collect();
        return match (year(rest[0]), year(rest[1])) {
            (Some(y), None) => make(y, m, num(rest[1]).ok_or_else(bad)?),
            (None, Some(y)) => make(y, m, num(rest[0]).ok_or_else(bad)?),
            _ => Err(bad()),
        };
    }
    let (a, b, cc) = (parts[0], parts[1], parts[2]);
    if let Some(y) = year(a) {
        return make(y, num(b).ok_or_else(bad)?, num(cc).ok_or_else(bad)?);
    }
    let y = year(cc).ok_or_else(|| format!("\"{t}\" is not a date with the year written in full."))?;
    let (x, z) = (num(a).ok_or_else(bad)?, num(b).ok_or_else(bad)?);
    match order {
        Some(DateOrder::Dmy) => make(y, z, x),
        Some(DateOrder::Mdy) => make(y, x, z),
        Some(DateOrder::Ymd) => Err(bad()),
        // Only a day past 12 says which is which.
        None if x > 12 && z <= 12 => make(y, z, x),
        None if z > 12 && x <= 12 => make(y, x, z),
        None if x == z => make(y, x, z),
        None => Err(format!(
            "\"{t}\" could be read two ways; the layout must say whether the day or the month comes first."
        )),
    }
}

fn whole(t: &str) -> Option<i64> {
    let m = Money::parse(t, "JPY").ok()?;
    Some(m.minor)
}

/// The value of one field from one cell; `Null` for an empty cell.
pub fn value(f: &FieldDef, c: &Cell, how: &How) -> std::result::Result<Value, Why> {
    let t = c.v.trim();
    if t.is_empty() {
        return Ok(Value::Null);
    }
    use FieldKind::*;
    Ok(match f.kind {
        Money => {
            let m = amount(t, how)?;
            json!({"minor": m.minor, "currency": m.currency})
        }
        Integer => json!(whole(t).ok_or_else(|| format!("\"{t}\" is not a whole number."))?),
        Number => {
            // Read exactly as written: digits, one point, a sign; grouping commas only where they group.
            let m = crate::intake::values::decimal(t).ok_or_else(|| format!("\"{t}\" is not a number."))?;
            json!(m)
        }
        Boolean => match t.to_lowercase().as_str() {
            "yes" | "y" | "true" | "1" => json!(true),
            "no" | "n" | "false" | "0" => json!(false),
            _ => return Err(format!("\"{t}\" is neither yes nor no.")),
        },
        Date => json!(date(c, how.dates)?.format("%Y-%m-%d").to_string()),
        Datetime => {
            let d = date(c, how.dates)?;
            let time = t.split_once([' ', 'T']).map(|x| x.1.trim()).unwrap_or("");
            let tm = if time.is_empty() {
                chrono::NaiveTime::MIN
            } else {
                chrono::NaiveTime::parse_from_str(time, "%H:%M:%S")
                    .or_else(|_| chrono::NaiveTime::parse_from_str(time, "%H:%M"))
                    .map_err(|_| format!("\"{t}\" is not a date and time."))?
            };
            json!(d.and_time(tm).format("%Y-%m-%dT%H:%M:%S").to_string())
        }
        MultiSelect => {
            json!(t.split([';', '|']).map(str::trim).filter(|s| !s.is_empty()).collect::<Vec<_>>())
        }
        _ => json!(t),
    })
}

/// A plain decimal number as written, grouping commas allowed only where they group thousands.
pub fn decimal(t: &str) -> Option<f64> {
    let (neg, body) = match t.strip_prefix(['-', '\u{2212}']) {
        Some(b) => (true, b),
        None => (false, t.strip_prefix('+').unwrap_or(t)),
    };
    let (w, f) = body.split_once('.').unwrap_or((body, ""));
    // Money::parse checks the grouping; a currency with no decimals takes the whole part.
    let w = Money::parse(w, "JPY").ok()?.minor;
    if w < 0 || !f.bytes().all(|b| b.is_ascii_digit()) || (body.contains('.') && f.is_empty() && w == 0) {
        return None;
    }
    let v: f64 = format!("{w}.{}", if f.is_empty() { "0" } else { f }).parse().ok()?;
    Some(if neg { -v } else { v })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cell(v: &str) -> Cell {
        Cell { v: v.into(), kind: None, formula: false }
    }
    fn d(v: &str, o: Option<DateOrder>) -> std::result::Result<String, Why> {
        date(&cell(v), o).map(|d| d.to_string())
    }

    #[test]
    fn a_date_that_could_be_read_two_ways_needs_the_layout_to_say() {
        assert!(d("03/04/2026", None).unwrap_err().contains("could be read two ways"));
        assert_eq!(d("03/04/2026", Some(DateOrder::Dmy)).unwrap(), "2026-04-03");
        assert_eq!(d("03/04/2026", Some(DateOrder::Mdy)).unwrap(), "2026-03-04");
        assert_eq!(d("19/11/2026", None).unwrap(), "2026-11-19");
        assert_eq!(d("2026-11-05", None).unwrap(), "2026-11-05");
        assert_eq!(d("5 Nov 2026", None).unwrap(), "2026-11-05");
        assert_eq!(d("Nov 5, 2026", None).unwrap(), "2026-11-05");
        assert_eq!(d("05-Nov-2026", Some(DateOrder::Mdy)).unwrap(), "2026-11-05");
        assert!(d("03/04/26", Some(DateOrder::Dmy)).unwrap_err().contains("year written in full"));
        assert!(d("31/02/2026", Some(DateOrder::Dmy)).is_err());
        assert!(d("19/11/2026", Some(DateOrder::Mdy)).is_err());
        assert!(d("tomorrow", None).is_err());
    }

    #[test]
    fn numbers_are_read_as_written_or_refused() {
        assert_eq!(decimal("1,234.5"), Some(1234.5));
        assert_eq!(decimal("-0.25"), Some(-0.25));
        assert_eq!(decimal("12,50"), None);
        assert_eq!(decimal("1e5"), None);
        assert_eq!(decimal("12.5.1"), None);
        assert_eq!(whole("1,200"), Some(1200));
        assert_eq!(whole("12.5"), None);
    }

    #[test]
    fn amounts_follow_the_layout_and_never_lose_a_sign() {
        let how = |a| How { currency: "INR", amounts: a, dates: None };
        assert_eq!(amount("(500.00)", &how(Amounts::Plain)).unwrap().minor, -50_000);
        assert!(amount("500.00 DR", &how(Amounts::Plain)).is_err());
        assert_eq!(amount("500.00 DR", &how(Amounts::DrOut)).unwrap().minor, -50_000);
        assert_eq!(amount("500.00 DR", &how(Amounts::DrIn)).unwrap().minor, 50_000);
        assert_eq!(amount("1.234,50", &how(Amounts::DecimalComma)).unwrap().minor, 123_450);
        assert!(amount("12,50", &how(Amounts::Plain)).is_err());
    }
}
