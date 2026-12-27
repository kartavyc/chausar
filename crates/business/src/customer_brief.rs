//! Local, read-only preparation for a conversation. A link is a candidate, never proof of
//! ownership. The same check used for a client's account must agree before we show its words.
use crate::{detectors::STALLED_DAYS, money::docs::text, objects, util, whose};
use chausar_kernel::{Actor, ById, Code, Ctx, DAY, Empty, Error, Ms, Op, Result, Setup};
use chrono::NaiveDate;
use rusqlite::{Connection, params};
use schemars::JsonSchema;
use serde::Serialize;
use serde_json::json;
use std::collections::BTreeSet;

const LIMIT: usize = 64;

#[derive(Serialize, JsonSchema, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
enum CustomerTopic {
    Appointment,
    Missed,
    Overdue,
    DueToday,
    Stalled,
    Upcoming,
    Deal,
    Met,
    Kept,
    Note,
    Evidence,
}

/// Send only what is shown. In particular, no free-form action, URL, address or arbitrary
/// custom field is part of the answer. A note is a plain text excerpt for the reader.
#[derive(Serialize, JsonSchema)]
struct CustomerSource {
    id: String,
    version: u32,
    title: String,
    topic: CustomerTopic,
    updated_at: Ms,
    at: Option<Ms>,
    date: Option<String>,
    days: Option<i64>,
    waiting_on: Option<String>,
    excerpt: Option<String>,
}

#[derive(Serialize, JsonSchema)]
struct CustomerBrief {
    customer_id: String,
    version: u32,
    day: String,
    timezone: String,
    upcoming: Option<CustomerSource>,
    open: Vec<CustomerSource>,
    recent: Vec<CustomerSource>,
    limited: bool,
}

#[derive(Serialize, JsonSchema)]
struct CustomerFollowUp {
    customer_id: String,
    name: String,
    reason: CustomerSource,
}

pub fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("briefings.customer", "Review one customer before a call")
            .facts_in(crate::says::of("briefings.customer"))
            .ui_only(),
        |c: Ctx, i: ById| async move { brief(&c, &i.id).await },
    );
    s.ops.add(
        Op::read("briefings.follow_ups", "Review customers who need attention")
            .facts_in(crate::says::of("briefings.follow_ups"))
            .ui_only(),
        |c: Ctx, _: Empty| async move { follow_ups(&c).await },
    );
}

fn workspace(c: &Ctx) -> Result<&str> {
    let ws = c.workspace()?;
    if !matches!(c.actor, Actor::Owner | Actor::Person { .. }) {
        return Err(Error::new(Code::Denied, "Only people can open customer briefs."));
    }
    Ok(ws)
}

/// Opening records and checking their ownership are separate kernel reads. If a relation,
/// confirmation or record changed in between, don't return a mixture of the two versions.
fn unchanged(c: &Ctx, ws: &str, since: i64) -> Result<()> {
    let changed = c.read(|db| {
        Ok(db
            .prepare_cached(
                "SELECT 1 FROM events WHERE workspace_id=?1 AND seq>?2
               AND (topic IN ('objects','object_types','privacy','workspaces')
                 OR (topic='connections' AND kind='record_confirmed'))",
            )?
            .exists(params![ws, since])?)
    })?;
    if changed {
        return Err(Error::conflict("Customer records changed during the review. Try again."));
    }
    Ok(())
}

/// Always use the caller's permission to open a record. A change while the list is loading can
/// remove it altogether. A failed access check must never fall back to the link's cached title.
async fn read(c: &Ctx, id: &str) -> Result<Option<objects::Object>> {
    let result = Box::pin(c.call("objects.get", json!({"id":id}))).await;
    let o: objects::Object = match result {
        Err(e) if e.code == Code::NotFound => return Ok(None),
        v => serde_json::from_value(v?)?,
    };
    Ok((o.workspace_id == c.workspace()? && !o.archived && o.merged_into.is_none()).then_some(o))
}

async fn verified(c: &Ctx, customer: &str, id: &str) -> Result<Option<objects::Object>> {
    let Some(o) = read(c, id).await? else { return Ok(None) };
    let direct = match o.type_.as_str() {
        "appointment" => text(&o.fields, "with"),
        "opportunity" => text(&o.fields, "customer"),
        "commitment" => text(&o.fields, "to").or_else(|| text(&o.fields, "about")),
        "note" | "evidence" => Some(customer), // Their about list is checked against verified parents.
        _ => None,
    };
    if direct != Some(customer) {
        return Ok(None);
    }
    let check =
        Box::pin(c.call("connections.record_belongs", json!({"record_id":id,"client_id":customer}))).await?;
    if check["belongs"] != true || check["via"] != "relation" {
        return Ok(None);
    }
    // Even a person choosing one client for a shared record is not a reason to include
    // another customer's material in a brief. Check the current graph and the version read.
    let ws = c.workspace()?;
    let exclusive = c.read(|db| {
        let current = objects::load(db, ws, id)?;
        if current.archived || current.merged_into.is_some() || current.version != o.version {
            return Ok(false);
        }
        let (held, _) = whose::now(db, ws, id, &current.type_, &current.fields)?;
        Ok(!held.contains_key("unknown")
            && held.get("customer").is_some_and(|set| set.len() == 1 && set.contains(customer)))
    })?;
    Ok(exclusive.then_some(o))
}

fn source(o: objects::Object, now: Ms, today: NaiveDate) -> Option<CustomerSource> {
    use CustomerTopic::*;
    let mut at = None;
    let mut date = None;
    let mut days = None;
    let mut waiting_on = None;
    let mut excerpt = None;
    let field = |k| text(&o.fields, k);
    let topic = match (o.type_.as_str(), o.state.as_deref()) {
        ("appointment", Some(state)) => {
            let start = o.fields.get("starts_at")?.as_i64()?;
            chrono::DateTime::from_timestamp_millis(start)?;
            at = Some(start);
            match state {
                "scheduled" if start >= now => Appointment,
                "done" if start <= now => Met,
                _ => return None,
            }
        }
        ("commitment", Some("done")) => Kept,
        ("commitment", Some(state @ ("missed" | "open"))) => {
            let due = util::parse_date(field("due_on")?).ok()?;
            date = Some(util::fmt_date(due));
            waiting_on = field("waiting_on")
                .filter(|s| matches!(*s, "us" | "customer" | "third_party"))
                .map(str::to_owned);
            days = (due < today).then(|| (today - due).num_days());
            if state == "missed" {
                Missed
            } else if due < today {
                Overdue
            } else if due == today {
                DueToday
            } else {
                Upcoming
            }
        }
        ("opportunity", Some("open" | "proposal")) => {
            date = field("expected_close").and_then(|s| util::parse_date(s).ok()).map(util::fmt_date);
            let idle = now.saturating_sub(o.updated_at) / DAY;
            if idle >= STALLED_DAYS {
                days = Some(idle);
                Stalled
            } else {
                Deal
            }
        }
        ("note", _) => {
            excerpt = field("body").map(|s| {
                let mut chars = s.chars();
                let mut short: String = chars.by_ref().take(200).collect();
                if chars.next().is_some() {
                    short.push('…');
                }
                short
            });
            Note
        }
        ("evidence", _) => Evidence,
        _ => return None,
    };
    Some(CustomerSource {
        id: o.id,
        version: o.version,
        title: o.title,
        topic,
        updated_at: o.updated_at,
        at,
        date,
        days,
        waiting_on,
        excerpt,
    })
}

/// First the nearest booked appointment and unsettled work, then recent history. Read links
/// backwards only, on the built-in relation fields. The actual ownership check comes later.
fn direct(db: &Connection, ws: &str, id: &str, now: Ms) -> Result<Vec<(String, bool)>> {
    let mut q = db.prepare_cached(
        "WITH linked AS (
         SELECT DISTINCT o.id, o.type, o.state, o.updated_at,
                json_extract(o.fields,'$.starts_at') AS starts, json_extract(o.fields,'$.due_on') AS due
           FROM object_links l JOIN objects o ON o.id=l.from_id
         WHERE l.workspace_id=?1 AND o.workspace_id=?1 AND l.to_id=?2
           AND o.archived_at IS NULL AND o.merged_into IS NULL AND (
            (o.type='appointment' AND l.rel='with' AND (o.state='done' OR
                (o.state='scheduled' AND json_extract(o.fields,'$.starts_at')>=?3))) OR
            (o.type='commitment' AND l.rel IN ('to','about') AND o.state IN ('open','missed','done')) OR
            (o.type='opportunity' AND l.rel='customer' AND o.state IN ('open','proposal')))
         )
         SELECT id, state='scheduled' FROM linked
         ORDER BY CASE
            WHEN state='scheduled' THEN CASE
              WHEN row_number() OVER (PARTITION BY state ORDER BY starts,id) <= 3 THEN 0 ELSE 5 END
            WHEN state='missed' THEN 1
            WHEN state='open' AND type='commitment' THEN 2
            WHEN type='opportunity' THEN 3 ELSE 4 END,
            CASE WHEN state='scheduled' THEN starts END,
            CASE WHEN type='commitment' AND state!='done' THEN due END,
            CASE WHEN type='opportunity' THEN updated_at END,
            updated_at DESC,id LIMIT ?4",
    )?;
    Ok(q.query_map(params![ws, id, now, LIMIT as i64 + 1], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?)
}

/// A note or proof can be attached to the promise or appointment rather than directly to
/// the customer. Only follow a single further step, from records we have already verified.
fn attachments(db: &Connection, ws: &str, parents: &BTreeSet<String>) -> Result<Vec<String>> {
    let mut q = db.prepare_cached(
        "SELECT DISTINCT o.id FROM object_links l JOIN objects o ON o.id=l.from_id
         WHERE l.workspace_id=?1 AND o.workspace_id=?1 AND l.to_id IN (SELECT value FROM json_each(?2))
           AND l.rel='about' AND o.type IN ('note','evidence')
           AND o.archived_at IS NULL AND o.merged_into IS NULL
         ORDER BY o.updated_at DESC,o.id LIMIT ?3",
    )?;
    Ok(q.query_map(params![ws, serde_json::to_string(parents)?, LIMIT as i64 + 1], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

async fn brief(c: &Ctx, id: &str) -> Result<CustomerBrief> {
    use CustomerTopic::*;
    let ws = workspace(c)?;
    let since = c.k.db().last_seq()?;
    let customer =
        read(c, id).await?.filter(|o| o.type_ == "customer").ok_or_else(|| Error::not_found("record", id))?;
    let now = c.k.now();
    let (place, ids) = c.read(|db| Ok((util::place(db, ws)?, direct(db, ws, id, now)?)))?;
    let today = place.day(now);
    let mut out = CustomerBrief {
        customer_id: id.into(),
        version: customer.version,
        day: util::fmt_date(today),
        timezone: place.tz.name().into(),
        upcoming: None,
        open: vec![],
        recent: vec![],
        limited: ids.len() > LIMIT,
    };
    let mut parents = BTreeSet::from([id.to_owned()]);
    for (candidate, scheduled) in ids.into_iter().take(LIMIT) {
        if scheduled && out.upcoming.is_some() {
            continue;
        }
        let Some(o) = verified(c, id, &candidate).await? else { continue };
        let Some(item) = source(o, now, today) else { continue };
        parents.insert(item.id.clone());
        match item.topic {
            Appointment => out.upcoming = Some(item),
            Kept | Met => out.recent.push(item),
            _ => out.open.push(item),
        }
    }
    let notes = c.read(|db| attachments(db, ws, &parents))?;
    out.limited |= notes.len() > LIMIT;
    for candidate in notes.into_iter().take(LIMIT) {
        let Some(o) = verified(c, id, &candidate).await? else { continue };
        // No mixed attachments, even if another parent happens to have no customer field.
        let Some(about) = o.fields.get("about").and_then(|v| v.as_array()) else { continue };
        if !about.is_empty()
            && about.iter().all(|p| p.as_str().is_some_and(|s| parents.contains(s)))
            && let Some(item) = source(o, now, today)
        {
            out.recent.push(item);
        }
    }
    out.open.sort_by(|a, b| {
        (&a.topic, &a.date, a.updated_at, &a.id).cmp(&(&b.topic, &b.date, b.updated_at, &b.id))
    });
    out.recent.sort_by_key(|o| std::cmp::Reverse(o.at.unwrap_or(o.updated_at)));
    unchanged(c, ws, since)?;
    Ok(out)
}

/// A short work list independent of whether a detector has run yet. Never guess an identity
/// from a name, address, email thread or title. Use the same source and ownership rules as above.
async fn follow_ups(c: &Ctx) -> Result<Vec<CustomerFollowUp>> {
    let ws = workspace(c)?;
    let since = c.k.db().last_seq()?;
    let now = c.k.now();
    let place = c.read(|db| util::place(db, ws))?;
    let today = place.day(now);
    let end = place.start_of(today + chrono::Days::new(1));
    // Consider one reason per customer before a second one from the same customer.
    // A packed diary at one account must not crowd out everybody else's overdue work.
    let candidates = c.read(|db| {
        let mut q = db.prepare_cached(
            "WITH due AS (
             SELECT DISTINCT l.to_id AS customer, o.id AS source,
                    CASE o.type WHEN 'appointment' THEN 0 WHEN 'commitment' THEN 1 ELSE 2 END AS priority,
                    json_extract(o.fields,'$.starts_at') AS starts, json_extract(o.fields,'$.due_on') AS deadline,
                    o.updated_at AS updated FROM objects o
             JOIN object_links l ON l.from_id=o.id AND l.workspace_id=?1
             JOIN objects cu ON cu.id=l.to_id AND cu.workspace_id=?1 AND cu.type='customer'
             WHERE o.workspace_id=?1 AND o.archived_at IS NULL AND o.merged_into IS NULL
               AND cu.archived_at IS NULL AND cu.merged_into IS NULL AND cu.state='active'
               AND ((o.type='appointment' AND l.rel='with' AND o.state='scheduled'
                 AND json_extract(o.fields,'$.starts_at')>=?2 AND json_extract(o.fields,'$.starts_at')<?3)
                 OR (o.type='commitment' AND l.rel IN ('to','about') AND
                     (o.state='missed' OR (o.state='open' AND json_extract(o.fields,'$.due_on')<=?4)))
                 OR (o.type='opportunity' AND l.rel='customer' AND o.state IN ('open','proposal') AND o.updated_at<=?5))
             )
             SELECT customer,source FROM due
             ORDER BY row_number() OVER (PARTITION BY customer ORDER BY priority,starts,deadline,updated,source),
                      priority,starts,deadline,updated,source LIMIT ?6",
        )?;
        let args = params![ws, now, end, util::fmt_date(today), now - STALLED_DAYS * DAY, LIMIT as i64];
        Ok(q.query_map(args, |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?)
    })?;
    let mut out = vec![];
    let mut seen = BTreeSet::new();
    for (id, candidate) in candidates {
        if seen.contains(&id) {
            continue;
        }
        let Some(o) = verified(c, &id, &candidate).await? else { continue };
        let Some(reason) = source(o, now, today) else { continue };
        match reason.topic {
            CustomerTopic::Missed
            | CustomerTopic::Overdue
            | CustomerTopic::DueToday
            | CustomerTopic::Stalled => {}
            CustomerTopic::Appointment if reason.at.is_some_and(|at| at < end) => {}
            _ => continue,
        }
        let Some(cu) = read(c, &id).await? else { continue };
        if cu.type_ != "customer" || cu.state.as_deref() != Some("active") {
            continue;
        }
        seen.insert(id.clone());
        out.push(CustomerFollowUp { customer_id: id, name: cu.title, reason });
        if out.len() == 5 {
            break;
        }
    }
    unchanged(c, ws, since)?;
    Ok(out)
}
