//! Things only a person should decide, to-dos for whoever runs the service, and questions for the
//! candidate. One open row per problem, however often it is noticed.

use crate::db::{all, opt};
use crate::machines::*;
use crate::time;
use chausar_kernel::rusqlite::{self, Connection, Row, params};
use chausar_kernel::{Ctx, Empty, Ms, NewEvent, Op, Result, Setup, Tx, enum_col, json_col, new_id};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Flag {
    pub id: String,
    pub candidate_id: Option<String>,
    /// What it is about, such as `money`, `complaint`, `injection`, `stuck` or `ops`.
    pub kind: String,
    pub summary: String,
    pub state: FlagState,
    pub deadline_at: Ms,
    pub escalated_at: Option<Ms>,
    pub decision: Option<String>,
    pub created_at: Ms,
}
fn flag(r: &Row) -> rusqlite::Result<Flag> {
    Ok(Flag {
        id: r.get("id")?,
        candidate_id: r.get("candidate_id")?,
        kind: r.get("kind")?,
        summary: r.get("summary")?,
        state: enum_col(r, "state")?,
        deadline_at: r.get("deadline_at")?,
        escalated_at: r.get("escalated_at")?,
        decision: r.get("decision")?,
        created_at: r.get("created_at")?,
    })
}
pub fn zone(c: &Connection, ws: &str) -> Result<String> {
    Ok(opt(c, "SELECT timezone FROM workspaces WHERE id=?", [ws], |r| r.get(0))?
        .unwrap_or_else(|| "Asia/Kolkata".into()))
}

/// Raise a flag unless the same one is already open. `key` says what "the same" means.
pub fn raise(tx: &Tx, ws: &str, candidate: Option<&str>, kind: &str, key: &str, summary: &str) -> Result<()> {
    let key = format!("{}:{kind}:{key}", candidate.unwrap_or("-"));
    let id = new_id("flag");
    let n = tx.execute(
        "INSERT INTO careers_flags(id,workspace_id,candidate_id,kind,key,summary,state,deadline_at,created_at,updated_at) VALUES(?,?,?,?,?,?,'open',?,?,?) ON CONFLICT DO NOTHING",
        params![id, ws, candidate, kind, key, summary, time::answer_by(tx.now, &zone(tx, ws)?), tx.now, tx.now],
    )?;
    if n == 1 {
        tx.emit(NewEvent::new(
            ws,
            "careers_flags",
            "created",
            &id,
            json!({"kind": kind, "candidate_id": candidate}),
        ))?;
    }
    Ok(())
}
pub fn newest(c: &Connection, ws: &str, kind: &str) -> Result<Option<Flag>> {
    opt(
        c,
        "SELECT * FROM careers_flags WHERE workspace_id=? AND kind=? ORDER BY created_at DESC, id DESC LIMIT 1",
        [ws, kind],
        flag,
    )
}
/// Clear open flags that no longer apply.
pub fn clear(tx: &Tx, ws: &str, candidate: &str, kind: &str, why: &str) -> Result<()> {
    for id in crate::db::strings(
        tx,
        "SELECT id FROM careers_flags WHERE workspace_id=? AND candidate_id=? AND kind=? AND state='open'",
        [ws, candidate, kind],
    )? {
        tx.advance::<FlagMachine>(&id, FlagEvent::Clear, Some(why))?;
    }
    Ok(())
}
/// Clear the one open flag with this key, if there is one.
pub fn clear_key(tx: &Tx, ws: &str, key: &str, why: &str) -> Result<()> {
    for id in crate::db::strings(
        tx,
        "SELECT id FROM careers_flags WHERE workspace_id=? AND key=? AND state='open'",
        [ws, key],
    )? {
        tx.advance::<FlagMachine>(&id, FlagEvent::Clear, Some(why))?;
    }
    Ok(())
}
/// A later reply about another round or another role still needs a decision.
pub(super) fn clear_answered_interest(tx: &Tx, candidate: Option<&str>) -> Result<()> {
    for id in crate::db::strings(
        tx,
        "SELECT f.id FROM careers_flags f WHERE f.kind='interview' AND f.state='open'
         AND (?1 IS NULL OR f.candidate_id=?1) AND EXISTS (
           SELECT 1 FROM careers_interviews i WHERE i.workspace_id=f.workspace_id
             AND i.candidate_id=f.candidate_id AND i.confirmed_at>=f.created_at
             AND f.key=i.candidate_id||':interview:'||i.opportunity_id)",
        [candidate],
    )? {
        tx.advance::<FlagMachine>(&id, FlagEvent::Clear, Some("interview confirmed"))?;
    }
    Ok(())
}

pub(super) fn arrival_check(company: &str) -> String {
    format!(
        "We cannot tell whether the application to {} arrived. Check with the employer before anything else is sent.",
        company
    )
}

/// Tell the owner again, once, about flags past their time.
pub fn escalate(tx: &Tx, ws: &str) -> Result<()> {
    for id in crate::db::strings(
        tx,
        "SELECT id FROM careers_flags WHERE workspace_id=? AND state='open' AND escalated_at IS NULL AND deadline_at<=?",
        params![ws, tx.now],
    )? {
        tx.execute("UPDATE careers_flags SET escalated_at=? WHERE id=?", params![tx.now, id])?;
        tx.emit(NewEvent::new(ws, "careers_flags", "overdue", &id, json!({})))?;
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Todo {
    pub id: String,
    pub candidate_id: Option<String>,
    pub kind: String,
    pub detail: String,
    pub data: Value,
    pub state: TodoState,
    pub note: Option<String>,
    pub created_at: Ms,
}
pub fn todo_row(r: &Row) -> rusqlite::Result<Todo> {
    Ok(Todo {
        id: r.get("id")?,
        candidate_id: r.get("candidate_id")?,
        kind: r.get("kind")?,
        detail: r.get("detail")?,
        data: json_col(r, "data")?,
        state: enum_col(r, "state")?,
        note: r.get("note")?,
        created_at: r.get("created_at")?,
    })
}
pub fn drop_todos(tx: &Tx, candidate: &str, why: &str) -> Result<()> {
    for id in crate::db::strings(
        tx,
        "SELECT id FROM careers_todos WHERE candidate_id=? AND state='open'",
        [candidate],
    )? {
        tx.advance::<TodoMachine>(&id, TodoEvent::Drop, Some(why))?;
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Question {
    pub id: String,
    pub candidate_id: String,
    pub kind: String,
    pub text: String,
    pub options: Vec<String>,
    pub data: Value,
    pub state: QuestionState,
    pub answer: Option<String>,
    pub created_at: Ms,
}
pub fn question_row(r: &Row) -> rusqlite::Result<Question> {
    Ok(Question {
        id: r.get("id")?,
        candidate_id: r.get("candidate_id")?,
        kind: r.get("kind")?,
        text: r.get("text")?,
        options: json_col(r, "options")?,
        data: json_col(r, "data")?,
        state: enum_col(r, "state")?,
        answer: r.get("answer")?,
        created_at: r.get("created_at")?,
    })
}
/// Ask the candidate something once. Asking again with the same kind and key while it is open
/// changes nothing.
pub fn ask(
    tx: &Tx,
    ws: &str,
    candidate: &str,
    (kind, key): (&str, &str),
    text: &str,
    options: &[&str],
    data: Value,
) -> Result<()> {
    let id = new_id("q");
    let n = tx.execute(
        "INSERT INTO careers_questions(id,workspace_id,candidate_id,kind,key,text,options,data,state,created_at,updated_at) VALUES(?,?,?,?,?,?,?,?,'open',?,?) ON CONFLICT DO NOTHING",
        params![id, ws, candidate, kind, key, text, json!(options).to_string(), data.to_string(), tx.now, tx.now],
    )?;
    if n == 1 {
        tx.emit(NewEvent::new(
            ws,
            "careers_questions",
            "created",
            &id,
            json!({"kind": kind, "candidate_id": candidate}),
        ))?;
    }
    Ok(())
}
pub fn withdraw_questions(tx: &Tx, candidate: &str, kind: &str, why: &str) -> Result<()> {
    for id in crate::db::strings(
        tx,
        "SELECT id FROM careers_questions WHERE candidate_id=? AND kind=? AND state='open'",
        [candidate, kind],
    )? {
        tx.advance::<QuestionMachine>(&id, QuestionEvent::Withdraw, Some(why))?;
    }
    Ok(())
}
pub fn open_questions(c: &Connection, candidate: &str) -> Result<Vec<Question>> {
    all(
        c,
        "SELECT * FROM careers_questions WHERE candidate_id=? AND state='open' ORDER BY created_at",
        [candidate],
        question_row,
    )
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct Decide {
    pub id: String,
    /// What you decided, in your own words.
    pub decision: String,
}
#[derive(Debug, Deserialize, JsonSchema)]
pub struct FinishTodo {
    pub id: String,
    pub note: Option<String>,
}

fn todo_in(db: &Connection, ws: &str, id: &str) -> Result<Todo> {
    opt(db, "SELECT * FROM careers_todos WHERE workspace_id=? AND id=?", [ws, id], todo_row)?
        .ok_or_else(|| chausar_kernel::Error::not_found("to-do", id))
}

pub fn register(s: &mut Setup) {
    s.ops.add(Op::read("careers.flags", "List things that need a decision").ui_only(), |c: Ctx, _: Empty| async move {
        let ws = c.workspace()?;
        let out: Vec<Flag> = c.read(|db| all(db, "SELECT * FROM careers_flags WHERE workspace_id=? ORDER BY state!='open', deadline_at LIMIT 300", [ws], flag))?;
        Ok(out)
    });
    s.ops.add(
        Op::write("careers.flag_decide", "Record a decision on a flag").ui_only(),
        |c: Ctx, i: Decide| async move {
            let who = c.actor.to_string();
            let ws = c.workspace()?;
            c.write(|tx| {
                let sql = "SELECT 1 FROM careers_flags WHERE workspace_id=? AND id=?";
                if opt(tx, sql, [ws, &i.id], |_| Ok(()))?.is_none() {
                    return Err(chausar_kernel::Error::not_found("flag", &i.id));
                }
                tx.advance::<FlagMachine>(&i.id, FlagEvent::Decide, Some(&i.decision))?;
                tx.execute(
                    "UPDATE careers_flags SET decision=?, decided_by=? WHERE id=?",
                    params![i.decision, who, i.id],
                )?;
                Ok(tx.query_row("SELECT * FROM careers_flags WHERE id=?", [&i.id], flag)?)
            })
        },
    );
    s.ops.add(
        Op::read("careers.todos", "List work waiting in the job-search service").describe("Reminders to write, shortlists to build, applications to prepare and other work that came due. Finish each one when it is done."),
        |c: Ctx, _: Empty| async move {
            let ws = c.workspace()?.to_string();
            let pin = crate::access::scope(&c)?;
            // Leave preparation intact during review, so a clean recheck brings it back once.
            c.read(|db| {
                let rows: Vec<(Todo, String)> = all(db, "SELECT * FROM careers_todos t WHERE workspace_id=? AND state='open'
                    AND (t.kind NOT IN ('interview_confirm','interview_prep','interview_review') OR EXISTS (
                      SELECT 1 FROM careers_interviews i WHERE i.workspace_id=t.workspace_id AND i.candidate_id=t.candidate_id
                      AND (
                        (t.kind='interview_confirm' AND i.state='scheduled' AND t.key='interview_confirm:'||i.id)
                        OR (t.kind='interview_prep' AND i.state='confirmed' AND i.calendar_review IS NULL
                            AND t.key IN ('prep:'||i.id, 'interview_prep:'||i.id))
                        OR (t.kind='interview_review' AND i.state='confirmed' AND i.calendar_review IS NOT NULL
                            AND i.id=json_extract(t.data,'$.interview_id') AND t.key GLOB 'review:'||i.id||':*')
                      )))
                    ORDER BY (t.kind='interview_review') DESC, created_at LIMIT 300", [&ws], |r| {
                    Ok((todo_row(r)?, r.get("key")?))
                })?;
                let mut todos = Vec::new();
                for (mut t, key) in rows.into_iter().filter(|(t, _)| pin.allows(t.candidate_id.as_deref())) {
                    // This is a view of the original task. Never trust a saved action or
                    // panel target when the application may have changed since approval.
                    if t.kind == "check_application" {
                        continue;
                    }
                    if t.kind == "submit" {
                        let Some(candidate) = t.candidate_id.as_deref() else { continue };
                        let Some(a) = crate::due::submission(db, &ws, candidate, &key)? else { continue };
                        match a.state {
                            ApplicationState::Approved => {
                                t.detail = format!("Send the approved application for {} at {}.", a.pack.title, a.pack.company);
                                t.data = json!({"application_id":a.id, "fingerprint":a.fingerprint});
                            }
                            ApplicationState::Uncertain => {
                                let flag: Option<String> = opt(db,
                                    "SELECT id FROM careers_flags WHERE workspace_id=? AND candidate_id=? AND kind='ops' AND key=? AND state='open'",
                                    params![ws, candidate, format!("{candidate}:ops:uncertain:{}", a.id)], |r| r.get(0))?;
                                t.kind = "check_application".into();
                                t.detail = arrival_check(&a.pack.company);
                                t.data = json!({"application_id":a.id, "bridge":a.route == "bridge", "flag_id":flag, "title":a.pack.title});
                            }
                            _ => continue,
                        }
                    }
                    if t.kind == "apply_yourself" {
                        let Some(candidate) = t.candidate_id.as_deref() else { continue };
                        let Some(a) = crate::due::handoff(db, candidate, &key)? else { continue };
                        t.data["application_id"] = json!(a.id);
                        t.data["fingerprint"] = json!(a.fingerprint);
                    }
                    todos.push(t);
                }
                Ok(todos)
            })
        },
    );
    s.ops.add(
        Op::write("careers.todo_finish", "Mark a piece of job-search work as done"),
        |c: Ctx, i: FinishTodo| async move {
            let ws = c.workspace()?;
            let reviewed = c.read(|db| todo_in(db, ws, &i.id))?;
            if let Some(id) = &reviewed.candidate_id {
                crate::access::check(&c, id, "careers.todo_finish")?;
            } else {
                crate::policy::check(&c, "careers.todo_finish")?;
            }
            c.write(|tx| {
                let t = todo_in(tx, ws, &i.id)?;
                if t.candidate_id != reviewed.candidate_id {
                    return Err(chausar_kernel::Error::not_found("to-do", &i.id));
                }
                if t.kind == "interview_review" {
                    return Err(chausar_kernel::Error::conflict(crate::booking_review::CHECK));
                }
                tx.advance::<TodoMachine>(&i.id, TodoEvent::Finish, i.note.as_deref())?;
                tx.execute(
                    "UPDATE careers_todos SET note=? WHERE workspace_id=? AND id=?",
                    params![i.note, ws, i.id],
                )?;
                todo_in(tx, ws, &i.id)
            })
        },
    );
}
