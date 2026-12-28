//! Refreshable counterpart of ui/src/features/routines/calendar.ts. Use the
//! week view's scheduler, but include frequent runs and no history or workflows.
use super::{RoutineState, Window, list};
use chausar_kernel::rusqlite::Connection;
use chausar_kernel::{DAY, Error, Ms, Result, base};
use chrono::DateTime;

fn stamp(ms: Ms) -> Result<String> {
    let at =
        DateTime::from_timestamp_millis(ms).ok_or_else(|| Error::invalid("That date is out of range."))?;
    Ok(at.format("%Y%m%dT%H%M%SZ").to_string())
}

// RFC 5545 counts bytes, including the leading continuation space.
fn line(out: &mut String, text: &str) {
    let mut n = 0;
    for ch in text.chars() {
        if n + ch.len_utf8() > 75 {
            out.push_str("\r\n ");
            n = 1;
        }
        out.push(ch);
        n += ch.len_utf8();
    }
    out.push_str("\r\n");
}

fn summary(title: &str) -> String {
    let mut text = String::from("SUMMARY:");
    let mut chars = title.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '\\' | ',' | ';' => {
                text.push('\\');
                text.push(ch);
            }
            '\r' | '\n' => {
                if ch == '\r' && chars.peek() == Some(&'\n') {
                    chars.next();
                }
                text.push_str("\\n");
            }
            c if c.is_control() => text.push(' '),
            c => text.push(c),
        }
    }
    text
}

pub(crate) fn document(db: &Connection, ws: &str, now: Ms) -> Result<String> {
    let zone = base::workspace(db, ws)?.timezone;
    let mut out = String::from(
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Chausar//Routines//EN\r\nCALSCALE:GREGORIAN\r\nREFRESH-INTERVAL;VALUE=DURATION:PT15M\r\nX-PUBLISHED-TTL:PT15M\r\n",
    );
    let created = stamp(now)?;
    for r in list(db, ws, false)? {
        if !matches!(r.state, RoutineState::Active | RoutineState::Failing) || r.next_at.is_none() {
            continue;
        }
        let until = (now + 30 * DAY).min(r.body.ends_at.unwrap_or(i64::MAX));
        let title = summary(&r.title);
        // Keep generated routine IDs identical to weekly downloads. Arbitrary
        // imported IDs must never be able to inject calendar properties.
        let id = if r.id.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b)) {
            r.id
        } else {
            format!("%{}", hex::encode(&r.id))
        };
        // At most one start per minute. Small windows stay under between's
        // 10,000 occurrence counting limit even for the busiest schedules.
        let mut from = now;
        while from < until {
            let to = (from + 6 * DAY).min(until);
            let range = Window { from, to, now, most: 6 * 24 * 60 };
            let (times, _) = range.future(&r.body.schedule, &zone, r.anchor, r.next_at)?;
            for at in times {
                out.push_str("BEGIN:VEVENT\r\n");
                line(&mut out, &format!("UID:r-{id}-{at}@chausar.local"));
                line(&mut out, &format!("DTSTAMP:{created}"));
                line(&mut out, &format!("DTSTART:{}", stamp(at)?));
                out.push_str("DURATION:PT15M\r\nTRANSP:TRANSPARENT\r\n");
                line(&mut out, &title);
                out.push_str("END:VEVENT\r\n");
                // Never deliver a truncated calendar that could delete events.
                if out.len() > 32 * 1024 * 1024 {
                    return Err(Error::internal("routine calendar too large"));
                }
            }
            from = to;
        }
    }
    out.push_str("END:VCALENDAR\r\n");
    Ok(out)
}
