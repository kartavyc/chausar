//! Candidates, their stage and history, where they work, what they want, and open questions about
//! them. Anything carried over that they did not say here themselves stays marked as such, so a
//! fresh answer always wins.

use super::{Did, Run, contact::Standing, old::Row, pool::lakhs};
use crate::candidates::{self, NewCandidate};
use crate::db::{opt, todo};
use crate::machines::*;
use crate::prefs::{self, New, Slot, Source};
use crate::{leads, stages, text, time};
use chausar_kernel::rusqlite::params;
use chausar_kernel::{Machine, NewEvent, Result, new_id};
use serde_json::{Map, Value, json};

/// Blocks people who asked to stop after an earlier import already brought them over.
pub fn stop_again(r: &mut Run) -> Result<()> {
    for phone in r.contact.stopped.clone() {
        let held: Option<String> = opt(
            r.tx,
            "SELECT id FROM careers_candidates WHERE workspace_id=? AND phone=? AND opted_out_at IS NULL",
            [r.ws, &phone],
            |x| x.get(0),
        )?;
        if let Some(id) = held {
            stages::opt_out(r.tx, r.ws, &id, "They asked the old service to stop.")?;
            r.note("people_stopped_since");
        }
    }
    Ok(())
}

pub fn tombstone(r: &mut Run, o: &Row) -> Result<Did> {
    let hash = r.contact.phones.get(&o.key).map(|p| text::sha(p));
    r.tx.execute(
        "INSERT INTO careers_tombstones VALUES(?,?,?,?,?) ON CONFLICT DO NOTHING",
        params![
            r.ws,
            o.key,
            hash,
            o.text("reason").unwrap_or_else(|| "erased in the old service".into()),
            o.at("deleted_at").unwrap_or(r.tx.now)
        ],
    )?;
    Ok(Did::Added(o.key.clone()))
}

pub fn member(r: &mut Run, o: &Row) -> Result<Did> {
    let content = match r.contact.of(&o.key) {
        Standing::Bring { content } => content,
        // The block is what comes over. This stops anybody taking them on again by mistake.
        Standing::Stopped(why) => {
            let hash = o.phone("phone").map(|p| text::sha(&p));
            r.tx.execute(
                "INSERT INTO careers_tombstones VALUES(?,?,?,?,?) ON CONFLICT DO NOTHING",
                params![r.ws, o.key, hash, why, o.at("opted_out_at").unwrap_or(r.tx.now)],
            )?;
            return Ok(Did::Out(why));
        }
        Standing::AskFirst(why) => return Ok(Did::Ask(why)),
        Standing::Leave(why) => return Ok(Did::Out(why)),
    };
    let Some(stage) = StageMachine::parse(&o.say("stage")) else {
        return Ok(Did::Ask(format!("their stage \"{}\" is not known here", o.say("stage"))));
    };
    let phone = o.phone("phone");
    let held: Option<String> = opt(
        r.tx,
        "SELECT id FROM careers_candidates WHERE workspace_id=?1 AND (phone=?2 OR ref=?3)",
        params![r.ws, phone, o.key],
        |x| x.get(0),
    )?;
    if held.is_some() {
        return Ok(Did::Ask("somebody here already has this number or reference".into()));
    }
    let at = o.at("stage_at").or(o.at("created_at")).unwrap_or(r.tx.now);
    let id = candidates::create(
        r.tx,
        r.ws,
        NewCandidate {
            reference: Some(&o.key),
            lead: None,
            name: &o.text("name").unwrap_or_else(|| o.key.clone()),
            phone,
            email: o.email("email"),
            operator: o.text("owner").as_deref(),
            stage,
            how: "brought over from the old service",
            is_test: r.opt.test_refs.contains(&o.key),
            at,
        },
    )?;
    let (began, seen) = (o.at("created_at").unwrap_or(at), o.at("last_activity_at").unwrap_or(at));
    let deadline = o.at("stage_deadline");
    // Every later approval is asked for again, whatever the person had allowed before.
    r.tx.execute(
        "UPDATE careers_candidates SET deadline_at=?, nudges=?, consent_at=?, close_reason=?, approval_level='each', last_activity_at=?, created_at=? WHERE id=?",
        params![deadline, o.int("nudges_this_stage").unwrap_or(0), o.at("opted_in_at"), o.text("close_reason"), seen, began, id],
    )?;
    if stage == Stage::Closed {
        r.tx.execute("UPDATE careers_candidates SET deadline_at=NULL, waiting_on=NULL WHERE id=?", [&id])?;
    } else if o.yes("paused") {
        let why = super::catch_up::reason(o);
        r.tx.advance::<ClockMachine>(&id, ClockEvent::Pause, Some(&why))?;
        r.tx.execute(
            "UPDATE careers_clocks SET reason=?, remaining=? WHERE id=?",
            params![why, deadline.map(|d| (d - r.tx.now).max(0)), id],
        )?;
        r.tx.execute("UPDATE careers_candidates SET deadline_at=NULL WHERE id=?", [&id])?;
    }
    if stage != Stage::Closed {
        if o.at("opted_in_at").is_none() && stage != Stage::Picked {
            crate::flags::raise(
                r.tx,
                r.ws,
                Some(&id),
                "consent",
                "none",
                "The old service moved them on without a record that they agreed. Nothing is sent until there is one.",
            )?;
        }
        if o.yes("autopilot") && o.int("autopilot") == Some(2) {
            r.note("sending_without_asking_not_carried");
        }
    }
    if content {
        wishes(r, &id, &o.json("prefs"), seen)?;
        // Their CV, proof and profile are files, not rows. They come back by asking.
        let what = "Ask for their CV again and rebuild the profile. Files were not brought over, and claims need their confirmation here.";
        todo(r.tx, r.ws, Some(&id), "profile", &format!("profile:{id}"), what, json!({}))?;
    }
    Ok(Did::Added(id))
}

/// Their preferences, as something we were told rather than something they said here.
pub fn wishes(r: &mut Run, id: &str, v: &Value, at: i64) -> Result<()> {
    let Some(m) = v.as_object() else { return Ok(()) };
    let held = prefs::active(r.tx, id)?;
    let mut left = Map::new();
    for (k, v) in m.iter().filter(|(_, v)| !v.is_null() && **v != json!("") && **v != json!([])) {
        // Where they work and how mail goes out are handled with the rest of those settings.
        if matches!(k.as_str(), "employer_domains" | "send_mode_default") {
            continue;
        }
        let found = slots(k, v);
        if found.is_empty() {
            left.insert(k.clone(), v.clone());
        }
        for (slot, value) in found {
            // Read before, and still what they want.
            if slot.clean(value.clone()).is_ok_and(|v| held.iter().any(|h| h.slot == slot && h.value == v)) {
                continue;
            }
            let new = New {
                slot,
                value,
                source: Source::Import,
                explicit: false,
                quote: None,
                statement: None,
                said_at: at,
            };
            match prefs::put(r.tx, r.ws, id, new) {
                Ok(_) => r.note("preferences"),
                Err(_) => {
                    left.insert(k.clone(), v.clone());
                }
            }
        }
    }
    if !left.is_empty() {
        r.note("preferences_to_ask_about");
        let names = left.keys().map(|k| k.replace('_', " ")).collect::<Vec<_>>().join(", ");
        let what = format!("Some of their old preferences do not fit a setting here: {names}. Ask them.");
        todo(
            r.tx,
            r.ws,
            Some(id),
            "old_preferences",
            &format!("old_preferences:{id}"),
            &what,
            Value::Object(left),
        )?;
    }
    Ok(())
}
fn slots(k: &str, v: &Value) -> Vec<(Slot, Value)> {
    let list = || -> Vec<Value> {
        match v {
            Value::Array(a) => a.iter().filter(|x| x.is_string()).cloned().collect(),
            Value::String(s) => {
                s.split(',').map(str::trim).filter(|s| !s.is_empty()).map(Into::into).collect()
            }
            _ => vec![],
        }
    };
    let one = |s: Slot, l: Vec<Value>| if l.is_empty() { vec![] } else { vec![(s, Value::Array(l))] };
    let word = v.as_str().map(str::to_string).or_else(|| v.is_number().then(|| v.to_string()));
    match k {
        "roles" => one(Slot::Roles, list()),
        "keywords" => one(Slot::Keywords, list()),
        "cities" => one(Slot::Cities, list()),
        "levels" => one(Slot::Levels, list()),
        "remote_ok" => v.as_bool().map(|b| (Slot::RemoteOk, json!(b))).into_iter().collect(),
        "freelance_only" => v.as_bool().map(|b| (Slot::FreelanceOnly, json!(b))).into_iter().collect(),
        "salary_min" | "salary_min_lpa" => word
            .and_then(|w| lakhs(&w))
            .map(|n| (Slot::SalaryMin, json!({"minor": n, "currency": "INR"})))
            .into_iter()
            .collect(),
        "notice" => word
            .and_then(|w| {
                let w = w.to_lowercase();
                let n: i64 = w.split_whitespace().next()?.parse().ok()?;
                // "2 months" and "30 days" are both common. Anything else is asked about.
                let days = if w.contains("month") { n * 30 } else { n };
                (w.contains("day") || w.contains("month") || w.bytes().all(|b| b.is_ascii_digit()))
                    .then_some(days)
            })
            .map(|n| (Slot::NoticeDays, json!(n)))
            .into_iter()
            .collect(),
        "not_these" | "deal_breakers" => list().into_iter().map(|x| (Slot::NotThis, x)).collect(),
        "excluded_companies" => list().into_iter().map(|x| (Slot::ExcludedCompany, x)).collect(),
        "field" => word.map(|w| (Slot::Field, json!(w))).into_iter().collect(),
        _ => vec![],
    }
}

/// Where everybody works, from both databases, on every import. Adding one can only stop a message,
/// so a domain learned later is always taken.
pub fn employers(r: &mut Run, members: &[Row], senders: &[Row]) -> Result<()> {
    for o in members.iter().chain(senders) {
        let Some(id) = r.candidate(&o.key)? else { continue };
        let raw = [o.say("employer_domains"), o.json("prefs")["employer_domains"].to_string()].join(" ");
        let mut n = 0;
        for d in raw
            .split(|c: char| !(c.is_alphanumeric() || c == '.' || c == '-'))
            .map(text::domain)
            .filter(|d| d.contains('.'))
        {
            n += 1;
            let new = r.tx.execute(
                "INSERT INTO careers_employers VALUES(?,?,?,NULL,'import',?) ON CONFLICT DO NOTHING",
                params![id, d, r.ws, r.tx.now],
            )?;
            if new > 0 {
                r.note("employers");
            }
        }
        if n == 0 && o.yes("employer_none") {
            let none = "UPDATE careers_candidates SET employer_none_at=coalesce(employer_none_at,?) WHERE id=? AND NOT EXISTS(SELECT 1 FROM careers_employers WHERE candidate_id=careers_candidates.id)";
            r.tx.execute(none, params![o.at("updated_at").unwrap_or(r.tx.now), id])?;
        }
        if let Some(e) = o.email("email") {
            r.tx.execute("UPDATE careers_candidates SET email=coalesce(email,?) WHERE id=?", params![e, id])?;
        }
    }
    Ok(())
}
pub fn sender(r: &mut Run, o: &Row) -> Result<Did> {
    Ok(match r.candidate(&o.key)? {
        Some(id) => Did::Merged(id),
        None => r.not_here(&o.key),
    })
}

pub fn stage_event(r: &mut Run, o: &Row) -> Result<Did> {
    let Some(id) = r.candidate(&o.say("ref"))? else { return Ok(r.not_here(&o.say("ref"))) };
    r.tx.execute(
        "INSERT INTO careers_stage_log(workspace_id,candidate_id,from_stage,to_stage,reason,actor,at) VALUES(?,?,?,?,?,?,?)",
        params![r.ws, id, o.text("from_stage"), o.say("to_stage"), o.text("reason"), format!("switchkar:{}", o.say("actor")), o.at("at").unwrap_or(r.tx.now)],
    )?;
    Ok(Did::Added(r.tx.last_insert_rowid().to_string()))
}

pub fn flag(r: &mut Run, o: &Row) -> Result<Did> {
    if o.say("status") != "open" {
        return Ok(Did::Out("already settled".into()));
    }
    let who = o.text("ref");
    let id = who.as_deref().map(|w| r.candidate(w)).transpose()?.flatten();
    let kind = o.text("kind").unwrap_or_else(|| "ops".into());
    // Somebody who is not brought over keeps their words in the old service. You still hear that a
    // question is waiting.
    let summary = match (&who, &id) {
        (Some(w), None) => {
            format!("A question about {w} is still open in the old service: {}.", kind.replace('_', " "))
        }
        _ => o.text("summary").unwrap_or_else(|| "Carried over from the old service.".into()),
    };
    let made = o.at("created_at").unwrap_or(r.tx.now);
    let zone = crate::flags::zone(r.tx, r.ws)?;
    let f = new_id("flag");
    r.tx.execute(
        "INSERT INTO careers_flags(id,workspace_id,candidate_id,kind,key,summary,state,deadline_at,escalated_at,created_at,updated_at) VALUES(?,?,?,?,?,?,'open',?,?,?,?)",
        params![f, r.ws, id, kind, format!("old:{}", o.key), summary, o.at("deadline").unwrap_or_else(|| time::answer_by(made, &zone)), o.at("escalated_at"), made, r.tx.now],
    )?;
    r.tx.emit(NewEvent::new(
        r.ws,
        "careers_flags",
        "created",
        &f,
        json!({"kind": kind, "candidate_id": id}),
    ))?;
    Ok(Did::Added(f))
}

pub fn signup(r: &mut Run, o: &Row) -> Result<Did> {
    let Some(phone) = o.phone("phone_e164") else {
        return Ok(Did::Ask("their phone number cannot be read".into()));
    };
    match r.contact.waiting.get(&phone) {
        Some(Standing::Bring { .. }) => {}
        Some(Standing::Stopped(why) | Standing::Leave(why)) => return Ok(Did::Out(why.clone())),
        Some(Standing::AskFirst(why)) => return Ok(Did::Ask(why.clone())),
        None => return Ok(Did::Ask("their phone number cannot be read".into())),
    }
    if opt(r.tx, "SELECT 1 FROM careers_leads WHERE workspace_id=? AND phone=?", [r.ws, &phone], |_| Ok(()))?
        .is_some()
    {
        return Ok(Did::Ask("somebody here already signed up with this number".into()));
    }
    let candidate: Option<String> = opt(
        r.tx,
        "SELECT id FROM careers_candidates WHERE workspace_id=? AND phone=?",
        [r.ws, &phone],
        |x| x.get(0),
    )?;
    let switch = o.text("switch_type").map(|s| {
        if s.to_lowercase().contains("same") { "same_field".into() } else { "new_field".to_string() }
    });
    let form = leads::Form {
        email: None,
        city: o.text("city"),
        current_role: o.text("current_role"),
        current_company: o.text("current_company"),
        years: o.int("years_exp").and_then(|y| u32::try_from(y).ok()),
        switch,
        target_field: o.text("target_field"),
        why: o.text("why_switching"),
        linkedin: o.text("linkedin_url"),
        referred_by: o.text("referred_by"),
    };
    let (points, grade, why) = leads::score(&form);
    let odd = leads::suspicious(&form, &o.say("name"));
    let state = match (&candidate, &odd) {
        (Some(_), _) => LeadState::Picked,
        (None, Some(_)) => LeadState::Flagged,
        (None, None) => LeadState::Scored,
    };
    let id = new_id("lead");
    let reference = o.text("ref_code").unwrap_or_else(|| format!("old-{}", o.key));
    let made = o.at("created_at").unwrap_or(r.tx.now);
    r.tx.execute(
        "INSERT INTO careers_leads(id,workspace_id,ref,phone,name,data,source,state,flagged,points,grade,breakdown,created_at,updated_at) VALUES(?,?,?,?,?,?,'switchkar',?,?,?,?,?,?,?)",
        params![id, r.ws, reference, phone, o.say("name"), serde_json::to_string(&form)?, state.as_str(), odd, points, grade, serde_json::to_string(&why)?, made, r.tx.now],
    )?;
    if let Some(c) = candidate {
        r.tx.execute("UPDATE careers_candidates SET lead_id=? WHERE id=?", params![id, c])?;
    }
    Ok(Did::Added(id))
}
pub fn submission(r: &mut Run, o: &Row) -> Result<Did> {
    let lead: Option<String> = match o.phone("phone_e164") {
        Some(p) => {
            opt(r.tx, "SELECT id FROM careers_leads WHERE workspace_id=? AND phone=?", [r.ws, &p], |x| {
                x.get(0)
            })?
        }
        None => None,
    };
    let Some(lead) = lead else { return Ok(Did::Out("their sign-up was not brought in".into())) };
    r.tx.execute(
        "INSERT INTO careers_lead_submissions(workspace_id,lead_id,data,at) VALUES(?,?,?,?)",
        params![r.ws, lead, o.text("data").unwrap_or_else(|| "{}".into()), o.at("at").unwrap_or(r.tx.now)],
    )?;
    Ok(Did::Added(r.tx.last_insert_rowid().to_string()))
}

/// The blocks and the consent record are written before this. Here every row is accounted for.
pub fn contact(r: &mut Run, o: &Row) -> Result<Did> {
    Ok(match o.phone("phone") {
        None => Did::Ask("the phone number cannot be read".into()),
        Some(p) if r.contact.stopped.contains(&p) => Did::Added(o.key.clone()),
        Some(_) => Did::Out("their agreement is kept with the person".into()),
    })
}
pub fn consent(r: &mut Run, o: &Row) -> Result<Did> {
    let key = format!("consents/{}", o.key);
    let written = r.contact.said.iter().any(|s| s.key.split('#').next() == Some(&key));
    Ok(match (written, o.phone("phone_e164").and_then(|p| r.contact.waiting.get(&p).cloned())) {
        (true, _) => Did::Added(key),
        (false, Some(Standing::Stopped(why) | Standing::Leave(why))) => Did::Out(why),
        (false, Some(Standing::AskFirst(why))) => Did::Ask(why),
        (false, _) => Did::Ask("there is no sign-up for this number".into()),
    })
}
