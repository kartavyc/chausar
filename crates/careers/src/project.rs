//! Read-only copies of candidates, roles, applications and interviews for dashboards, search and
//! other modules. The records here stay the truth. Personal details stay out of the copies: the
//! name is the title, and contact details are never copied.

use crate::db::{maybe, opt};
use crate::machines::*;
use crate::{applications, candidates, interviews, opportunities, roles};
use chausar_kernel::machine::{MachineInfo, describe};
use chausar_kernel::rusqlite::Connection;
use chausar_kernel::{
    Actor, Ctx, Error, Event, JobCtx, JobHandler, Kernel, NewJob, Outcome, Result, Setup, Subscriber,
    enum_str,
};
use serde::Deserialize;
use serde_json::{Value, json};

const TOPICS: &[&str] =
    &["careers_candidates", "careers_clocks", "careers_roles", "careers_applications", "careers_interviews"];

pub struct Watch;
#[async_trait::async_trait]
impl Subscriber for Watch {
    async fn on_event(&self, k: &Kernel, e: &Event) -> Result<()> {
        let Some(ws) = e.workspace_id.clone() else { return Ok(()) };
        if k.ops().get("objects.project").is_none() {
            return Ok(());
        }
        // One job per change. They share a lane, so the last one always sees the last state.
        let table = if e.topic == "careers_clocks" { "careers_candidates" } else { e.topic.as_str() };
        k.db().write_as("system:careers", |tx| {
            tx.enqueue(
                NewJob::new(&ws, "careers.project", json!({"table": table, "id": e.entity_id}))
                    .dedupe(format!("careers.project:{}", e.seq))
                    .lane(format!("careers.project:{}", e.entity_id))
                    .attempts(4)
                    .priority(-1),
            )?;
            Ok(())
        })
    }
}

fn field(key: &str, title: &str, kind: &str) -> Value {
    json!({"key": key, "title": title, "kind": kind})
}
fn to(key: &str, title: &str, kind: &str) -> Value {
    json!({"key": key, "title": title, "kind": "relation", "to": [kind], "cardinality": "one"})
}
fn states(m: &MachineInfo) -> Value {
    json!({
        "states": m.states.iter().map(|s| json!({"name": s.name, "title": crate::terms::capital(&s.name.replace('_', " ")), "terminal": s.terminal})).collect::<Vec<_>>(),
        "transitions": m.transitions.iter().map(|(f, e, t)| json!({"from": f, "event": e, "to": t})).collect::<Vec<_>>(),
    })
}
fn types() -> Vec<(Value, &'static str)> {
    // A candidate's name is the record's title only. Fields keep a change history, and erasing a
    // person must leave no name behind in it.
    let make = |name: &str,
                title: &str,
                plural: &str,
                icon: &str,
                fields: Vec<Value>,
                m: MachineInfo,
                with: &str| {
        let fields: Vec<Value> = std::iter::once(field("label", "Label", "text")).chain(fields).collect();
        json!({"name": name, "title": title, "plural": plural, "icon": icon, "title_field": "label", "fields": fields, "states": states(&m), "managed_by": "careers", "change_with": with})
    };
    vec![
        (
            make(
                "candidate",
                "Candidate",
                "Candidates",
                "user",
                vec![
                    field("waiting_on", "Waiting on", "text"),
                    field("deadline", "Next deadline", "datetime"),
                    field("paused", "Paused", "boolean"),
                    field("test_person", "Test person", "boolean"),
                    json!({"key": "confirmed_payments", "title": "Payments confirmed by the provider", "kind": "relation", "to": ["payment"], "cardinality": "many"}),
                ],
                describe::<StageMachine>(),
                "careers.candidate",
            ),
            "candidate",
        ),
        (
            make(
                "role",
                "Role",
                "Roles",
                "briefcase",
                vec![
                    field("employer", "Employer", "text"),
                    field("city", "City", "text"),
                    field("link", "Advert", "url"),
                    field("posted_on", "Posted", "datetime"),
                ],
                describe::<RoleMachine>(),
                "careers.role",
            ),
            "role",
        ),
        (
            make(
                "application",
                "Application",
                "Applications",
                "send",
                vec![
                    to("candidate", "Candidate", "candidate"),
                    to("role", "Role", "role"),
                    field("reference", "Employer's reference", "text"),
                    field("confirmed", "Confirmed by the employer", "boolean"),
                    field("submitted", "Sent", "datetime"),
                ],
                describe::<ApplicationMachine>(),
                "careers.application",
            ),
            "application",
        ),
        (
            make(
                "interview",
                "Interview",
                "Interviews",
                "calendar",
                vec![
                    to("candidate", "Candidate", "candidate"),
                    to("role", "Role", "role"),
                    field("starts", "Starts", "datetime"),
                    field("round", "Round", "integer"),
                    field("counts", "Counts towards results", "boolean"),
                ],
                describe::<InterviewMachine>(),
                "careers.interviews",
            ),
            "interview",
        ),
    ]
}
/// A type declared by an earlier version, with the fields added since. `None` when it has them all.
/// What the owner changed about it stays.
fn grown(old: &Value, new: &Value) -> Option<Value> {
    let mut fields = old["fields"].as_array().cloned().unwrap_or_default();
    let had = fields.len();
    for f in new["fields"].as_array().into_iter().flatten() {
        if !fields.iter().any(|x| x["key"] == f["key"]) {
            fields.push(f.clone());
        }
    }
    if fields.len() == had {
        return None;
    }
    let mut t: serde_json::Map<String, Value> = [
        "name",
        "title",
        "plural",
        "icon",
        "states",
        "actions",
        "title_field",
        "origin",
        "managed_by",
        "change_with",
        "version",
    ]
    .into_iter()
    .filter_map(|k| Some((k.to_string(), old.get(k).filter(|v| !v.is_null())?.clone())))
    .collect();
    t.insert("fields".into(), json!(fields));
    Some(Value::Object(t))
}
/// Declare the four record types in this workspace. Safe to repeat.
async fn declare(c: &Ctx) -> Result<()> {
    for (t, name) in types() {
        match maybe(c, "objects.type_get", json!({ "name": name })).await {
            Ok(Some(v)) if v["managed_by"] == "careers" => {
                if let Some(t) = grown(&v, &t) {
                    maybe(c, "objects.type_save", t).await?;
                }
            }
            Ok(Some(_)) => {
                return Err(Error::conflict(format!(
                    "This workspace already has its own \"{name}\" records, so ours are not copied."
                )));
            }
            _ => drop(maybe(c, "objects.type_save", t).await?),
        }
    }
    Ok(())
}

/// The candidate's own record in Chausar, which the owner chooses to say whose an email account is.
/// It is kept on the candidate, so a rule can tell whom a message about that record is about.
/// `None` where this Chausar keeps no records.
pub async fn record(c: &Ctx, candidate: &str) -> Result<Option<String>> {
    let c = c.clone().with_actor(Actor::system("careers"));
    declare(&c).await?;
    let Some(id) = copy(&c, "careers_candidates", candidate).await? else { return Ok(None) };
    c.write(|tx| {
        tx.execute("UPDATE careers_candidates SET record_id=? WHERE id=?", [id.as_str(), candidate])?;
        Ok(())
    })?;
    Ok(Some(id))
}
/// The candidate a message is about, named by our id or by that of their own record.
pub fn named(c: &Connection, ws: &str, id: &str) -> Result<String> {
    let sql = "SELECT id FROM careers_candidates WHERE workspace_id=? AND record_id=?";
    Ok(opt(c, sql, [ws, id], |r| r.get(0))?.unwrap_or_else(|| id.into()))
}

/// A copy about somebody who asked to be forgotten is deleted, not marked.
async fn gone(c: &Ctx, kind: &str, id: &str) -> Result<Option<String>> {
    maybe(c, "objects.project", json!({"type": kind, "key": id, "gone": true})).await?;
    Ok(None)
}
/// Payments a person linked to this candidate's record. A copy replaces every link it does not name,
/// so without these the next change to the candidate would drop them.
async fn payments(c: &Ctx, reference: &str) -> Result<Vec<Value>> {
    let q = json!({"type": "candidate", "where": [{"field": "label", "op": "eq", "value": reference}], "limit": 1});
    let found = maybe(c, "objects.query", q).await?.unwrap_or_default();
    let Some(id) = found["rows"][0]["id"].as_str() else { return Ok(vec![]) };
    let r = maybe(c, "objects.get", json!({"id": id, "links": true})).await?.unwrap_or_default();
    Ok(r["links"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|l| l["direction"] == "out" && l["rel"] == "payment")
        .map(|l| json!({"rel": "payment", "to": l["id"]}))
        .collect())
}
pub async fn copy(c: &Ctx, table: &str, id: &str) -> Result<Option<String>> {
    let mut links = vec![];
    let (kind, title, fields, state) = match table {
        "careers_candidates" => {
            let x = c.read(|db| candidates::get(db, id))?;
            if x.name == "Erased" {
                return gone(c, "candidate", id).await;
            }
            links = payments(c, &x.reference).await?;
            let ws = c.workspace()?;
            let paid = Some(c.read(|db| crate::payments::confirmed(db, ws, id))?).filter(|p| !p.is_empty());
            let f = json!({"label": x.reference, "confirmed_payments": paid, "waiting_on": x.waiting_on.map(|w| enum_str(&w)).transpose()?, "deadline": x.deadline_at, "paused": x.clock == ClockState::Paused, "test_person": x.is_test});
            ("candidate", x.name, f, enum_str(&x.stage)?)
        }
        "careers_roles" => {
            let r = c.read(|db| roles::get(db, id))?;
            (
                "role",
                format!("{} at {}", r.title, r.company),
                json!({"label": format!("{} at {}", r.title, r.company), "employer": r.company, "city": r.city, "link": r.url, "posted_on": r.posted_at}),
                enum_str(&r.state)?,
            )
        }
        "careers_applications" | "careers_interviews" => {
            let app = table == "careers_applications";
            let opp: String = c
                .read(|db| {
                    opt(db, &format!("SELECT opportunity_id FROM {table} WHERE id=?"), [id], |r| r.get(0))
                })?
                .ok_or_else(|| Error::not_found("record", id))?;
            let o = c.read(|db| opportunities::get(db, &opp))?;
            let who = Box::pin(copy(c, "careers_candidates", &o.candidate_id)).await?;
            let role = match &o.role_id {
                Some(r) => Box::pin(copy(c, "careers_roles", r)).await?,
                None => None,
            };
            if c.read(|db| candidates::name(db, &o.candidate_id))? == "Erased" {
                return gone(c, if app { "application" } else { "interview" }, id).await;
            }
            let title = format!("{} at {}", o.title, o.company);
            if app {
                let a = c.read(|db| applications::get(db, id))?;
                let confirmed = a.submitted_at.is_some() && a.reference.is_some();
                (
                    "application",
                    title.clone(),
                    json!({"label": title, "candidate": who, "role": role, "reference": a.reference, "confirmed": confirmed, "submitted": a.submitted_at}),
                    enum_str(&a.state)?,
                )
            } else {
                let i = c.read(|db| interviews::get(db, id))?;
                (
                    "interview",
                    title.clone(),
                    json!({"label": title, "candidate": who, "role": role, "starts": i.starts_at, "round": i.round, "counts": i.counts}),
                    enum_str(&i.state)?,
                )
            }
        }
        _ => return Ok(None),
    };
    let fields: serde_json::Map<String, Value> =
        fields.as_object().cloned().unwrap_or_default().into_iter().filter(|(_, v)| !v.is_null()).collect();
    let v = maybe(
        c,
        "objects.project",
        json!({"type": kind, "key": id, "title": title, "fields": fields, "state": state, "links": links}),
    )
    .await?;
    Ok(v.and_then(|v| v["id"].as_str().map(Into::into)))
}

pub struct ProjectJob;
#[async_trait::async_trait]
impl JobHandler for ProjectJob {
    async fn run(&self, job: JobCtx) -> Result<Outcome> {
        #[derive(Deserialize)]
        struct P {
            table: String,
            id: String,
        }
        let p: P = job.payload()?;
        let c = Ctx::clone(&job).with_actor(Actor::system("careers"));
        declare(&c).await?;
        copy(&c, &p.table, &p.id).await?;
        Outcome::done()
    }
}
pub fn register(s: &mut Setup) {
    s.job("careers.project", ProjectJob);
    s.subscribe("careers.project", TOPICS, Watch);
}
