//! Amounts as banks and marketplaces write them, turned into what `Money::parse` reads for certain.
//!
//! These never loosen the strict reading: each one changes only what a layout said about the file
//! (a DR or CR mark, a decimal comma) and hands the rest to `Money::parse`, which refuses anything
//! still unclear. Used by the bank screens and by client files read with a layout.

use chausar_kernel::{Error, Money, Result};

/// A debit or credit mark beside an amount.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    Dr,
    Cr,
}

fn mark_of(word: &str) -> Option<Mark> {
    match word.trim_end_matches('.').to_ascii_uppercase().as_str() {
        "DR" => Some(Mark::Dr),
        "CR" => Some(Mark::Cr),
        _ => None,
    }
}

/// Splits one `DR` or `CR` off the start or the end of a cell: `500.00 DR`, `Dr 500`, `500.00Cr.`.
fn split_mark(cell: &str) -> (Option<Mark>, &str) {
    let t = cell.trim();
    for n in [3, 2] {
        if let Some(tail) = t.len().checked_sub(n).and_then(|i| t.get(i..))
            && let Some(m) = mark_of(tail)
        {
            let rest = &t[..t.len() - n];
            // "500CR" and "500 CR" are marks; a word that ends in "cr" is not.
            if rest.ends_with(|c: char| c.is_ascii_digit() || c == ')' || c.is_whitespace()) {
                return (Some(m), rest.trim_end());
            }
        }
        if let Some(head) = t.get(..n)
            && let Some(m) = mark_of(head)
        {
            let rest = &t[n..];
            if rest.starts_with(|c: char| c.is_ascii_digit() || c.is_whitespace() || "₹$€£(".contains(c))
            {
                return (Some(m), rest.trim_start());
            }
        }
    }
    (None, t)
}

/// Reads an amount that may carry a DR or CR mark. With `dr_means_out`, DR is money going out
/// (negative) and CR money coming in, as on a customer's bank statement; without it the other way
/// round, as in a ledger kept from the bank's side. An amount with no mark is read as written. A
/// mark together with a minus sign or parentheses, or two marks, is refused: the sign would be
/// said twice and could contradict itself.
pub fn marked(cell: &str, cur: &str, dr_means_out: bool) -> Result<Money> {
    let (mark, rest) = split_mark(cell);
    let Some(mark) = mark else { return Money::parse(rest, cur) };
    let twice = || Error::invalid(format!("\"{}\" says whether it is in or out twice.", cell.trim()));
    if split_mark(rest).0.is_some() || rest.starts_with(['-', '\u{2212}', '+', '(']) || rest.ends_with(')') {
        return Err(twice());
    }
    let m = Money::parse(rest, cur)?;
    if m.minor < 0 {
        return Err(twice());
    }
    let out = (mark == Mark::Dr) == dr_means_out;
    Money::new(if out { -m.minor } else { m.minor }, &m.currency)
}

/// Rewrites an amount written with a decimal comma (`1.234,50`, `12,5`) the way `Money::parse`
/// reads it (`1,234.50`). Only for a file whose layout says the comma is the decimal sign; a cell
/// that has a point after its last comma is refused, because then it was not written that way.
pub fn decimal_comma(cell: &str) -> Result<String> {
    let t = cell.trim();
    let bad = || Error::invalid(format!("\"{t}\" is not an amount written with a decimal comma."));
    let (whole, frac) = match t.rsplit_once(',') {
        Some((w, f)) => (w, Some(f)),
        None => (t, None),
    };
    if frac.is_some_and(|f| f.contains('.')) || whole.contains(',') {
        return Err(bad());
    }
    let whole = whole.replace('.', ",");
    Ok(match frac {
        Some(f) => format!("{whole}.{f}"),
        None => whole,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(s: &str, out: bool) -> Result<i64> {
        marked(s, "INR", out).map(|m| m.minor)
    }

    #[test]
    fn a_mark_gives_the_sign_and_nothing_else_changes() {
        assert_eq!(m("500.00 DR", true).unwrap(), -50_000);
        assert_eq!(m("500.00 Cr", true).unwrap(), 50_000);
        assert_eq!(m("500.00CR.", true).unwrap(), 50_000);
        assert_eq!(m("Dr 1,250.50", true).unwrap(), -125_050);
        assert_eq!(m("500.00 DR", false).unwrap(), 50_000);
        assert_eq!(m("(500.00)", true).unwrap(), -50_000);
        assert_eq!(m("500.00", true).unwrap(), 50_000);
    }

    #[test]
    fn what_says_the_sign_twice_or_is_unclear_is_refused() {
        for s in ["-500 DR", "(500) DR", "500 DR CR", "DR 500 CR", "12,50 DR", "500 DRX", "five DR"] {
            assert!(m(s, true).is_err(), "{s} should be refused");
        }
    }

    #[test]
    fn a_decimal_comma_is_read_only_when_written_that_way() {
        assert_eq!(decimal_comma("1.234,50").unwrap(), "1,234.50");
        assert_eq!(decimal_comma("12,5").unwrap(), "12.5");
        assert_eq!(decimal_comma("-12,50").unwrap(), "-12.50");
        assert_eq!(Money::parse(&decimal_comma("1.234,50").unwrap(), "EUR").unwrap().minor, 123_450);
        assert!(decimal_comma("1,234.50").is_err());
        assert!(decimal_comma("1,2,3").is_err());
    }
}
