//! Days as the workspace sees them. A payment made at 23:30 on 30 November in India is
//! November's, even though it is already 18:00 UTC; and "last month" on the morning of
//! 1 December in India is November, though the UTC date is still 30 November.

use chausar_kernel::Ctx;
use chrono::{NaiveDate, TimeZone};
use chrono_tz::Tz;

/// The workspace's time zone; India's when it cannot be read.
pub fn zone(c: &Ctx) -> Tz {
    let Ok(ws) = c.workspace() else { return chrono_tz::Asia::Kolkata };
    let ws = ws.to_string();
    c.read(|db| Ok(chausar_kernel::base::workspace(db, &ws)?.timezone))
        .ok()
        .and_then(|t| t.parse::<Tz>().ok())
        .unwrap_or(chrono_tz::Asia::Kolkata)
}

/// The local day a moment falls on.
pub fn day_in(tz: Tz, ms: i64) -> String {
    tz.timestamp_millis_opt(ms).single().map(|t| t.format("%Y-%m-%d").to_string()).unwrap_or_default()
}

pub fn local_day(c: &Ctx, ms: i64) -> String {
    day_in(zone(c), ms)
}

/// The first moment of a local day, in ms.
pub fn start_of(tz: Tz, day: &str) -> Option<i64> {
    let d = NaiveDate::parse_from_str(day, "%Y-%m-%d").ok()?;
    let t = d.and_hms_opt(0, 0, 0)?;
    tz.from_local_datetime(&t).earliest().map(|x| x.timestamp_millis())
}

/// The last moment of a local day, in ms.
pub fn end_of(tz: Tz, day: &str) -> Option<i64> {
    let d = NaiveDate::parse_from_str(day, "%Y-%m-%d").ok()?.succ_opt()?;
    start_of(tz, &d.format("%Y-%m-%d").to_string()).map(|x| x - 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_days_follow_the_zone() {
        // 23:30 on 30 November in India is 18:00 UTC the same day.
        let late = start_of(chrono_tz::Asia::Kolkata, "2026-11-30").unwrap() + (23 * 60 + 30) * 60_000;
        assert_eq!(day_in(chrono_tz::Asia::Kolkata, late), "2026-11-30");
        // 00:30 on 1 December in India is still 30 November in UTC.
        let early = start_of(chrono_tz::Asia::Kolkata, "2026-12-01").unwrap() + 30 * 60_000;
        assert_eq!(day_in(chrono_tz::Asia::Kolkata, early), "2026-12-01");
        assert_eq!(day_in(chrono_tz::UTC, early), "2026-11-30");
        // New York is behind: the same moment is 30 November there.
        assert_eq!(day_in(chrono_tz::America::New_York, early), "2026-11-30");
        assert_eq!(
            end_of(chrono_tz::UTC, "2026-11-30").unwrap() + 1,
            start_of(chrono_tz::UTC, "2026-12-01").unwrap()
        );
    }
}
