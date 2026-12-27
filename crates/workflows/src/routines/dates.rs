//! Only explicitly selected values in a preliminary read are dates. Existing checks, even
//! ones containing marker-shaped strings, must keep both their meaning and their hash.
use super::{RoutineBody, RoutineCheck};
use crate::schedule::Schedule;
use crate::shape::{Look, Shape};
use chausar_kernel::shown::Shown;
use chausar_kernel::{Ctx, Error, Facts, Ms, Result};
use chrono::{Datelike, Duration, NaiveDate};
use chrono_tz::Tz;
use serde_json::{Value, json};

// An unchanged interval keeps counting from its original anchor. Respect backoff too.
pub(crate) fn upcoming(
    ctx: &Ctx,
    id: Option<&str>,
    schedule: &Schedule,
    tz: &str,
    now: Ms,
) -> Result<(Ms, Option<Ms>)> {
    if let Some(id) = id {
        let r = ctx.read(|db| super::get(db, ctx.workspace()?, id))?;
        if &r.body.schedule == schedule && r.next_at.is_some_and(|t| t > now) {
            return Ok((r.anchor, r.next_at));
        }
    }
    Ok((now, schedule.next(tz, now, now)?))
}

pub(super) fn same_scope(saved: &Facts, resolved: &Facts) -> bool {
    saved.account == resolved.account
        && saved.connector == resolved.connector
        && saved.everyone().eq(resolved.everyone())
        && saved.object_id == resolved.object_id
        && saved.place == resolved.place
        && saved.amount == resolved.amount
}

fn invalid() -> Error {
    Error::invalid("Choose a whole date value in the check.")
        .recovery("Select the run day or up to 999 days before or after it.")
}

fn offset(marker: &str) -> Option<i64> {
    let rest = marker.strip_prefix("{{today")?.strip_suffix("}}")?;
    if rest.is_empty() {
        return Some(0);
    }
    let signed = rest.strip_suffix('d')?;
    let digits = signed.strip_prefix(['+', '-'])?;
    if !(1..=3).contains(&digits.len()) || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    signed.parse().ok()
}

pub(crate) fn date(day: NaiveDate, marker: &str) -> Result<String> {
    let days = offset(marker).ok_or_else(invalid)?;
    let shifted = day
        .checked_add_signed(Duration::days(days))
        .filter(|d| (1..=9999).contains(&d.year()))
        .ok_or_else(|| Error::invalid("That date is out of range."))?;
    Ok(shifted.to_string())
}

impl RoutineCheck {
    pub(super) fn resolved(&self, at: Ms, zone: Tz) -> Result<(String, Value)> {
        let (op, mut input) = self.call()?;
        if self.relative_dates.is_empty() {
            return Ok((op, input));
        }
        let day = crate::schedule::at(at, zone)?.date_naive();
        // JSON pointers identify a single value, never a key or the operation. Resolve on
        // a fresh copy. Duplicate pointers fail because the first has already become a date.
        for path in &self.relative_dates {
            if !path.starts_with('/')
                || path.matches('/').count() > 8
                || path.split('~').skip(1).any(|part| !part.starts_with(['0', '1']))
            {
                return Err(invalid());
            }
            if op == "objects.query"
                && path != "/search"
                && !matches!(path.split('/').collect::<Vec<_>>().as_slice(), ["", "where", _, "value", ..])
            {
                return Err(invalid());
            }
            let target = input.pointer_mut(path).ok_or_else(invalid)?;
            *target = Value::String(date(day, target.as_str().ok_or_else(invalid)?)?);
        }
        Ok((op, input))
    }

    // Fetches are not executed at save time. Check the declared destination types too.
    pub(super) fn date_fields(&self, schema: &Value) -> Result<()> {
        // The kernel represents free JSON as an object with no named properties.
        let open = schema["properties"].as_object().is_some_and(|p| p.is_empty())
            && schema["additionalProperties"] != false;
        let shape = Shape::new(schema.clone(), !open);
        for path in &self.relative_dates {
            let parts: Vec<_> =
                path.split('/').skip(1).map(|p| p.replace("~1", "/").replace("~0", "~")).collect();
            let names: Vec<_> = parts.iter().map(String::as_str).collect();
            match shape.look(&names) {
                Look::Missing(..) => return Err(invalid()),
                Look::Known(s)
                    if s.types().is_some_and(|t| !t.contains("string")) || !s.options().is_empty() =>
                {
                    return Err(invalid());
                }
                _ => {}
            }
        }
        Ok(())
    }
}

impl RoutineBody {
    pub(crate) fn date_review(&self) -> Option<Shown> {
        let check = self.check.as_ref()?;
        let paths = &check.relative_dates;
        if paths.is_empty() {
            return None;
        }
        let (_, input) = check.call().ok()?;
        let fields = Value::Object(
            paths
                .iter()
                .map(|path| {
                    let marker = input.pointer(path).and_then(Value::as_str).filter(|m| offset(m).is_some());
                    (path.clone(), json!(marker))
                })
                .collect(),
        );
        Some(match self.schedule.timezone.as_deref() {
            Some(zone) => Shown::new(
                "Dates in the check",
                format!("Recalculate {fields} from each scheduled day in {zone}."),
            ),
            None => Shown::new(
                "Dates in the check",
                format!("Recalculate {fields} from each scheduled day in the workspace time zone."),
            ),
        })
    }
}
