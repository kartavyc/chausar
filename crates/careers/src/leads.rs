//! People on the waiting list: sign-up, scoring and choosing. Scores are arithmetic anyone can
//! check. Choosing is always a person's decision.

use crate::candidates::{self, Candidate, NewCandidate};
use crate::db::{after, all, count, opt};
use crate::machines::*;
use crate::{db, flags, heard, service_email, stages, text};
use chausar_kernel::rusqlite::{self, Connection, Row, params};
use chausar_kernel::{
    Code, Ctx, Empty, Error, MINUTE, Ms, NewEvent, Op, Result, Setup, Tx, enum_col, json_col, new_id,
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
    /// The exact sign-up shown to the owner.
    pub revision: String,
}
fn row(r: &Row) -> rusqlite::Result<Lead> {
    let mut lead = Lead {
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
        revision: String::new(),
    };
    let updated: Ms = r.get("updated_at")?;
    lead.revision = text::sha(&json!([updated, &lead]).to_string());
    Ok(lead)
}

fn reviewed(c: &Connection, ws: &str, id: &str, expected: Option<&str>) -> Result<Lead> {
    let lead = opt(c, "SELECT * FROM careers_leads WHERE workspace_id=? AND id=?", [ws, id], row)?
        .ok_or_else(|| Error::not_found("sign-up", id))?;
    if expected.is_some_and(|revision| revision != lead.revision) {
        return Err(changed());
    }
    Ok(lead)
}

fn changed() -> Error {
    Error::conflict("This changed since your page was loaded, so nothing was done.")
        .recovery("Look at it again and answer the new version.")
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
    [
        Some(name),
        f.why.as_deref(),
        f.current_role.as_deref(),
        f.current_company.as_deref(),
        f.target_field.as_deref(),
        f.city.as_deref(),
        f.referred_by.as_deref(),
        f.switch.as_deref(),
        f.linkedin.as_deref(),
        f.email.as_deref(),
    ]
    .into_iter()
    .flatten()
    .find_map(text::hidden_order)
}

fn note_injection(tx: &Tx, ws: &str, id: &str) -> Result<()> {
    flags::raise(
        tx,
        ws,
        None,
        "injection",
        id,
        "A sign-up contains text written to steer an assistant. Its answers are kept away from agents until you look.",
    )
}

fn score_lead(tx: &Tx, ws: &str, lead: &Lead) -> Result<bool> {
    // The marker stays on a cleared form so that agents still cannot read those words.
    // Recheck older rows which may have been stored before a field was screened.
    if let Some(found) = suspicious(&lead.form, &lead.name)
        && lead.flagged.as_ref() != Some(&found)
    {
        tx.advance::<LeadMachine>(&lead.id, LeadEvent::Flag, Some("text written to steer an assistant"))?;
        tx.execute(
            "UPDATE careers_leads SET flagged=?, points=0, grade=NULL, breakdown='[]' WHERE workspace_id=? AND id=?",
            params![found, ws, lead.id],
        )?;
        note_injection(tx, ws, &lead.id)?;
        return Ok(false);
    }
    let (points, grade, reasons) = score(&lead.form);
    if lead.state == LeadState::New {
        tx.advance::<LeadMachine>(&lead.id, LeadEvent::Score, None)?;
    } else if lead.points == points && lead.grade.as_deref() == Some(grade) && lead.breakdown == reasons {
        return Ok(false);
    } else {
        // A replacement form saved by an older engine can still carry the old score.
        db::changed(tx, ws, "careers_leads", &lead.id, "score")?;
    }
    tx.execute(
        "UPDATE careers_leads SET points=?, grade=?, breakdown=? WHERE workspace_id=? AND id=?",
        params![points, grade, json!(reasons).to_string(), ws, lead.id],
    )?;
    Ok(true)
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct LeadReview {
    pub id: String,
    pub expected_revision: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct Pick {
    pub id: String,
    pub expected_revision: Option<String>,
    #[serde(default)]
    pub is_test: bool,
}
pub fn register(s: &mut Setup) {
    s.ops.add(
        Op::write("careers.lead_submit", "Receive a waiting-list form").owner_only().describe("For the sign-up form. The same phone number updates one entry; every submission is kept."),
        |c: Ctx, i: Submit| async move {
            let ws = c.workspace()?.to_string();
            if heard::assisted(&c.actor) {
                heard::owner_only(&c, "change a sign-up")?;
            }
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
                let previous = opt(tx, "SELECT * FROM careers_leads WHERE workspace_id=? AND phone=?", [&ws, &phone], row)?;
                let id = previous.as_ref().map_or_else(|| new_id("lead"), |l| l.id.clone());
                let name = i.name.trim();
                let suspect = suspicious(&i.form, name);
                tx.execute("INSERT INTO careers_lead_submissions(workspace_id,lead_id,data,origin,at) VALUES(?,?,?,?,?)", params![ws, id, data, i.origin, tx.now])?;
                let submission = tx.last_insert_rowid();
                if suspect.is_some() {
                    note_injection(tx, &ws, &id)?;
                }
                if let Some(lead) = &previous {
                    // A new form is evidence, never permission to reopen a stopped case,
                    // rewrite the chosen candidate or renew a previous invitation.
                    if matches!(lead.state, LeadState::Picked | LeadState::Declined) {
                        return Ok(Submitted { ok: true, message: THANKS.into() });
                    }
                    let held = lead.state == LeadState::Flagged || suspect.is_some();
                    if suspect.is_some() && lead.state != LeadState::Flagged {
                        tx.advance::<LeadMachine>(&id, LeadEvent::Flag, Some("text written to steer an assistant"))?;
                    }
                    // The previous grade must never describe new answers, even between
                    // this write and the next time the scoring workflow runs.
                    let (points, grade, reasons) = if !held && lead.state == LeadState::Scored {
                        let (p, g, r) = score(&i.form);
                        (p, Some(g), r)
                    } else {
                        (0, None, vec![])
                    };
                    tx.execute(
                        "UPDATE careers_leads SET name=?, data=?, flagged=?, points=?, grade=?, breakdown=?, updated_at=max(updated_at+1,?) WHERE workspace_id=? AND id=?",
                        params![name, data, suspect.as_ref().or(lead.flagged.as_ref().filter(|_| held)), points, grade, json!(reasons).to_string(), tx.now, ws, id],
                    )?;
                    db::changed(tx, &ws, "careers_leads", &id, "form")?;
                } else {
                    tx.execute(
                        "INSERT INTO careers_leads(id,workspace_id,ref,phone,name,data,source,state,flagged,created_at,updated_at) VALUES(?,?,?,?,?,?,'form','new',?,?,?)",
                        params![id, ws, candidates::new_ref(tx, &ws)?, phone, name, data, suspect, tx.now, tx.now],
                    )?;
                    tx.emit(NewEvent::new(&ws, "careers_leads", "created", &id, json!({})))?;
                    if suspect.is_some() {
                        tx.advance::<LeadMachine>(&id, LeadEvent::Flag, Some("text written to steer an assistant"))?;
                    }
                }
                if let Some(t) = i.consent_text.as_ref().filter(|t| !t.trim().is_empty()) {
                    for (address, channel) in [(Some(&phone), "whatsapp"), (i.form.email.as_ref(), "email")] {
                        let Some(address) = address else { continue };
                        after(tx, &ws, "consent.record", json!({"address": address, "purpose": "invite", "channel": channel, "granted": true, "evidence": {"source": "form:sign-up", "given_by": "person", "text": t, "version": i.consent_version, "at": tx.now}}), &format!("lead:{id}:{channel}:submission:{submission}"))?;
                    }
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
            for l in out.iter_mut().filter(|l| l.flagged.is_some() || l.state == LeadState::Flagged || suspicious(&l.form, &l.name).is_some()) {
                (l.form, l.flagged, l.name) = (Form::default(), Some("Withheld until the owner looks at it.".into()), "Withheld".into());
            }
        }
        Ok(out)
    });
    s.ops.add(
        Op::write("careers.lead_score", "Score new sign-ups")
            .owner_only()
            .describe("Plain arithmetic with a reason per point. Nobody is messaged and nobody is chosen."),
        |c: Ctx, _: Empty| async move {
            let ws = c.workspace()?.to_string();
            c.write(|tx| {
                let mut n = 0u32;
                for l in all(
                    tx,
                    "SELECT * FROM careers_leads WHERE workspace_id=? AND state IN ('new','scored')",
                    [&ws],
                    row,
                )? {
                    n += u32::from(score_lead(tx, &ws, &l)?);
                }
                Ok(json!({ "scored": n }))
            })
        },
    );
    s.ops.add(
        Op::write("careers.lead_clear", "Allow a flagged sign-up after looking at it").ui_only().owner_only(),
        |c: Ctx, i: LeadReview| async move {
            let ws = c.workspace()?;
            heard::owner_only(&c, "clear a sign-up")?;
            c.write(|tx| {
                let lead = reviewed(tx, ws, &i.id, i.expected_revision.as_deref())?;
                tx.advance::<LeadMachine>(&i.id, LeadEvent::Clear, Some("looked at by the owner"))?;
                tx.execute(
                    "UPDATE careers_leads SET flagged=? WHERE workspace_id=? AND id=?",
                    params![suspicious(&lead.form, &lead.name), ws, i.id],
                )?;
                flags::clear_key(tx, ws, &format!("-:injection:{}", i.id), "looked at by the owner")?;
                reviewed(tx, ws, &i.id, None)
            })
        },
    );
    s.ops.add(
        Op::write("careers.lead_pick", "Choose someone from the waiting list")
            .describe("Always a person's decision.")
            .ui_only()
            .owner_only(),
        |c: Ctx, i: Pick| async move {
            let ws = c.workspace()?.to_string();
            heard::owner_only(&c, "choose a sign-up")?;
            let who = c.actor.to_string();
            let out: Candidate = c.write(|tx| {
                let l = reviewed(tx, &ws, &i.id, i.expected_revision.as_deref())?;
                if l.state == LeadState::New && !score_lead(tx, &ws, &l)? {
                    return Err(changed());
                }
                if l.state == LeadState::Scored {
                    let (points, grade, reasons) = score(&l.form);
                    if l.points != points
                        || l.grade.as_deref() != Some(grade)
                        || l.breakdown != reasons
                        || suspicious(&l.form, &l.name).is_some_and(|s| l.flagged.as_ref() != Some(&s))
                    {
                        return Err(changed());
                    }
                }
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
