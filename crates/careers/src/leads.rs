//! People on the waiting list: sign-up, scoring and choosing. Scores are arithmetic anyone can
//! check. Choosing is always a person's decision.

use crate::candidates::{self, Candidate, NewCandidate};
use crate::db::{after, all, count, opt};
use crate::machines::*;
use crate::{service_email, stages, text};
use chausar_kernel::rusqlite::{self, Connection, Row, params};
use chausar_kernel::{
    ById, Code, Ctx, Empty, Error, MINUTE, Ms, NewEvent, Op, Result, Setup, enum_col, json_col, new_id,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Form {
    /// Where longer letters go. Short notices go to the phone number.
    pub email: Option<String>,
    pub city: Option<String>,
    pub current_role: Option<String>,
    pub current_company: Option<String>,
    pub years: Option<u32>,
    /// `same_field` or `new_field`.
    pub switch: Option<String>,
    pub target_field: Option<String>,
    pub why: Option<String>,
    pub linkedin: Option<String>,
    pub referred_by: Option<String>,
}
#[derive(Debug, Deserialize, JsonSchema)]
pub struct Submit {
    pub name: String,
    pub phone: String,
    /// They confirmed they are 18 or older.
    pub is_adult: bool,
    #[serde(default)]
    pub form: Form,
    /// What they ticked, word for word, and its version.
    pub consent_text: Option<String>,
    pub consent_version: Option<String>,
    /// A one-way hash of where the form came from, for the rate limit.
    pub origin: Option<String>,
}
#[derive(Debug, Serialize, JsonSchema)]
pub struct Submitted {
    pub ok: bool,
    pub message: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Lead {
    pub id: String,
    #[serde(rename = "ref")]
    pub reference: String,
    pub name: String,
    pub phone: String,
    pub form: Form,
    pub state: LeadState,
    /// Why a person should look first.
    pub flagged: Option<String>,
    pub points: i64,
    pub grade: Option<String>,
    /// One line per point given.
    pub breakdown: Vec<String>,
    pub created_at: Ms,
}
fn row(r: &Row) -> rusqlite::Result<Lead> {
    Ok(Lead {
        id: r.get("id")?,
        reference: r.get("ref")?,
        name: r.get("name")?,
        phone: r.get("phone")?,
        form: json_col(r, "data")?,
        state: enum_col(r, "state")?,
        flagged: r.get("flagged")?,
        points: r.get("points")?,
        grade: r.get("grade")?,
        breakdown: json_col(r, "breakdown")?,
        created_at: r.get("created_at")?,
    })
}
fn one(c: &Connection, id: &str) -> Result<Lead> {
    opt(c, "SELECT * FROM careers_leads WHERE id=?", [id], row)?
        .ok_or_else(|| Error::not_found("sign-up", id))
}
const THANKS: &str = "Thank you. You are on the list, and we will write to you when a place opens.";

/// Points with reasons. The same arithmetic as before, so grades stay comparable.
pub fn score(f: &Form) -> (i64, &'static str, Vec<String>) {
    let mut why = vec![];
    let mut total = 0;
    let mut add = |n: i64, what: &str| {
        if n > 0 {
            total += n;
            why.push(format!("{what}: {n}"));
        }
    };
    let filled = |s: &Option<String>| s.as_deref().is_some_and(|s| s.trim().chars().count() > 3);
    let job = filled(&f.current_role) || filled(&f.current_company);
    add(
        [job, f.years.is_some(), f.switch.is_some(), filled(&f.why), filled(&f.linkedin)]
            .iter()
            .map(|b| i64::from(*b))
            .sum(),
        "Answers filled in",
    );
    add(f.years.map_or(0, |y| if (2..=15).contains(&y) { 2 } else { 1 }), "Years of experience");
    add(
        if f.linkedin.as_deref().is_some_and(|l| l.contains("linkedin.com/in/")) { 2 } else { 0 },
        "LinkedIn profile",
    );
    add(i64::from(f.referred_by.as_deref().is_some_and(|r| !r.trim().is_empty())), "Referred by someone");
    add(i64::from(f.switch.as_deref() == Some("same_field")), "Moving within the same field");
    add(
        i64::from(f.why.as_deref().is_some_and(|w| w.trim().chars().count() > 25)),
        "Clear reason for moving",
    );
    (
        total,
        if total >= 9 {
            "A"
        } else if total >= 6 {
            "B"
        } else {
            "C"
        },
        why,
    )
}
pub(crate) fn suspicious(f: &Form, name: &str) -> Option<String> {
    let parts = [
        Some(name.to_string()),
        f.why.clone(),
        f.current_role.clone(),
        f.current_company.clone(),
        f.target_field.clone(),
        f.city.clone(),
        f.referred_by.clone(),
    ];
    parts.into_iter().flatten().find_map(|t| text::hidden_order(&t))
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct Pick {
    pub id: String,
    #[serde(default)]
    pub is_test: bool,
}
pub fn register(s: &mut Setup) {
    s.ops.add(
        Op::write("careers.lead_submit", "Receive a waiting-list form").describe("For the sign-up form. The same phone number updates one entry; every submission is kept."),
        |c: Ctx, i: Submit| async move {
            let ws = c.workspace()?.to_string();
            if !i.is_adult {
                // Nothing about a rejected person is kept, not even that they tried.
                return Err(Error::invalid("You need to be 18 or older to join."));
            }
            let phone = text::phone(&i.phone).ok_or_else(|| Error::invalid("That phone number does not look right."))?;
            if i.name.trim().chars().count() < 2 {
                return Err(Error::invalid("Tell us your name."));
            }
            let mut i = i;
            i.form.email = match i.form.email.as_deref().map(str::trim).filter(|e| !e.is_empty()) {
                Some(e) => Some(text::email(e).ok_or_else(|| Error::invalid("That email address does not look right."))?),
                None => None,
            };
            c.write(|tx| {
                if let Some(o) = &i.origin
                    && count(tx, "SELECT count(*) FROM careers_lead_submissions WHERE workspace_id=? AND origin=? AND at>?", params![ws, o, tx.now - 10 * MINUTE])? >= 5
                {
                    return Err(Error::new(Code::RateLimited, "Too many tries. Please wait ten minutes."));
                }
                if stages::tombstoned(tx, &ws, &phone)? {
                    // Say the same thing to everyone; do not reveal that a record once existed.
                    return Ok(Submitted { ok: true, message: THANKS.into() });
                }
                let data = serde_json::to_string(&i.form)?;
                let found: Option<(String, LeadState)> = opt(tx, "SELECT id, state FROM careers_leads WHERE workspace_id=? AND phone=?", [&ws, &phone], |r| Ok((r.get(0)?, enum_col(r, "state")?)))?;
                let (id, state) = match found {
                    Some((id, state)) => {
                        tx.execute("UPDATE careers_leads SET name=?, data=?, updated_at=? WHERE id=?", params![i.name.trim(), data, tx.now, id])?;
                        (id, state)
                    }
                    None => {
                        let id = new_id("lead");
                        tx.execute(
                            "INSERT INTO careers_leads(id,workspace_id,ref,phone,name,data,source,state,created_at,updated_at) VALUES(?,?,?,?,?,?,'form','new',?,?)",
                            params![id, ws, candidates::new_ref(tx, &ws)?, phone, i.name.trim(), data, tx.now, tx.now],
                        )?;
                        tx.emit(NewEvent::new(&ws, "careers_leads", "created", &id, json!({})))?;
                        (id, LeadState::New)
                    }
                };
                tx.execute("INSERT INTO careers_lead_submissions(workspace_id,lead_id,data,origin,at) VALUES(?,?,?,?,?)", params![ws, id, data, i.origin, tx.now])?;
                // A form carries the person's own tick. An assistant saying that they ticked it does not.
                if let Some(t) = i.consent_text.as_ref().filter(|_| !crate::heard::assisted(&c.actor)) {
                    for (address, channel) in [(Some(&phone), "whatsapp"), (i.form.email.as_ref(), "email")] {
                        let Some(address) = address else { continue };
                        after(tx, &ws, "consent.record", json!({"address": address, "purpose": "invite", "channel": channel, "granted": true, "evidence": {"source": "form:sign-up", "given_by": "person", "text": t, "version": i.consent_version, "at": tx.now}}), &format!("lead:{id}:{channel}:{}", tx.now))?;
                    }
                }
                if let Some(found) = suspicious(&i.form, &i.name)
                    && matches!(state, LeadState::New | LeadState::Scored)
                {
                    tx.advance::<LeadMachine>(&id, LeadEvent::Flag, Some("text written to steer an assistant"))?;
                    tx.execute("UPDATE careers_leads SET flagged=? WHERE id=?", params![found, id])?;
                    crate::flags::raise(tx, &ws, None, "injection", &id, "A sign-up contains text written to steer an assistant. Its answers are kept away from agents until you look.")?;
                }
                Ok(Submitted { ok: true, message: THANKS.into() })
            })
        },
    );
    s.ops.add(Op::read("careers.leads", "List the waiting list").describe("Answers of a flagged sign-up are withheld from agents."), |c: Ctx, _: Empty| async move {
        let ws = c.workspace()?.to_string();
        let person = matches!(c.actor, chausar_kernel::Actor::Owner | chausar_kernel::Actor::Person { .. });
        if !person && crate::access::scope(&c)? != crate::access::Scope::Everyone {
            return Err(Error::new(Code::Denied, "The waiting list is only for agents that work across candidates."));
        }
        let mut out: Vec<Lead> = c.read(|db| all(db, "SELECT * FROM careers_leads WHERE workspace_id=? ORDER BY state='picked', points DESC, created_at LIMIT 1000", [&ws], row))?;
        if !person {
            for l in out.iter_mut().filter(|l| l.flagged.is_some()) {
                (l.form, l.flagged, l.name) = (Form::default(), Some("Withheld until the owner looks at it.".into()), "Withheld".into());
            }
        }
        Ok(out)
    });
    s.ops.add(
        Op::write("careers.lead_score", "Score new sign-ups")
            .describe("Plain arithmetic with a reason per point. Nobody is messaged and nobody is chosen."),
        |c: Ctx, _: Empty| async move {
            let ws = c.workspace()?.to_string();
            c.write(|tx| {
                let mut n = 0u32;
                for l in
                    all(tx, "SELECT * FROM careers_leads WHERE workspace_id=? AND state='new'", [&ws], row)?
                {
                    if let Some(found) = suspicious(&l.form, &l.name).filter(|_| l.flagged.is_none()) {
                        tx.advance::<LeadMachine>(
                            &l.id,
                            LeadEvent::Flag,
                            Some("text written to steer an assistant"),
                        )?;
                        tx.execute("UPDATE careers_leads SET flagged=? WHERE id=?", params![found, l.id])?;
                        continue;
                    }
                    let (p, g, why) = score(&l.form);
                    tx.advance::<LeadMachine>(&l.id, LeadEvent::Score, None)?;
                    tx.execute(
                        "UPDATE careers_leads SET points=?, grade=?, breakdown=? WHERE id=?",
                        params![p, g, json!(why).to_string(), l.id],
                    )?;
                    n += 1;
                }
                Ok(json!({ "scored": n }))
            })
        },
    );
    s.ops.add(
        Op::write("careers.lead_clear", "Allow a flagged sign-up after looking at it").ui_only().for_team(),
        |c: Ctx, i: ById| async move {
            c.write(|tx| {
                tx.advance::<LeadMachine>(&i.id, LeadEvent::Clear, Some("looked at by the owner"))?;
                one(tx, &i.id)
            })
        },
    );
    s.ops.add(
        Op::write("careers.lead_pick", "Choose someone from the waiting list")
            .describe("Always a person's decision.")
            .ui_only()
            .for_team(),
        |c: Ctx, i: Pick| async move {
            let ws = c.workspace()?.to_string();
            let who = c.actor.to_string();
            let out: Candidate = c.write(|tx| {
                let l = one(tx, &i.id)?;
                let email = service_email::for_lead(tx, &ws, &l.reference)?
                    .map(|confirmed| confirmed.email)
                    .or_else(|| l.form.email.clone());
                tx.advance::<LeadMachine>(&i.id, LeadEvent::Pick, None)?;
                let id = candidates::create(
                    tx,
                    &ws,
                    NewCandidate {
                        reference: Some(&l.reference),
                        lead: Some(&l.id),
                        name: &l.name,
                        phone: Some(l.phone.clone()),
                        email,
                        operator: Some(&who),
                        stage: Stage::Picked,
                        how: "taken on",
                        is_test: i.is_test,
                        at: tx.now,
                    },
                )?;
                let said: Value = serde_json::to_value(&l.form)?;
                let words: Vec<String> = said
                    .as_object()
                    .into_iter()
                    .flatten()
                    .filter(|(k, v)| !v.is_null() && k.as_str() != "email")
                    .map(|(k, v)| {
                        format!(
                            "{}: {}",
                            k.replace('_', " "),
                            v.as_str().map_or_else(|| v.to_string(), Into::into)
                        )
                    })
                    .collect();
                if !words.is_empty() {
                    crate::evidence::add_statement(
                        tx,
                        &ws,
                        &id,
                        crate::evidence::StatementKind::Form,
                        Some(&l.id),
                        &words.join("\n"),
                        l.created_at,
                    )?;
                }
                crate::messages::tell(tx, &ws, &id, "invite", json!({}), &format!("invite:{id}"), &c.actor)?;
                candidates::get(tx, &id)
            })?;
            Ok(out)
        },
    );
}
