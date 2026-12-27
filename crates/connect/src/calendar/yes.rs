//! What a person reads before an event is booked, moved or cancelled: when, in which calendar, what
//! the guests will read, and every guest who is told. Read from the event as it stands.

use super::{Book, Calendar, Event, Move, busy_between, calendar, event, local};
use crate::who::{Match, lookup};
use chausar_kernel::shown::Shown;
use chausar_kernel::{ById, Ctx, Ms, Result, op::parse};
use chrono::TimeZone;
use serde_json::Value;

/// "Tue 15 Dec 2026, 10:00 to 10:30 IST", in the event's own time zone; whole days without hours.
fn when(tz: &str, from: Ms, to: Ms, all_day: bool) -> String {
    let zone = tz.parse().unwrap_or(chrono_tz::UTC);
    let at = |ms: Ms| zone.timestamp_millis_opt(ms).single();
    let (Some(a), Some(b)) = (at(from), at(to)) else { return format!("{from} to {to}") };
    let day = "%a %-d %b %Y";
    // A whole-day event ends at the start of the day after its last.
    let last = at(to - 1).unwrap_or(b);
    match (all_day, a.date_naive() == last.date_naive()) {
        (true, true) => format!("{}, all day", a.format(day)),
        (true, false) => format!("{} to {}, all day", a.format(day), last.format(day)),
        (false, true) => format!("{}, {} to {}", a.format(day), a.format("%H:%M"), b.format("%H:%M %Z")),
        (false, false) => {
            format!("{}, {} to {}", a.format(day), a.format("%H:%M"), b.format("%a %-d %b %Y, %H:%M %Z"))
        }
    }
}
fn place(ctx: &Ctx, cal: &Calendar) -> Shown {
    match cal.connection_id.as_deref().and_then(|id| crate::who::account(ctx, id)) {
        Some(a) => Shown::new("Calendar", format!("{}, {}", cal.name, crate::who::account_name(&a))),
        None => Shown::new("Calendar", cal.name.clone()),
    }
}
/// Every guest by address, with the name the records give it, and whether a message goes to them.
async fn guests(ctx: &Ctx, cal: &Calendar, all: &[String], out: &mut Vec<Shown>) {
    if all.is_empty() {
        return;
    }
    let mut lines = vec![];
    for a in all {
        lines.push(match lookup(ctx, "email", a).await {
            Match::One { name, .. } => format!("{name} ({a})"),
            Match::Several(n) => format!("{a} (matches {n} records)"),
            Match::None => format!("{a} (not in your records)"),
            Match::NoRecords => a.clone(),
        });
    }
    out.push(Shown::new("Guests", lines.join("\n")));
    out.push(match cal.connection_id {
        Some(_) => Shown::new("Who is told", "The calendar's service writes to every guest."),
        None => Shown::new("Who is told", "Nobody: this calendar is only inside Chausar."),
    });
}
/// What else is busy then: shown when the event is put over it on purpose.
fn over(ctx: &Ctx, from: Ms, to: Ms, except: Option<&str>) -> Result<Option<Shown>> {
    let ws = ctx.workspace()?;
    let clash = ctx.read(|c| busy_between(c, ws, from, to, &[], except))?;
    let lines: Vec<String> = clash
        .iter()
        .map(|e| format!("{}: {}", e.title, when(&e.timezone, e.start_at, e.end_at, e.all_day)))
        .collect();
    Ok((!lines.is_empty()).then(|| Shown::new("At the same time", lines.join("\n"))))
}
fn rest(location: &Option<String>, description: &Option<String>) -> Vec<Shown> {
    let said = |t: &Option<String>| t.clone().filter(|t| !t.trim().is_empty());
    let mut out = vec![];
    out.extend(said(location).map(|t| Shown::new("Where", t)));
    out.extend(said(description).map(|t| Shown::new("Description", t)));
    out
}

pub async fn book(ctx: Ctx, v: Value) -> Result<Vec<Shown>> {
    let i: Book = parse(v)?;
    let ws = ctx.workspace()?.to_string();
    let id = match &i.calendar_id {
        Some(id) => id.clone(),
        None => ctx.write(|tx| local(tx, &ws))?,
    };
    let cal = ctx.read(|c| calendar(c, &ws, &id))?;
    super::managed::check(&ctx, &cal, super::Change::Book(&i))?;
    let end = i.ends();
    let tz = i.timezone.as_deref().unwrap_or(&cal.timezone);
    let mut out = vec![
        Shown::new("Event", i.title.trim()),
        Shown::new("When", when(tz, i.start_at, end, i.all_day)),
        place(&ctx, &cal),
    ];
    out.extend(rest(&i.location, &i.description));
    guests(&ctx, &cal, &i.attendees, &mut out).await;
    out.extend(over(&ctx, i.start_at, end, None)?);
    Ok(out)
}
fn there(ctx: &Ctx, id: &str) -> Result<(Event, Calendar)> {
    let ws = ctx.workspace()?;
    ctx.read(|c| {
        let e = event(c, ws, id)?;
        let cal = calendar(c, ws, &e.calendar_id)?;
        Ok((e, cal))
    })
}
pub async fn change(ctx: Ctx, v: Value) -> Result<Vec<Shown>> {
    let i: Move = parse(v)?;
    let (e, cal) = there(&ctx, &i.id)?;
    if super::managed::managed(&e) {
        return Err(chausar_kernel::Error::conflict(
            "Change the time in the service that arranged this event.",
        ));
    }
    let end = i.ends(&e);
    let mut out = vec![
        Shown::new("Event", e.title.clone()),
        Shown::change(
            "When",
            when(&e.timezone, e.start_at, e.end_at, e.all_day),
            when(&e.timezone, i.start_at, end, e.all_day),
        ),
        place(&ctx, &cal),
    ];
    out.extend(rest(&e.location, &None));
    guests(&ctx, &cal, &e.attendees, &mut out).await;
    out.extend(over(&ctx, i.start_at, end, Some(&e.id))?);
    Ok(out)
}
pub async fn cancel(ctx: Ctx, v: Value) -> Result<Vec<Shown>> {
    let i: ById = parse(v)?;
    let (e, cal) = there(&ctx, &i.id)?;
    super::managed::check(&ctx, &cal, super::Change::Cancel(&e))?;
    let mut out = vec![
        Shown::new("Event", e.title.clone()),
        Shown::new("When", when(&e.timezone, e.start_at, e.end_at, e.all_day)),
        place(&ctx, &cal),
    ];
    out.extend(rest(&e.location, &e.description));
    guests(&ctx, &cal, &e.attendees, &mut out).await;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::when;

    #[test]
    fn times_read_as_a_person_says_them() {
        let at = |d: u32, h: u32, m: u32| {
            use chrono::TimeZone;
            let z = chrono_tz::Asia::Kolkata;
            z.with_ymd_and_hms(2026, 12, d, h, m, 0).unwrap().timestamp_millis()
        };
        let say = |a, b, all| when("Asia/Kolkata", a, b, all);
        assert_eq!(say(at(15, 10, 0), at(15, 10, 30), false), "Tue 15 Dec 2026, 10:00 to 10:30 IST");
        assert_eq!(
            say(at(15, 23, 0), at(16, 1, 0), false),
            "Tue 15 Dec 2026, 23:00 to Wed 16 Dec 2026, 01:00 IST"
        );
        assert_eq!(say(at(15, 0, 0), at(16, 0, 0), true), "Tue 15 Dec 2026, all day");
        assert_eq!(say(at(15, 0, 0), at(17, 0, 0), true), "Tue 15 Dec 2026 to Wed 16 Dec 2026, all day");
    }
}
