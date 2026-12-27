//! Dates and money as people read them, and day counts for rules.

use crate::expr::Num;

/// Days since 1970-01-01 for `YYYY-MM-DD` (a longer timestamp is cut to its date).
pub fn day(s: &str) -> Option<i64> {
    let s = s.get(..10)?;
    let mut p = s.split('-');
    let (y, m, d): (i64, i64, i64) =
        (p.next()?.parse().ok()?, p.next()?.parse().ok()?, p.next()?.parse().ok()?);
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some(era * 146097 + doe - 719468)
}

/// `YYYY-MM-DD` for days since 1970-01-01.
pub fn iso(days: i64) -> String {
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// `19 November 2026`.
pub fn date(s: &str) -> Option<String> {
    let d = day(s)?;
    let i = iso(d);
    let m: usize = i[5..7].parse().ok()?;
    let dd: u32 = i[8..10].parse().ok()?;
    Some(format!("{dd} {} {}", MONTHS[m - 1], &i[..4]))
}

/// `November 2026`, from `2026-11`.
pub fn month_name(p: &str) -> String {
    match p.get(5..7).and_then(|m| m.parse::<usize>().ok()).filter(|m| (1..=12).contains(m)) {
        Some(m) => format!("{} {}", MONTHS[m - 1], &p[..4]),
        None => p.to_string(),
    }
}

fn symbol(currency: &str) -> Option<&'static str> {
    Some(match currency {
        "INR" => "₹",
        "USD" => "$",
        "EUR" => "€",
        "GBP" => "£",
        "JPY" => "¥",
        _ => return None,
    })
}

pub fn group(int: &str, indian: bool) -> String {
    let b = int.as_bytes();
    let mut parts: Vec<&str> = Vec::new();
    let mut end = b.len();
    let mut first = true;
    while end > 0 {
        let size = if first || !indian { 3 } else { 2 };
        let start = end.saturating_sub(size);
        parts.push(&int[start..end]);
        end = start;
        first = false;
    }
    parts.reverse();
    parts.join(",")
}

/// `₹1,88,000` for rupees (Indian grouping), `$1,880.50` for dollars. Whole amounts drop the
/// decimals; anything else shows two.
pub fn money(n: Num, currency: &str) -> String {
    let neg = n.0 < 0;
    let cents = (n.round(2).0.abs()) / 10_000;
    let (whole, frac) = (cents / 100, cents % 100);
    let mut s = group(&whole.to_string(), currency == "INR");
    if frac != 0 {
        s.push_str(&format!(".{frac:02}"));
    }
    let s = match symbol(currency) {
        Some(sym) => format!("{sym}{s}"),
        None => format!("{s} {currency}"),
    };
    if neg { format!("-{s}") } else { s }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_and_dates() {
        assert_eq!(day("1970-01-01"), Some(0));
        assert_eq!(day("2026-12-16").map(iso).as_deref(), Some("2026-12-16"));
        assert_eq!(day("2026-12-16").unwrap() - day("2026-11-19").unwrap(), 27);
        assert_eq!(day("2024-03-01").unwrap() - day("2024-02-28").unwrap(), 2);
        assert_eq!(date("2026-11-19").as_deref(), Some("19 November 2026"));
        assert_eq!(day("2026-13-01"), None);
    }

    #[test]
    fn money_grouping() {
        assert_eq!(money(Num::int(48000), "INR"), "₹48,000");
        assert_eq!(money(Num::int(188000), "INR"), "₹1,88,000");
        assert_eq!(money(Num::int(12345678), "INR"), "₹1,23,45,678");
        assert_eq!(money(Num::parse("1880.5").unwrap(), "USD"), "$1,880.50");
        assert_eq!(money(Num::int(500), "CHF"), "500 CHF");
    }
}
