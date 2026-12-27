//! Small shared helpers: the workspace's calendar, CSV, keyed hashes.

use chausar_kernel::{Error, Ms, Result};
use chrono::{Datelike, NaiveDate, TimeZone};
use rusqlite::Connection;
use sha2::{Digest, Sha256};

/// The workspace's time zone and currency.
pub struct Place {
    pub tz: chrono_tz::Tz,
    pub currency: String,
    /// First month of the financial year (4 = April for India).
    pub fy_start: u32,
}
pub fn place(c: &Connection, ws: &str) -> Result<Place> {
    let w = chausar_kernel::base::workspace(c, ws)?;
    let tz: chrono_tz::Tz = w.timezone.parse().unwrap_or(chrono_tz::Asia::Kolkata);
    let fy_start = w
        .settings
        .get("fy_start_month")
        .and_then(|v| v.as_u64())
        .filter(|m| (1..=12).contains(m))
        .map(|m| m as u32)
        .unwrap_or(if w.currency == "INR" || w.timezone == "Asia/Kolkata" { 4 } else { 1 });
    Ok(Place { tz, currency: w.currency, fy_start })
}
impl Place {
    pub fn day(&self, at: Ms) -> NaiveDate {
        self.tz.timestamp_millis_opt(at).single().map_or_else(|| NaiveDate::MIN, |d| d.date_naive())
    }
    /// A moment as a diary export writes it: `2026-12-17 10:30`, with seconds, with `T`, and with
    /// an offset or `Z` (then the offset counts, not the workspace's zone). With `day_alone`, a
    /// bare `2026-12-17` is the start of that day, as filters read it. A local time the clock
    /// skips or passes twice is refused by name rather than guessed, and so is anything whose
    /// day and month could be read either way.
    pub fn moment(&self, s: &str, day_alone: bool) -> Result<Ms> {
        let t = s.trim();
        let wanted = || {
            Error::invalid(format!("\"{s}\" is not a date and time."))
                .recovery("Write it as 2026-12-17 10:30 (year, month, day, then the time).")
        };
        if day_alone && let Ok(d) = NaiveDate::parse_from_str(t, "%Y-%m-%d") {
            return Ok(self.start_of(d));
        }
        if let Ok(x) = chrono::DateTime::parse_from_rfc3339(t) {
            return Ok(x.timestamp_millis());
        }
        for f in ["%Y-%m-%d %H:%M%:z", "%Y-%m-%dT%H:%M%:z", "%Y-%m-%d %H:%M:%S%:z", "%Y-%m-%d %H:%M:%S%.f%:z"]
        {
            if let Ok(x) = chrono::DateTime::parse_from_str(t, f) {
                return Ok(x.timestamp_millis());
            }
        }
        let t2 = t.strip_suffix('Z').map(|x| (x, true)).unwrap_or((t, false));
        let naive = [
            "%Y-%m-%d %H:%M",
            "%Y-%m-%dT%H:%M",
            "%Y-%m-%d %H:%M:%S",
            "%Y-%m-%dT%H:%M:%S",
            "%Y-%m-%d %H:%M:%S%.f",
            "%Y-%m-%dT%H:%M:%S%.f",
        ]
        .iter()
        .find_map(|f| chrono::NaiveDateTime::parse_from_str(t2.0, f).ok())
        .ok_or_else(wanted)?;
        if t2.1 {
            return Ok(naive.and_utc().timestamp_millis());
        }
        match self.tz.from_local_datetime(&naive) {
            chrono::LocalResult::Single(x) => Ok(x.timestamp_millis()),
            chrono::LocalResult::None => {
                Err(Error::invalid(format!("{t} does not exist in {}: the clocks skip it.", self.tz.name()))
                    .recovery("Check the time, or write it with its offset, such as 2026-03-29 02:30+01:00."))
            }
            chrono::LocalResult::Ambiguous(..) => Err(Error::invalid(format!(
                "{t} happens twice in {}, when the clocks go back.",
                self.tz.name()
            ))
            .recovery("Write it with its offset, such as 2026-10-25 01:30+01:00, so it is clear which one.")),
        }
    }
    /// Start of a local day, in Unix milliseconds.
    pub fn start_of(&self, d: NaiveDate) -> Ms {
        let naive = d.and_hms_opt(0, 0, 0).unwrap_or_default();
        self.tz
            .from_local_datetime(&naive)
            .earliest()
            .map_or_else(|| naive.and_utc().timestamp_millis(), |t| t.timestamp_millis())
    }
    /// `2026-27` for a date in an April-to-March year, `2026` for a calendar year.
    pub fn fy(&self, d: NaiveDate) -> String {
        if self.fy_start == 1 {
            return d.year().to_string();
        }
        let start = if d.month() >= self.fy_start { d.year() } else { d.year() - 1 };
        format!("{start}-{:02}", (start + 1) % 100)
    }
}

pub fn parse_date(s: &str) -> Result<NaiveDate> {
    NaiveDate::parse_from_str(s.trim(), "%Y-%m-%d")
        .map_err(|_| Error::invalid(format!("\"{s}\" is not a date.")).recovery("Write dates as 2026-03-31."))
}
pub fn fmt_date(d: NaiveDate) -> String {
    d.format("%Y-%m-%d").to_string()
}
/// A day as a person says it in a sentence: "14 November", with the year only when it is not this
/// year's. The machine form (`2026-11-14`) stays in data; what is no day is returned as it was.
pub fn spoken_day(day: &str, today: NaiveDate) -> String {
    match parse_date(day) {
        Ok(d) if d.year() == today.year() => d.format("%-d %B").to_string(),
        Ok(d) => d.format("%-d %B %Y").to_string(),
        Err(_) => day.to_string(),
    }
}
/// Add months, keeping the day but never past the end of the month (31 Jan + 1 month = 28 Feb).
pub fn add_months(d: NaiveDate, months: i32, day: u32) -> NaiveDate {
    let total = d.year() * 12 + d.month0() as i32 + months;
    let (y, m) = (total.div_euclid(12), total.rem_euclid(12) as u32 + 1);
    let last = last_day(y, m);
    NaiveDate::from_ymd_opt(y, m, day.min(last)).unwrap_or(d)
}
pub fn last_day(y: i32, m: u32) -> u32 {
    let next =
        if m == 12 { NaiveDate::from_ymd_opt(y + 1, 1, 1) } else { NaiveDate::from_ymd_opt(y, m + 1, 1) };
    next.and_then(|n| n.pred_opt()).map_or(28, |d| d.day())
}

/// RFC 4180 CSV: quoted fields, doubled quotes, commas and newlines inside quotes, CRLF.
pub fn csv_parse(text: &str) -> Result<Vec<Vec<String>>> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut cell = String::new();
    let mut quoted = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match (quoted, c) {
            (true, '"') if chars.peek() == Some(&'"') => {
                chars.next();
                cell.push('"');
            }
            (true, '"') => quoted = false,
            (true, c) => cell.push(c),
            (false, '"') if cell.is_empty() => quoted = true,
            (false, ',') => row.push(std::mem::take(&mut cell)),
            (false, '\r') => {}
            (false, '\n') => {
                row.push(std::mem::take(&mut cell));
                if !(row.len() == 1 && row[0].is_empty()) {
                    rows.push(std::mem::take(&mut row));
                }
                row.clear();
            }
            (false, c) => cell.push(c),
        }
    }
    if quoted {
        return Err(Error::invalid("The file has a quote that is never closed."));
    }
    if !cell.is_empty() || !row.is_empty() {
        row.push(cell);
        rows.push(row);
    }
    Ok(rows)
}
pub fn csv_cell(s: &str) -> String {
    // A leading = + - @ would run as a formula in spreadsheets.
    let s = if s.starts_with(['=', '+', '-', '@']) && s.parse::<f64>().is_err() {
        format!("'{s}")
    } else {
        s.to_string()
    };
    if s.contains([',', '"', '\n', '\r']) { format!("\"{}\"", s.replace('"', "\"\"")) } else { s }
}

pub fn sha256_hex(b: &[u8]) -> String {
    hex::encode(Sha256::digest(b))
}
/// HMAC-SHA256 (RFC 2104).
pub fn hmac_hex(key: &[u8], msg: &[u8]) -> String {
    let mut k = [0u8; 64];
    if key.len() > 64 {
        k[..32].copy_from_slice(&Sha256::digest(key));
    } else {
        k[..key.len()].copy_from_slice(key);
    }
    let pad = |b: u8| k.iter().map(|x| x ^ b).collect::<Vec<u8>>();
    let inner = Sha256::digest([pad(0x36), msg.to_vec()].concat());
    hex::encode(Sha256::digest([pad(0x5c), inner.to_vec()].concat()))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn csv_and_hmac() {
        let rows = csv_parse("a,b\r\n\"x, y\",\"say \"\"hi\"\"\"\n\n3,\n").unwrap();
        assert_eq!(rows, vec![vec!["a", "b"], vec!["x, y", "say \"hi\""], vec!["3", ""]]);
        assert_eq!(csv_cell("=1+1"), "'=1+1");
        assert_eq!(csv_cell("-5"), "-5");
        // RFC 4231 test case 2.
        assert_eq!(
            hmac_hex(b"Jefe", b"what do ya want for nothing?"),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
        let d = NaiveDate::from_ymd_opt(2026, 10, 31).unwrap();
        assert_eq!(fmt_date(add_months(d, 1, 31)), "2026-11-30");
        assert_eq!(fmt_date(add_months(d, 2, 31)), "2026-12-31");
        assert_eq!(fmt_date(add_months(NaiveDate::from_ymd_opt(2024, 1, 31).unwrap(), 1, 31)), "2024-02-29");
    }
}

#[cfg(test)]
mod moments {
    use super::*;

    fn at(tz: chrono_tz::Tz) -> Place {
        Place { tz, currency: "INR".into(), fy_start: 4 }
    }
    fn utc(s: &str) -> Ms {
        chrono::DateTime::parse_from_rfc3339(s).unwrap().timestamp_millis()
    }

    #[test]
    fn what_a_diary_export_holds_is_read() {
        let p = at(chrono_tz::Asia::Kolkata);
        let want = utc("2026-12-17T05:00:00Z");
        for s in [
            "2026-12-17 10:30",
            "2026-12-17T10:30",
            "2026-12-17 10:30:00",
            " 2026-12-17T10:30:00 ",
            "2026-12-17 10:30+05:30",
            "2026-12-17T10:30:00+05:30",
            "2026-12-17T05:00:00Z",
            "2026-12-17 05:00Z",
        ] {
            assert_eq!(p.moment(s, false).unwrap(), want, "{s}");
        }
        // The offset written counts, not the workspace's zone.
        assert_eq!(p.moment("2026-12-17 10:30+00:00", false).unwrap(), utc("2026-12-17T10:30:00Z"));
    }

    #[test]
    fn a_day_alone_is_a_moment_only_for_filters() {
        let p = at(chrono_tz::Asia::Kolkata);
        assert!(p.moment("2026-12-17", false).is_err());
        assert_eq!(p.moment("2026-12-17", true).unwrap(), utc("2026-12-16T18:30:00Z"));
    }

    #[test]
    fn what_could_be_read_two_ways_is_refused() {
        let p = at(chrono_tz::Asia::Kolkata);
        for s in
            ["17/12/2026 10:30", "12/17/2026", "17-12-2026 10:30", "tomorrow at 10", "2026-12-17 25:00", ""]
        {
            let e = p.moment(s, false).unwrap_err();
            assert!(e.recovery.unwrap_or_default().contains("2026-12-17 10:30"), "{s}");
        }
    }

    #[test]
    fn a_clock_change_is_named_not_guessed() {
        let p = at(chrono_tz::Europe::London);
        let skipped = p.moment("2026-03-29 01:30", false).unwrap_err();
        assert!(skipped.message.contains("does not exist"), "{}", skipped.message);
        let twice = p.moment("2026-10-25 01:30", false).unwrap_err();
        assert!(twice.message.contains("happens twice"), "{}", twice.message);
        assert_eq!(p.moment("2026-10-25 01:30+01:00", false).unwrap(), utc("2026-10-25T00:30:00Z"));
    }
}
