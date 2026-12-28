//! Recurring terms, calendar dates and the exact work a billing run will do.

use super::calc::{self, LineInput, Treatment};
use super::docs::{self, cur_or, default_treatment, put_totals, src, step, text};
use super::machines::{RecurringEvent, RecurringMachine};
use crate::objects::{self, Fields, Managed, NewObject, Object};
use crate::util;
use chausar_kernel::{Error, Ms, Result, Tx};
use chrono::{Datelike, NaiveDate};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Every {
    Month,
    Quarter,
    Year,
}
impl Every {
    pub fn months(self) -> i32 {
        match self {
            Every::Month => 1,
            Every::Quarter => 3,
            Every::Year => 12,
        }
    }
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct RecurringInput {
    #[serde(default)]
    pub id: Option<String>,
    /// The version read from an existing plan. Required for proposed edits.
    #[serde(default)]
    pub version: Option<u32>,
    pub title: String,
    pub customer: String,
    pub lines: Vec<LineInput>,
    pub every: Every,
    /// Day of the month to invoice on; a short month uses its last day.
    #[serde(default)]
    pub day: Option<u32>,
    pub starts_on: String,
    #[serde(default)]
    pub ends_on: Option<String>,
    #[serde(default)]
    pub currency: Option<String>,
    #[serde(default)]
    pub tax_treatment: Option<Treatment>,
    #[serde(default)]
    pub due_days: Option<i64>,
    #[serde(default)]
    pub service: Option<String>,
}

/// The plan's fields as they will be kept, worked out from what was asked for.
pub fn recurring_fields(c: &Connection, ws: &str, i: &RecurringInput) -> Result<Fields> {
    let place = util::place(c, ws)?;
    let cur = cur_or(&place, i.currency.clone())?;
    let tr = default_treatment(&i.lines, i.tax_treatment);
    let (lines, tot) = calc::price(&i.lines, &cur, tr)?;
    let start = util::parse_date(&i.starts_on)?;
    let day = i.day.unwrap_or_else(|| start.day()).clamp(1, 31);
    let mut f = Fields::new();
    put_totals(&mut f, &cur, &lines, &tot, tr)?;
    f.insert("title".into(), json!(i.title));
    f.insert("customer".into(), json!(i.customer));
    f.insert("every".into(), serde_json::to_value(i.every)?);
    f.insert("day".into(), json!(day));
    f.insert("starts_on".into(), json!(util::fmt_date(start)));
    f.insert("ends_on".into(), json!(i.ends_on));
    f.insert("due_days".into(), json!(i.due_days.unwrap_or(7)));
    f.insert("service".into(), json!(i.service));
    let schedule = Schedule::read(&f)?;
    let next = match i.id.as_deref() {
        Some(id) => {
            let saved = docs::load_typed(c, ws, id, "recurring_plan")?;
            let previous = Schedule::read(&saved.fields)?;
            if schedule.same_cadence(&previous) {
                previous.next(c, ws, &saved)?
            } else {
                schedule.after_history(last_period(c, ws, id)?)
            }
        }
        None => schedule.on_or_after(schedule.start),
    };
    f.insert("next_on".into(), json!(util::fmt_date(next)));
    Ok(f)
}
pub fn recurring_content(fields: &Fields) -> String {
    hex::encode(Sha256::digest(Value::Object(fields.clone()).to_string()))
}

pub fn recurring_save(
    tx: &Tx,
    ws: &str,
    i: RecurringInput,
    f: Fields,
    approval: Option<&str>,
) -> Result<Object> {
    match i.id {
        None => {
            // A recovered approval job may already have committed its new plan.
            let origin = approval.map(|id| format!("approval:{id}"));
            if let Some(origin) = &origin
                && let Some(id) = tx
                    .query_row(
                        "SELECT id FROM objects WHERE workspace_id=? AND type='recurring_plan' AND origin=?",
                        params![ws, origin],
                        |r| r.get::<_, String>(0),
                    )
                    .optional()?
            {
                return objects::load(tx, ws, &id);
            }
            objects::create(
                tx,
                ws,
                NewObject { type_: "recurring_plan".into(), fields: f, links: vec![], origin, state: None },
                &src("money.recurring_save"),
                Managed::Yes,
            )
        }
        Some(id) => objects::patch(tx, ws, &id, f, i.version, &src("money.recurring_save"), Managed::Yes),
    }
}

pub(crate) struct Schedule {
    start: NaiveDate,
    end: Option<NaiveDate>,
    day: u32,
    months: i32,
}

impl Schedule {
    pub(crate) fn read(f: &Fields) -> Result<Self> {
        let start = text(f, "starts_on").ok_or_else(|| Error::invalid("Enter the date the plan starts."))?;
        let start = util::parse_date(start)?;
        let months = f
            .get("every")
            .and_then(|v| serde_json::from_value::<Every>(v.clone()).ok())
            .unwrap_or(Every::Month)
            .months();
        Ok(Self {
            start,
            end: text(f, "ends_on").map(util::parse_date).transpose()?,
            day: f.get("day").and_then(Value::as_u64).unwrap_or(start.day().into()).clamp(1, 31) as u32,
            months,
        })
    }

    fn same_cadence(&self, previous: &Self) -> bool {
        (self.start, self.day, self.months) == (previous.start, previous.day, previous.months)
    }

    fn on_or_after(&self, earliest: NaiveDate) -> NaiveDate {
        let earliest = earliest.max(self.start);
        let months = (earliest.year() - self.start.year()) * 12 + earliest.month0() as i32
            - self.start.month0() as i32;
        let offset = months / self.months * self.months;
        let date = util::add_months(self.start, offset, self.day);
        if date < earliest { util::add_months(self.start, offset + self.months, self.day) } else { date }
    }

    fn after_history(&self, last: Option<NaiveDate>) -> NaiveDate {
        // Any invoice in a billing month consumes that month, including a discarded draft.
        self.on_or_after(last.map_or(self.start, |d| util::add_months(d, 1, 1)))
    }

    pub(crate) fn includes(&self, date: NaiveDate) -> bool {
        date >= self.start && self.end.is_none_or(|end| date <= end)
    }

    pub(crate) fn next(&self, c: &Connection, ws: &str, plan: &Object) -> Result<NaiveDate> {
        if let Some(raw) = text(&plan.fields, "next_on").and_then(|s| util::parse_date(s).ok())
            && self.on_or_after(raw) == raw
        {
            return Ok(raw);
        }
        // Earlier versions saved pre-start dates and left the old cursor on a schedule edit.
        Ok(self.after_history(last_period(c, ws, &plan.id)?))
    }

    pub(crate) fn after(&self, date: NaiveDate) -> Option<NaiveDate> {
        let next = util::add_months(date, self.months, self.day);
        (next > date).then_some(next)
    }
}

fn last_period(c: &Connection, ws: &str, id: &str) -> Result<Option<NaiveDate>> {
    // A plan can be reassigned before the old customer's drafts are erased. Its own schedule
    // history also carries the consumed dates, without keeping the old customer's details.
    let last: Option<String> = c.query_row(
        "SELECT max(period) FROM (
             SELECT json_extract(fields,'$.period') AS period FROM objects
              WHERE workspace_id=?1 AND type='invoice' AND json_extract(fields,'$.plan')=?2
             UNION ALL
             SELECT json_extract(changes,'$.next_on.from') FROM object_changes
              WHERE workspace_id=?1 AND object_id=?2 AND kind='updated' AND source='money.recurring'
         ) WHERE date(period)=period",
        params![ws, id],
        |r| r.get(0),
    )?;
    last.as_deref().map(util::parse_date).transpose()
}

/// The active plans eligible for billing, shared by the run and revenue reports.
pub(crate) fn active_plans(c: &Connection, ws: &str) -> Result<Vec<Object>> {
    let visible = objects::visible_sql("customer");
    let mut q = c.prepare(&format!(
        "SELECT {} FROM objects WHERE workspace_id=? AND type='recurring_plan' AND state='active'
          AND archived_at IS NULL AND merged_into IS NULL
          AND EXISTS (
            SELECT 1 FROM objects customer
             WHERE customer.id=json_extract(objects.fields,'$.customer')
               AND customer.workspace_id=objects.workspace_id AND customer.merged_into IS NULL
               AND {visible}
          ) ORDER BY id",
        objects::COLS
    ))?;
    Ok(q.query_map([ws], objects::row)?.collect::<rusqlite::Result<_>>()?)
}

pub(crate) enum DueAction {
    Draft(NaiveDate),
    Advance(NaiveDate),
    End,
}

pub(crate) struct DuePlan {
    pub(crate) plan: Object,
    pub(crate) customer: Object,
    pub(crate) period: NaiveDate,
    pub(crate) action: DueAction,
}

pub(crate) fn due_plans(c: &Connection, ws: &str, now: Ms) -> Result<Vec<DuePlan>> {
    let today = util::place(c, ws)?.day(now);
    let mut due = Vec::new();
    for plan in active_plans(c, ws)? {
        let schedule = Schedule::read(&plan.fields)?;
        let period = schedule.next(c, ws, &plan)?;
        if period > today {
            continue;
        }
        let action = if !schedule.includes(period) {
            DueAction::End
        } else {
            let last = last_period(c, ws, &plan.id)?;
            if last.is_some_and(|d| (d.year(), d.month()) >= (period.year(), period.month())) {
                DueAction::Advance(schedule.after_history(last))
            } else {
                let next = schedule
                    .after(period)
                    .ok_or_else(|| Error::invalid("The next billing date is out of range."))?;
                DueAction::Draft(next)
            }
        };
        let customer = docs::document_party(c, ws, &plan)?;
        due.push(DuePlan { plan, customer, period, action });
    }
    Ok(due)
}

/// The review line and its stamp use the same snapshot. Include terms and versions even when an
/// edit leaves the displayed date and amount identical.
pub(crate) fn batch_content(due: &[DuePlan]) -> String {
    let snapshots = due
        .iter()
        .map(|p| {
            let action = match p.action {
                DueAction::Draft(next) => json!(["draft", util::fmt_date(next)]),
                DueAction::Advance(next) => json!(["advance", util::fmt_date(next)]),
                DueAction::End => json!(["end"]),
            };
            json!([
                p.plan.id,
                p.plan.version,
                p.plan.title,
                p.plan.fields,
                p.customer.id,
                p.customer.version,
                p.customer.title,
                util::fmt_date(p.period),
                action
            ])
        })
        .collect::<Vec<_>>();
    hex::encode(Sha256::digest(json!(snapshots).to_string()))
}

/// The daily job runs the same batch as the manual operation.
pub fn recurring_run(tx: &Tx, ws: &str) -> Result<Vec<String>> {
    apply_batch(tx, ws, due_plans(tx, ws, tx.now)?)
}

/// Raise drafts and advance their plans in the same transaction. Issuing stays the owner's call.
pub(crate) fn apply_batch(tx: &Tx, ws: &str, due: Vec<DuePlan>) -> Result<Vec<String>> {
    let mut made = Vec::new();
    for p in due {
        let mut version = p.plan.version;
        let next = match p.action {
            DueAction::Draft(next) => {
                let period = util::fmt_date(p.period);
                if text(&p.plan.fields, "next_on") != Some(period.as_str()) {
                    // Correct a legacy cursor first so the advancement below records the actual
                    // consumed date, even if erasure removes its invoice in the future.
                    version = objects::patch(
                        tx,
                        ws,
                        &p.plan.id,
                        Fields::from_iter([("next_on".into(), json!(period))]),
                        Some(version),
                        &src("money.recurring_repair"),
                        Managed::Yes,
                    )?
                    .version;
                }
                made.push(create_draft(tx, ws, &p.plan, p.period)?.id);
                next
            }
            DueAction::Advance(next) => next,
            DueAction::End => {
                step::<RecurringMachine>(
                    tx,
                    ws,
                    &p.plan.id,
                    RecurringEvent::End,
                    Some("reached its end date"),
                )?;
                continue;
            }
        };
        objects::patch(
            tx,
            ws,
            &p.plan.id,
            Fields::from_iter([("next_on".into(), json!(util::fmt_date(next)))]),
            Some(version),
            &src("money.recurring"),
            Managed::Yes,
        )?;
    }
    Ok(made)
}

fn create_draft(tx: &Tx, ws: &str, plan: &Object, period: NaiveDate) -> Result<Object> {
    let mut fields = Fields::new();
    for key in [
        "customer",
        "lines",
        "currency",
        "subtotal",
        "discount",
        "taxable",
        "tax",
        "total",
        "tax_treatment",
        "tax_lines",
        "due_days",
    ] {
        if let Some(value) = plan.fields.get(key) {
            fields.insert(key.into(), value.clone());
        }
    }
    let date = util::fmt_date(period);
    fields.insert("plan".into(), json!(plan.id));
    fields.insert("period".into(), json!(date));
    fields.insert("supply_date".into(), json!(date));
    objects::create(
        tx,
        ws,
        NewObject {
            type_: "invoice".into(),
            fields,
            links: vec![],
            origin: Some("recurring".into()),
            state: None,
        },
        &src("money.recurring"),
        Managed::Yes,
    )
}
