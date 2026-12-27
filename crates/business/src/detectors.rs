//! Deterministic detectors. Each returns findings with evidence ids and a suggested step. They read
//! facts only; nothing here calls a model.

use crate::insights::{Finding, Suggestion, Worth};
use crate::money::docs::{minor, text};
use crate::money::reports::{self, of_type};
use crate::types;
use crate::util::{self, Place};
use chausar_kernel::{Money, Ms, Result};
use chrono::{Datelike, NaiveDate};
use rusqlite::{Connection, params};
use serde_json::json;
use std::collections::BTreeMap;

pub const KINDS: &[&str] = &[
    "overdue_invoice",
    "unanswered",
    "commitment_due",
    "stalled_deal",
    "revenue_drop",
    "unusual_spending",
    "missing_information",
    "expiring",
    "unused_service",
    "repeat_buyer_due",
    "unbilled_work",
    "stuck_work",
    "approval_expiring",
];

const DAY: Ms = 86_400_000;
pub(crate) const STALLED_DAYS: i64 = 14;
type Spent = BTreeMap<(String, String), (i64, Vec<String>)>;

fn money(n: i64, cur: &str) -> String {
    Money::new(n, cur).map(|m| m.display()).unwrap_or_else(|_| n.to_string())
}
#[allow(clippy::too_many_arguments)]
fn find(
    kind: &str,
    key: String,
    fp: impl ToString,
    sev: &str,
    title: String,
    body: String,
    evidence: Vec<String>,
    s: Option<Suggestion>,
) -> Finding {
    Finding {
        kind: kind.into(),
        key,
        fingerprint: fp.to_string(),
        title,
        body,
        severity: sev.into(),
        evidence,
        suggestion: s,
        worth: None,
    }
}
fn worth(mut f: Finding, minor: i64, currency: &str) -> Finding {
    f.worth = (minor > 0).then(|| Worth { minor, currency: currency.to_string() });
    f
}
fn suggest(title: &str, op: &str, input: serde_json::Value) -> Option<Suggestion> {
    Some(Suggestion { title: title.into(), op: op.into(), input })
}

pub fn all(c: &Connection, ws: &str, now: Ms) -> Result<Vec<Finding>> {
    let p = util::place(c, ws)?;
    let today = p.day(now);
    let mut out = Vec::new();
    overdue(c, ws, today, &mut out)?;
    unanswered(c, ws, now, &mut out)?;
    commitments(c, ws, today, &mut out)?;
    stalled(c, ws, now, &mut out)?;
    revenue_and_spending(c, ws, &p, today, &mut out)?;
    missing(c, ws, &mut out)?;
    expiring(c, ws, today, &mut out)?;
    unused_and_repeat(c, ws, today, &mut out)?;
    crate::detectors_work::all(c, ws, now, &mut out)?;
    Ok(out)
}

fn overdue(c: &Connection, ws: &str, today: NaiveDate, out: &mut Vec<Finding>) -> Result<()> {
    let r = reports::receivables(c, ws, 0, Some(&util::fmt_date(today)))?;
    for o in r.invoices.iter().filter(|o| o.days_late > 0) {
        // Re-alerts only when it moves into an older bucket.
        let bucket = match o.days_late {
            1..=30 => "1_30",
            31..=60 => "31_60",
            61..=90 => "61_90",
            _ => "over_90",
        };
        let sev = if o.days_late > 30 { "high" } else { "medium" };
        let num = o.number.clone().unwrap_or_default();
        let amount = money(o.minor, &o.currency);
        let due = util::spoken_day(o.due_date.as_deref().unwrap_or_default(), today);
        let key = format!("overdue:{}", o.invoice);
        let step = o.customer.as_deref().and_then(|cu| {
            draft(
                c,
                ws,
                cu,
                "Draft a payment reminder",
                &format!("Invoice {num}"),
                &format!(
                    "This is a reminder that invoice {num} for {amount} was due on {due}. Could you let me know when it will be paid?"
                ),
                &format!("{key}:{bucket}"),
                json!({"type": "invoice", "id": o.invoice}),
            )
        });
        out.push(worth(find(
            "overdue_invoice",
            key,
            bucket,
            sev,
            format!("Invoice {num} is {} days late", o.days_late),
            format!("{amount} is still to be paid. It was due on {due}; money that waits longer is harder to collect."),
            [Some(o.invoice.clone()), o.customer.clone()].into_iter().flatten().collect(),
            step.or_else(|| suggest("Open the invoice", "objects.get", json!({"id": o.invoice}))),
        ), o.minor, &o.currency));
    }
    Ok(())
}

fn unanswered(c: &Connection, ws: &str, now: Ms, out: &mut Vec<Finding>) -> Result<()> {
    let mut q = c.prepare(
        "SELECT thread_id, about, last_in, title FROM insight_threads WHERE workspace_id=? AND last_in IS NOT NULL
         AND (last_out IS NULL OR last_out < last_in) AND last_in < ?",
    )?;
    let rows = q.query_map(params![ws, now - DAY], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, Option<String>>(1)?,
            r.get::<_, Ms>(2)?,
            r.get::<_, Option<String>>(3)?,
        ))
    })?;
    for row in rows {
        let (thread, about, last_in, title) = row?;
        let hours = (now - last_in) / 3_600_000;
        out.push(find(
            "unanswered",
            format!("unanswered:{thread}"),
            last_in,
            if hours > 72 { "high" } else { "medium" },
            if hours >= 48 {
                format!("No reply for {} days", hours / 24)
            } else {
                format!("No reply for {hours} hours")
            },
            format!(
                "{} is waiting for an answer. People who wait long often go elsewhere.",
                title.unwrap_or_else(|| "A conversation".into())
            ),
            [Some(thread.clone()), about].into_iter().flatten().collect(),
            suggest(
                "Draft a short holding reply",
                "inbox.draft",
                json!({
                    "thread_id": thread,
                    "text": "Thank you for your message. I have seen it and will come back to you shortly.",
                    "purpose": "reply",
                    "key": format!("insight:unanswered:{thread}:{last_in}"),
                }),
            ),
        ));
    }
    Ok(())
}

fn commitments(c: &Connection, ws: &str, today: NaiveDate, out: &mut Vec<Finding>) -> Result<()> {
    let soon = util::fmt_date(today + chrono::Days::new(1));
    for o in of_type(c, ws, "commitment", &["open"], Some(("due_on", "0000", &soon)))? {
        let due_on = text(&o.fields, "due_on").unwrap_or_default().to_string();
        let late = due_on.as_str() < util::fmt_date(today).as_str();
        let due = util::spoken_day(&due_on, today);
        if text(&o.fields, "waiting_on").is_some_and(|w| w != "us") && !late {
            continue;
        }
        out.push(find(
            "commitment_due",
            format!("commitment:{}", o.id),
            if late { "late" } else { "due" },
            if late { "high" } else { "medium" },
            if late { format!("Promise overdue: {}", o.title) } else { format!("Promise due: {}", o.title) },
            format!("Due on {due}. A promise kept on time is what people remember."),
            [Some(o.id.clone()), text(&o.fields, "to").map(str::to_string)].into_iter().flatten().collect(),
            suggest("Mark it done", "objects.move", json!({"id": o.id, "event": "complete"})),
        ));
    }
    Ok(())
}

fn stalled(c: &Connection, ws: &str, now: Ms, out: &mut Vec<Finding>) -> Result<()> {
    for o in of_type(c, ws, "opportunity", &["open", "proposal"], None)? {
        let idle = (now - o.updated_at) / DAY;
        if idle < STALLED_DAYS {
            continue;
        }
        let f = find(
            "stalled_deal",
            format!("stalled:{}", o.id),
            o.version,
            if idle > 30 { "medium" } else { "low" },
            format!("{} has not moved in {idle} days", o.title),
            "No change to this deal for two weeks or more. Deals that sit this long are often lost without a nudge.".into(),
            vec![o.id.clone()],
            text(&o.fields, "customer")
                .and_then(|cu| {
                    draft(
                        c,
                        ws,
                        cu,
                        "Draft a follow-up",
                        &o.title,
                        &format!("I wanted to follow up on {}. Is there anything you need from me to move ahead?", o.title),
                        &format!("stalled:{}:{}", o.id, o.version),
                        json!({"type": "opportunity", "id": o.id}),
                    )
                })
                .or_else(|| suggest("Open the deal", "objects.get", json!({"id": o.id}))),
        );
        let f = match o.fields.get("value").and_then(|v| v.get("minor")).and_then(serde_json::Value::as_i64) {
            Some(n) => {
                let cur =
                    o.fields.get("value").and_then(|v| v.get("currency")).and_then(serde_json::Value::as_str);
                worth(f, n, cur.unwrap_or("INR"))
            }
            None => f,
        };
        out.push(f);
    }
    Ok(())
}

fn month_range(first: NaiveDate) -> (String, String) {
    (util::fmt_date(first), util::fmt_date(util::add_months(first, 1, 1) - chrono::Days::new(1)))
}

fn revenue_and_spending(
    c: &Connection,
    ws: &str,
    p: &Place,
    today: NaiveDate,
    out: &mut Vec<Finding>,
) -> Result<()> {
    let this = today.with_day(1).unwrap_or(today);
    let last = util::add_months(this, -1, 1);
    let label = format!("{:04}-{:02}", last.year(), last.month());
    let earned = |first: NaiveDate| -> Result<BTreeMap<String, (i64, Vec<String>)>> {
        let (a, b) = month_range(first);
        let mut m: BTreeMap<String, (i64, Vec<String>)> = BTreeMap::new();
        for i in of_type(c, ws, "invoice", &["issued", "part_paid", "paid"], Some(("supply_date", &a, &b)))? {
            let e = m.entry(text(&i.fields, "currency").unwrap_or(&p.currency).to_string()).or_default();
            e.0 += minor(&i.fields, "taxable");
            e.1.push(i.id);
        }
        Ok(m)
    };
    let recent = earned(last)?;
    let mut before: BTreeMap<String, i64> = BTreeMap::new();
    for k in 2..=4 {
        for (cur, (n, _)) in earned(util::add_months(this, -k, 1))? {
            *before.entry(cur).or_default() += n;
        }
    }
    for (cur, total) in &before {
        let avg = total / 3;
        let (got, ids) = recent.get(cur).cloned().unwrap_or_default();
        if avg > 0 && got * 10 < avg * 7 {
            out.push(worth(
                find(
                    "revenue_drop",
                    format!("revenue_drop:{cur}"),
                    &label,
                    "high",
                    format!("Earnings fell in {label}"),
                    format!(
                        "{} earned before tax, against a usual {} a month over the three months before.",
                        money(got, cur),
                        money(avg, cur)
                    ),
                    ids,
                    suggest(
                        "Open the money summary",
                        "money.summary",
                        json!({"from": month_range(last).0, "to": month_range(last).1}),
                    ),
                ),
                avg - got,
                cur,
            ));
        }
    }
    // Spending by category, this month so far against the usual month.
    let spent = |a: &str, b: &str| -> Result<Spent> {
        let mut m: Spent = BTreeMap::new();
        for e in of_type(c, ws, "expense", &[], Some(("spent_on", a, b)))? {
            let cur = e
                .fields
                .get("amount")
                .and_then(|v| v.get("currency"))
                .and_then(|v| v.as_str())
                .unwrap_or(&p.currency)
                .to_string();
            let x = m.entry((text(&e.fields, "category").unwrap_or("other").to_string(), cur)).or_default();
            x.0 += minor(&e.fields, "amount");
            x.1.push(e.id);
        }
        Ok(m)
    };
    let now_spent = spent(&util::fmt_date(this), &util::fmt_date(today))?;
    let usual =
        spent(&util::fmt_date(util::add_months(this, -3, 1)), &util::fmt_date(this - chrono::Days::new(1)))?;
    let month = format!("{:04}-{:02}", this.year(), this.month());
    // Without three months of spending to compare with, nothing is unusual yet.
    if usual.is_empty() {
        return Ok(());
    }
    for ((cat, cur), (n, ids)) in now_spent {
        let avg = usual.get(&(cat.clone(), cur.clone())).map_or(0, |x| x.0 / 3);
        let floor = Money::parse("1000", &cur).map(|m| m.minor).unwrap_or(100_000);
        if n > floor && n > avg * 2 {
            // Re-alerts each time spending doubles again.
            let step = if avg > 0 { (n / avg).ilog2() } else { 0 };
            out.push(worth(find(
                "unusual_spending",
                format!("spend:{cat}:{cur}"),
                format!("{month}:{step}"),
                "medium",
                if avg > 0 {
                    format!("Spending on {cat} is unusually high")
                } else {
                    format!("New spending on {cat}")
                },
                if avg > 0 {
                    format!(
                        "{} so far this month, against a usual {} a month. Spending that grows unseen eats the profit.",
                        money(n, &cur),
                        money(avg, &cur)
                    )
                } else {
                    format!(
                        "{} so far this month, and nothing on {cat} in the three months before. Worth a look while it is fresh.",
                        money(n, &cur)
                    )
                },
                ids,
                suggest("See these expenses", "objects.query", json!({"type": "expense", "where": [{"field": "category", "op": "eq", "value": cat}, {"field": "spent_on", "op": "gte", "value": util::fmt_date(this)}]})),
            ), n - avg, &cur));
        }
    }
    Ok(())
}

fn missing(c: &Connection, ws: &str, out: &mut Vec<Finding>) -> Result<()> {
    let mut q = c.prepare(
        "SELECT id FROM objects WHERE workspace_id=? AND type='customer' AND archived_at IS NULL AND state IS NOT 'churned'
         AND json_extract(fields,'$.email') IS NULL AND json_extract(fields,'$.phone') IS NULL ORDER BY seq LIMIT 200",
    )?;
    let ids: Vec<String> = q.query_map([ws], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    if !ids.is_empty() {
        out.push(find(
            "missing_information",
            "missing:customer_contact".into(),
            crate::util::sha256_hex(ids.join(",").as_bytes()).get(..16).unwrap_or_default(),
            "low",
            format!("{} customers have no email or phone", ids.len()),
            "You cannot reach them, and reminders cannot be sent.".into(),
            ids,
            suggest("List them", "objects.query", json!({"type": "customer", "where": [{"field": "email", "op": "empty"}, {"field": "phone", "op": "empty"}]})),
        ));
    }
    Ok(())
}

fn expiring(c: &Connection, ws: &str, today: NaiveDate, out: &mut Vec<Finding>) -> Result<()> {
    let until = util::fmt_date(today + chrono::Days::new(14));
    let from = util::fmt_date(today);
    for t in types::list(c, ws)? {
        for f in t.fields.iter().filter(|f| f.expiry && !f.removed) {
            let live: &[&str] = match t.name.as_str() {
                "offer" => &["draft", "sent"],
                "recurring_plan" => &["active"],
                _ => &[],
            };
            for o in of_type(c, ws, &t.name, live, Some((&f.key, &from, &until)))? {
                let d = text(&o.fields, &f.key).unwrap_or_default().to_string();
                out.push(find(
                    "expiring",
                    format!("expiring:{}:{}", o.id, f.key),
                    &d,
                    "medium",
                    format!("{} {} on {}", o.title, f.title.to_lowercase(), util::spoken_day(&d, today)),
                    format!(
                        "This {} reaches its {} within two weeks.",
                        t.title.to_lowercase(),
                        f.title.to_lowercase()
                    ),
                    vec![o.id.clone()],
                    suggest("Open it", "objects.get", json!({"id": o.id})),
                ));
            }
        }
    }
    Ok(())
}

fn unused_and_repeat(c: &Connection, ws: &str, today: NaiveDate, out: &mut Vec<Finding>) -> Result<()> {
    let orders = of_type(c, ws, "order", &["open", "delivered", "closed"], None)?;
    let since = util::fmt_date(today - chrono::Days::new(90));
    for s in of_type(c, ws, "service", &[], None)? {
        let used = orders.iter().any(|o| {
            text(&o.fields, "service") == Some(&s.id)
                && text(&o.fields, "ordered_on").unwrap_or("") >= since.as_str()
        });
        if !used && orders.iter().any(|o| text(&o.fields, "service") == Some(&s.id)) {
            out.push(find(
                "unused_service",
                format!("unused:{}", s.id),
                format!("{:04}-{:02}", today.year(), today.month()),
                "low",
                format!("Nobody has ordered {} in 90 days", s.title),
                "It sold before. It may need a nudge, a new price, or retiring; an unused offer clutters what customers see.".into(),
                vec![s.id.clone()],
                suggest("Retire it", "objects.archive", json!({"id": s.id})),
            ));
        }
    }
    // Repeat buyers: two or more orders, and the usual gap since the last one has passed.
    let mut by: BTreeMap<String, Vec<(NaiveDate, String)>> = BTreeMap::new();
    for o in &orders {
        if let (Some(cu), Some(d)) = (
            text(&o.fields, "customer"),
            text(&o.fields, "ordered_on").and_then(|d| util::parse_date(d).ok()),
        ) {
            by.entry(cu.to_string()).or_default().push((d, o.id.clone()));
        }
    }
    for (cu, mut list) in by {
        if list.len() < 2 {
            continue;
        }
        list.sort();
        let gaps: Vec<i64> = list.windows(2).map(|w| (w[1].0 - w[0].0).num_days()).collect();
        let usual = gaps.iter().sum::<i64>() / gaps.len() as i64;
        let (last_day, last_id) = list.last().cloned().expect("two or more");
        if usual >= 7 && (today - last_day).num_days() >= usual {
            let step = draft(
                c,
                ws,
                &cu,
                "Draft a check-in",
                "Checking in",
                "It has been a while since your last order. Is there anything I can help you with this month?",
                &format!("repeat:{cu}:{last_id}"),
                json!({"type": "customer", "id": cu}),
            );
            out.push(find(
                "repeat_buyer_due",
                format!("repeat:{cu}"),
                &last_id,
                "low",
                "A regular customer is due to order again".into(),
                format!(
                    "They usually order every {usual} days; the last order was on {}. A word now keeps them coming back.",
                    util::spoken_day(&util::fmt_date(last_day), today)
                ),
                std::iter::once(cu.clone()).chain(list.into_iter().map(|x| x.1)).collect(),
                step.or_else(|| suggest("Open the customer", "objects.get", json!({"id": cu}))),
            ));
        }
    }
    Ok(())
}

/// A message to a customer, written by code and left as a draft for the owner to read and send.
/// Nothing is suggested when the record has no email to write to. The channel is picked when the
/// step is taken, from the email accounts connected then.
#[allow(clippy::too_many_arguments)]
fn draft(
    c: &Connection,
    ws: &str,
    customer: &str,
    title: &str,
    subject: &str,
    body: &str,
    key: &str,
    about: serde_json::Value,
) -> Option<Suggestion> {
    let o = crate::objects::load(c, ws, customer).ok()?;
    let to = text(&o.fields, "email")?.to_string();
    let name = text(&o.fields, "name").unwrap_or(&o.title).to_string();
    suggest(
        title,
        "inbox.draft",
        json!({
            "to": to,
            "subject": subject,
            "text": format!("Hello {name},\n\n{body}\n\nThank you."),
            "purpose": "follow_up",
            "about": about,
            "key": format!("insight:{key}"),
        }),
    )
}
