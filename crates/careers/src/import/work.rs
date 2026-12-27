//! Roles in progress. The old service kept one status for three things: the role, the application
//! and the emails. They are taken apart here. An application counts as sent only with a receipt;
//! without one it is something we were told.

use super::{Did, Old, Run, old::Row, pool};
use crate::db::{opt, todo};
use crate::machines::*;
use crate::prefs::{self, New, Slot, Source};
use crate::{opportunities, roles, text};
use chausar_kernel::rusqlite::params;
use chausar_kernel::{Machine, Ms, NewEvent, Result, new_id};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

/// Furthest along first, so a role with two people in it takes the state of the one that got
/// furthest.
pub fn furthest(o: &Row) -> i64 {
    match o.say("status").as_str() {
        "replied" | "interview" => 0,
        "sent" => 1,
        "drafted" => 2,
        "approved" => 3,
        "resting" => 4,
        "proposed" => 5,
        "declined" => 6,
        _ => 7,
    }
}

struct Place {
    state: OpportunityState,
    eligible_after: Option<Ms>,
    close_reason: Option<String>,
    /// They applied, with nothing but their word or an unreceipted mark to show for it.
    reported: bool,
}
fn place(o: &Row, receipt: bool, now: Ms) -> std::result::Result<Place, String> {
    use OpportunityState as S;
    let deal = o.say("deal_stage");
    let rest = o.at("rest_until");
    let p = |state| Place { state, eligible_after: None, close_reason: None, reported: deal == "applied" };
    Ok(match o.say("status").as_str() {
        "proposed" => p(S::Shown),
        "approved" | "drafted" => p(S::Accepted),
        "declined" => p(S::Declined),
        "sent" => Place { reported: deal == "applied" || !receipt, ..p(S::Working) },
        "replied" | "interview" => p(S::Replied),
        // The old service closed rested roles for good. Here they come back when the rest is over.
        "resting" => Place { eligible_after: Some(rest.unwrap_or(now)), ..p(S::Resting) },
        "closed" if deal == "resting" => Place { eligible_after: Some(rest.unwrap_or(now)), ..p(S::Resting) },
        "closed" => Place {
            close_reason: Some(if deal.is_empty() {
                "closed in the old service".into()
            } else {
                deal.clone()
            }),
            ..p(S::Closed)
        },
        s => return Err(format!("its status \"{s}\" is not known here")),
    })
}

pub fn target(r: &mut Run, o: &Row) -> Result<Did> {
    let who = o.say("ref");
    let Some(candidate) = r.candidate(&who)? else { return Ok(r.not_here(&who)) };
    let receipt = o.text("draft_id").is_some_and(|d| r.receipts.get(&d).copied().unwrap_or(false));
    let p = match place(o, receipt, r.tx.now) {
        Ok(p) => p,
        Err(why) => return Ok(Did::Ask(why)),
    };
    let role = o.text("role_id").map(|id| r.id("jobs.roles", &id)).transpose()?.flatten();
    let held = role.as_deref().map(|id| roles::get(r.tx, id)).transpose()?;
    let key = match (&held, o.text("role_url")) {
        (Some(h), _) => h.posting_key.clone(),
        (None, Some(u)) => text::posting_key(&u),
        (None, None) => format!("switchkar:target:{}", o.key),
    };
    let email = o.email("email");
    if let Some(id) = opportunity(r, &candidate, &key)? {
        // Another person at the same employer about the same job. The role is one; who was written
        // to is kept with the emails.
        r.tx.execute(
            "UPDATE careers_opportunities SET contact_name=coalesce(contact_name,?), contact_email=coalesce(contact_email,?) WHERE id=?",
            params![o.text("person_name"), email, id],
        )?;
        return Ok(Did::Merged(id));
    }
    let made = o.at("created_at").unwrap_or(r.tx.now);
    let shown = p.state != OpportunityState::Closed || o.at("decided_at").is_some();
    let id = new_id("opp");
    r.tx.execute(
        "INSERT INTO careers_opportunities(id,workspace_id,candidate_id,role_id,company,title,url,posting_key,state,summary,route,tier,shown_at,shortlist_no,decided_at,decided_how,contact_name,contact_email,contact_status,eligible_after,close_reason,created_at,updated_at) VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)",
        params![
            id, r.ws, candidate, role, o.say("company"), o.text("role_title").unwrap_or_else(|| "Not given".into()), o.text("role_url"), key, p.state.as_str(),
            o.text("why"), if email.is_some() { "email" } else { "candidate_applies" }, o.int("tier"), shown.then_some(made), o.int("shortlist_no"), o.at("decided_at"),
            o.at("decided_at").map(|_| "in the old service"), o.text("person_name"), email, o.text("email_status"), p.eligible_after, p.close_reason, made, r.tx.now
        ],
    )?;
    r.tx.emit(NewEvent::new(
        r.ws,
        "careers_opportunities",
        "created",
        &id,
        json!({ "candidate_id": candidate }),
    ))?;
    if p.reported {
        reported(r, &candidate, &id, o.at("last_sent_at").or(o.at("decided_at")).unwrap_or(made))?;
    }
    if o.say("status") == "drafted" {
        let what = format!(
            "Write the email for {} again. Drafts and approvals from the old service do not count here.",
            o.say("company")
        );
        todo(
            r.tx,
            r.ws,
            Some(&candidate),
            "draft",
            &format!("old_draft:{id}"),
            &what,
            json!({"opportunity_id": id}),
        )?;
    }
    Ok(Did::Added(id))
}
/// Bring a role to where its furthest old record has it now.
pub fn settle(r: &mut Run, o: &Row, id: &str) -> Result<()> {
    let receipt = o.text("draft_id").is_some_and(|d| r.receipts.get(&d).copied().unwrap_or(false));
    let Ok(p) = place(o, receipt, r.tx.now) else {
        r.note("roles_not_understood");
        return Ok(());
    };
    let from = opportunities::get(r.tx, id)?;
    if from.state != p.state {
        let why = "the old service moved it on";
        if !walk::<OpportunityMachine>(r.tx, id, from.state, p.state, why)? {
            r.note("roles_settled_here_first");
            return Ok(());
        }
    }
    r.tx.execute(
        "UPDATE careers_opportunities SET contact_name=coalesce(?,contact_name), contact_email=coalesce(?,contact_email), contact_status=coalesce(?,contact_status), eligible_after=?, close_reason=?, shortlist_no=coalesce(?,shortlist_no), shown_at=coalesce(shown_at,?), decided_at=coalesce(decided_at,?), decided_how=coalesce(decided_how,?) WHERE id=?",
        params![
            o.text("person_name"), o.email("email"), o.text("email_status"), p.eligible_after, p.close_reason, o.int("shortlist_no"), o.at("created_at"), o.at("decided_at"),
            o.at("decided_at").map(|_| "in the old service"), id
        ],
    )?;
    if p.reported {
        reported(r, &from.candidate_id, id, o.at("last_sent_at").or(o.at("decided_at")).unwrap_or(r.tx.now))?;
    }
    Ok(())
}
/// They applied, or we were told so. One that is already on record here stays as it is.
fn reported(r: &mut Run, candidate: &str, opportunity: &str, at: Ms) -> Result<()> {
    let open =
        "SELECT id FROM careers_applications WHERE opportunity_id=? AND state NOT IN ('withdrawn','closed')";
    if let Some(a) = opt(r.tx, open, [opportunity], |x| x.get::<_, String>(0))? {
        let state = ApplicationMachine::parse(
            &crate::db::opt(r.tx, "SELECT state FROM careers_applications WHERE id=?", [&a], |x| {
                x.get::<_, String>(0)
            })?
            .unwrap_or_default(),
        );
        // Something was being put together here. They have applied, so it must not go out too.
        if state.is_some_and(|s| {
            !matches!(
                s,
                ApplicationState::Reported
                    | ApplicationState::Submitted
                    | ApplicationState::Uncertain
                    | ApplicationState::Submitting
            )
        }) {
            r.tx.advance::<ApplicationMachine>(
                &a,
                ApplicationEvent::Withdraw,
                Some("they applied through the old service"),
            )?;
        } else {
            return Ok(());
        }
    }
    r.tx.execute(
        "INSERT INTO careers_applications(id,workspace_id,candidate_id,opportunity_id,route,state,pack,fingerprint,reported_at,created_at,updated_at) VALUES(?,?,?,?,'candidate_applies','reported','{}','',?,?,?)",
        params![new_id("app"), r.ws, candidate, opportunity, at, at, r.tx.now],
    )?;
    r.note("applications_reported");
    Ok(())
}
fn opportunity(r: &Run, candidate: &str, key: &str) -> Result<Option<String>> {
    opt(
        r.tx,
        "SELECT id FROM careers_opportunities WHERE candidate_id=? AND posting_key=?",
        [candidate, key],
        |x| x.get(0),
    )
}

pub fn grade(r: &mut Run, o: &Row) -> Result<Did> {
    let who = o.say("ref");
    let Some(candidate) = r.candidate(&who)? else { return Ok(r.not_here(&who)) };
    let Some(role) = r.id("jobs.roles", &o.say("role_id"))? else {
        return Ok(Did::Out("its job was not brought in".into()));
    };
    let h = roles::get(r.tx, &role)?;
    if let Some(id) = opportunity(r, &candidate, &h.posting_key)? {
        r.tx.execute("UPDATE careers_opportunities SET grade=coalesce(grade,?), summary=coalesce(summary,?) WHERE id=?", params![o.text("grade"), o.text("why"), id])?;
        return Ok(Did::Merged(id));
    }
    // The old grade is kept to look at. Before anyone sees the role it is graded again, because a
    // grade here has to point at confirmed evidence.
    let id = new_id("opp");
    r.tx.execute(
        "INSERT INTO careers_opportunities(id,workspace_id,candidate_id,role_id,company,title,url,posting_key,state,grade,summary,route,created_at,updated_at) VALUES(?,?,?,?,?,?,?,?,'found',?,?,'candidate_applies',?,?)",
        params![id, r.ws, candidate, role, h.company, h.title, h.url, h.posting_key, o.text("grade"), o.text("why"), o.at("created_at").unwrap_or(r.tx.now), r.tx.now],
    )?;
    r.tx.emit(NewEvent::new(
        r.ws,
        "careers_opportunities",
        "created",
        &id,
        json!({ "candidate_id": candidate }),
    ))?;
    Ok(Did::Added(id))
}

pub fn watch(r: &mut Run, o: &Row) -> Result<Did> {
    let who = o.say("ref");
    let Some(candidate) = r.candidate(&who)? else { return Ok(r.not_here(&who)) };
    let Some(company) = r.id("jobs.companies", &o.say("company_id"))? else {
        return Ok(Did::Out("its employer was not brought in".into()));
    };
    let skipped = match (o.say("decided").as_str(), o.say("origin").as_str()) {
        ("skipped", _) => true,
        ("added", _) | (_, "member") => false,
        _ => return Ok(Did::Out("a suggestion they never answered".into())),
    };
    r.tx.execute(
        "INSERT INTO careers_watches(candidate_id,company_id,workspace_id,tier,why,skipped,at) VALUES(?,?,?,?,?,?,?) ON CONFLICT DO NOTHING",
        params![candidate, company, r.ws, o.int("tier").unwrap_or(2), o.text("why"), skipped, o.at("created_at").unwrap_or(r.tx.now)],
    )?;
    Ok(Did::Added(format!("{candidate}/{company}")))
}

/// Drafts the old sender tried to send and never heard back about. A line that dropped after the mail
/// had gone looks exactly like one that dropped before. With them, the ones somebody found had gone.
pub fn unsure(old: &Old, found: &[String]) -> Result<HashSet<String>> {
    Ok(old
        .rows("outbox.events")?
        .iter()
        .filter(|e| e.say("action") == "send_failed")
        .filter_map(|e| e.text("draft_id"))
        .chain(found.iter().cloned())
        .collect())
}
/// Whether this email left, or may have.
pub fn left(o: &Row, unsure: &HashSet<String>) -> bool {
    o.say("status") == "sent"
        || o.at("sent_at").is_some()
        || unsure.contains(&o.key)
        || o.say("error").starts_with("send failed")
}

pub fn draft(r: &mut Run, o: &Row) -> Result<Did> {
    let who = o.say("member_ref");
    let Some(candidate) = r.candidate(&who)? else { return Ok(r.not_here(&who)) };
    // One of ours, written into the old service when we went back to it.
    if let Some(ours) =
        o.text("approval_evidence").and_then(|e| e.strip_prefix(super::OURS).map(String::from))
        && opt(
            r.tx,
            "SELECT 1 FROM careers_sends WHERE id=? AND candidate_id=?",
            [&ours, &candidate],
            |_| Ok(()),
        )?
        .is_some()
    {
        return Ok(Did::Merged(ours));
    }
    let status = o.say("status");
    if !left(o, &r.unsure) {
        return Ok(match status.as_str() {
            "approved" => {
                r.note("approvals_dropped");
                Did::Out("its approval does not carry over, so it has to be written and approved here".into())
            }
            _ => Did::Out("it was never sent".into()),
        });
    }
    let Some(to) = o.email("to_email") else {
        return Ok(Did::Ask("sent to an address that cannot be read".into()));
    };
    let first = o.say("kind") != "follow_up";
    let opportunity: Option<String> =
        match r.draft_target.get(&o.key).or_else(|| r.draft_target.get(&o.say("parent_id"))).cloned() {
            Some(t) => r.id("case.targets", &t)?,
            None => None,
        };
    let opportunity = match opportunity {
        Some(x) => Some(x),
        None => opt(
            r.tx,
            "SELECT id FROM careers_opportunities WHERE candidate_id=? AND contact_email=? ORDER BY created_at LIMIT 1",
            [&candidate, &to],
            |x| x.get(0),
        )?,
    };
    let step: i64 = if first {
        1
    } else {
        1 + crate::db::count(
            r.tx,
            "SELECT count(*) FROM careers_sends WHERE candidate_id=? AND recipient=? AND origin='switchkar'",
            [&candidate, &to],
        )?
        .max(1)
    };
    let id = new_id("send");
    r.tx.execute(
        "INSERT INTO careers_sends(id,workspace_id,candidate_id,opportunity_id,recipient,kind,step,origin,provider_id,thread_id,message_id,text_hash,sent_at) VALUES(?,?,?,?,?,?,?,'switchkar',?,?,?,?,?)",
        params![
            id, r.ws, candidate, opportunity, to, if first { "first" } else { "follow_up" }, step, o.text("gmail_id"), o.text("thread_id"), o.text("rfc_message_id"), o.text("hash"),
            o.at("sent_at").or(o.at("updated_at")).unwrap_or(r.tx.now)
        ],
    )?;
    if status != "sent" && o.at("sent_at").is_none() {
        super::catch_up::cannot_tell(r, &candidate, o, &to)?;
    } else if o.text("gmail_id").is_none() {
        r.note("sent_without_receipt");
    }
    Ok(Did::Added(id))
}

pub fn reply(r: &mut Run, o: &Row) -> Result<Did> {
    let who = o.say("member_ref");
    let Some(candidate) = r.candidate(&who)? else { return Ok(r.not_here(&who)) };
    let to: Option<(Option<String>, Option<String>)> = match r.id("outbox.drafts", &o.say("draft_id"))? {
        Some(s) => opt(r.tx, "SELECT opportunity_id, thread_id FROM careers_sends WHERE id=?", [&s], |x| {
            Ok((x.get(0)?, x.get(1)?))
        })?,
        None => None,
    };
    let id = new_id("rep");
    r.tx.execute(
        "INSERT INTO careers_replies(id,workspace_id,candidate_id,opportunity_id,origin,provider_id,thread_id,sender,subject,kind,received_at) VALUES(?,?,?,?,'switchkar',?,?,?,?,?,?)",
        params![id, r.ws, candidate, to.and_then(|t| t.0), o.key, o.text("thread_id"), o.say("from_addr").to_lowercase(), o.text("subject"), o.say("kind"), o.at("received_at").unwrap_or(r.tx.now)],
    )?;
    Ok(Did::Added(id))
}

/// What they tapped on their page about a role. Only the last tap per role is their answer.
pub fn page_answer(r: &mut Run, o: &Row) -> Result<Did> {
    let who = o.say("ref");
    let Some(candidate) = r.candidate(&who)? else { return Ok(r.not_here(&who)) };
    let action = o.say("action");
    if !matches!(action.as_str(), "interested" | "not_interested") {
        return Ok(Did::Out("not an answer about a role".into()));
    }
    if r.last_tap.get(&(who.clone(), o.say("item"))) != Some(&o.key) {
        return Ok(Did::Out("they changed it later".into()));
    }
    let Some(item) = r.page_items.get(&(who, o.say("item"))).cloned() else {
        return Ok(Did::Out("the role it was about is no longer on record".into()));
    };
    let url = item["job_url"].as_str().or(item["url"].as_str()).unwrap_or_default().to_string();
    if url.is_empty() {
        return Ok(Did::Out("the role it was about has no address".into()));
    }
    let (title, company) = (
        item["heading"].as_str().unwrap_or("Not given").to_string(),
        item["company"]
            .as_str()
            .or_else(|| item["sub"].as_str()?.split(" | ").next())
            .unwrap_or("Not given")
            .trim()
            .to_string(),
    );
    let at = o.at("at").unwrap_or(r.tx.now);
    let key = text::posting_key(&url);
    let no = action == "not_interested";
    let reason = o.text("value").or(o.text("detail"));
    let id = match opportunity(r, &candidate, &key)? {
        Some(id) => id,
        None => {
            let role: Option<String> = opt(
                r.tx,
                "SELECT role_id FROM careers_postings WHERE workspace_id=? AND posting_key=?",
                [r.ws, &key],
                |x| x.get(0),
            )?;
            if role.is_none() && !no {
                return Ok(Did::Out("that job is no longer in the pool".into()));
            }
            let id = new_id("opp");
            // Kept even for a job that has gone: it is what stops the same one being shown again.
            r.tx.execute(
                "INSERT INTO careers_opportunities(id,workspace_id,candidate_id,role_id,company,title,url,posting_key,state,route,created_at,updated_at) VALUES(?,?,?,?,?,?,?,?,?,'candidate_applies',?,?)",
                params![id, r.ws, candidate, role, company, title, url, key, if no { "declined" } else { "found" }, at, r.tx.now],
            )?;
            id
        }
    };
    if no {
        r.tx.execute(
            "UPDATE careers_opportunities SET state=CASE WHEN state IN ('found','eligible','shown') THEN 'declined' ELSE state END, decline_reason=?, decided_at=coalesce(decided_at,?), decided_how=coalesce(decided_how,'page') WHERE id=?",
            params![reason, at, id],
        )?;
        // They said this one outright, so it holds everywhere from now on.
        if reason.as_deref() == Some("Not this company") && company.len() > 1 && company != "Not given" {
            let quote = format!("Not this company: {company}");
            prefs::put(
                r.tx,
                r.ws,
                &candidate,
                New {
                    slot: Slot::ExcludedCompany,
                    value: json!(company),
                    source: Source::Page,
                    explicit: true,
                    quote: Some(&quote),
                    statement: None,
                    said_at: at,
                },
            )?;
        }
    } else {
        r.tx.execute("UPDATE careers_opportunities SET interested_at=? WHERE id=?", params![at, id])?;
    }
    Ok(Did::Added(id))
}
/// Every item any version of a page showed, by person and item.
pub fn items(rows: &[Row]) -> HashMap<(String, String), Value> {
    let mut out = HashMap::new();
    for v in rows {
        for i in v.json("data")["items"].as_array().into_iter().flatten() {
            if let Some(id) = i["id"].as_str() {
                out.insert((v.say("ref"), id.to_string()), i.clone());
            }
        }
    }
    out
}

pub fn cost(r: &mut Run, o: &Row) -> Result<Did> {
    let who = o.text("ref");
    let id = who.as_deref().map(|w| r.candidate(w)).transpose()?.flatten();
    let (m, cur) = match (o.micros("usd").filter(|m| *m != 0), o.micros("inr").filter(|m| *m != 0)) {
        (Some(m), _) => (m, "USD"),
        (None, Some(m)) => (m, "INR"),
        _ => return Ok(Did::Out("nothing was spent".into())),
    };
    pool::cost(r, id.as_deref(), &o.say("kind"), m, cur, o.text("source"), o.at("at"))
}

/// Nothing is recreated, but work that was open is written down for you to compare.
pub fn task(_: &mut Run, o: &Row) -> Result<Did> {
    Ok(if o.at("done_at").is_some() {
        Did::Out("already done".into())
    } else {
        Did::Out(format!(
            "open in the old service and worked out again here: {}",
            o.say("kind").replace('_', " ")
        ))
    })
}
pub fn claim(r: &mut Run, o: &Row) -> Result<Did> {
    let live = o.at("expires_at").is_some_and(|e| e > r.tx.now)
        && matches!(o.say("outcome").as_str(), "" | "active");
    Ok(Did::Out(
        if live { "a short hold on a contact, which ends by itself within 14 days" } else { "already over" }
            .into(),
    ))
}
pub fn policy(r: &mut Run, o: &Row) -> Result<Did> {
    crate::db::set(
        r.tx,
        r.ws,
        "old_policy",
        &json!({"version": o.key, "sha256": o.text("sha256"), "activated_at": o.at("activated_at")}),
    )?;
    Ok(Did::Added(o.key.clone()))
}
