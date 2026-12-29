//! When a message the service sends first may go. Nobody hears from us at night or twice in a day:
//! what is due waits for the morning and goes in one message. Somebody who is writing to us now gets
//! theirs at once. Outside WhatsApp's day, a short approved template goes first and the rest follows
//! when they answer. What WhatsApp holds back is kept, shown to the owner, and not tried again.

use crate::db::{all, opt, setting, strings, todo};
use crate::machines::*;
use crate::messages::{self, Tell};
use crate::templates::{self, Template};
use crate::{candidates, out, time};
use chausar_kernel::approval::{self, ApprovalState};
use chausar_kernel::rusqlite::{self, Connection, Row, params};
use chausar_kernel::{
    Actor, Code, Ctx, DAY, Error, Event, JobCtx, JobHandler, Kernel, MINUTE, Ms, NewJob, Outcome, Result,
    Setup, Subscriber, Tx, enum_col, json_col, new_id,
};
use serde::Deserialize;
use serde_json::{Value, json};

const JOB: &str = "careers.notice";
/// Somebody who wrote this recently is here, and is answered at once.
const HERE: Ms = 30 * MINUTE;
/// How long after their last message WhatsApp lets anybody write freely.
const WINDOW: Ms = DAY;
/// About a meeting with a date. Never bundled with, or held back by, anything else.
const DATED: &str = "interview_";
/// The message is the question itself, so nothing follows the template.
const INVITES: &[&str] = &["invite", "opt_in_reminder"];
/// WhatsApp's own codes for "this person got enough of these": a limit per person, and a test group
/// that gets none.
const CAPPED: &[&str] = &["131049", "130472"];

#[derive(Debug, Clone)]
struct Line {
    id: String,
    state: NoticeState,
    proactive: bool,
    /// Tried before, so the inbox already knows its key.
    again: bool,
    send_at: Ms,
    tell: Tell,
}
fn line(r: &Row) -> rusqlite::Result<Line> {
    let state: NoticeState = enum_col(r, "state")?;
    Ok(Line {
        id: r.get("id")?,
        state,
        proactive: r.get("proactive")?,
        again: state != NoticeState::Waiting || r.get::<_, Option<String>>("problem")?.is_some(),
        send_at: r.get("send_at")?,
        tell: Tell {
            candidate_id: r.get("candidate_id")?,
            kind: r.get("kind")?,
            vars: json_col(r, "vars")?,
            key: r.get("key")?,
            by: json_col(r, "by")?,
        },
    })
}
fn wrote(c: &Connection, id: &str) -> Result<Option<Ms>> {
    Ok(opt(c, "SELECT last_wrote_at FROM careers_candidates WHERE id=?", [id], |r| r.get(0))?.flatten())
}
/// Whether they are writing to us now.
pub fn here(c: &Connection, id: &str, now: Ms) -> Result<bool> {
    Ok(wrote(c, id)?.is_some_and(|t| now - t < HERE))
}
/// Whether they already had a message today that they had not asked for.
fn spent(c: &Connection, id: &str, zone: &str, now: Ms) -> Result<bool> {
    let sql = "SELECT 1 FROM careers_notices WHERE candidate_id=? AND proactive=1 AND sent_at>=? AND substr(kind,1,10)!=? LIMIT 1";
    Ok(opt(c, sql, params![id, time::day_start(now, zone), DATED], |_| Ok(()))?.is_some())
}

/// Put one in line. The same real-world message is only ever there once.
pub fn add(tx: &Tx, ws: &str, t: &Tell) -> Result<()> {
    let here = here(tx, &t.candidate_id, tx.now)?;
    tx.execute(
        "INSERT INTO careers_notices(id,workspace_id,candidate_id,kind,key,vars,by,state,proactive,send_at,created_at,updated_at) VALUES(?,?,?,?,?,?,?,'waiting',?,?,?,?) ON CONFLICT DO NOTHING",
        params![new_id("ntc"), ws, t.candidate_id, t.kind, t.key, t.vars.to_string(), serde_json::to_string(&t.by)?, !here, tx.now, tx.now, tx.now],
    )?;
    plan(tx, ws, &t.candidate_id)
}

/// Decide what goes to one candidate now, and when the rest does.
pub fn plan(tx: &Tx, ws: &str, id: &str) -> Result<()> {
    let zone: String = tx.query_row(
        "SELECT timezone FROM careers_candidates WHERE workspace_id=? AND id=?",
        [ws, id],
        |r| r.get(0),
    )?;
    let rows = all(
        tx,
        "SELECT * FROM careers_notices WHERE workspace_id=? AND candidate_id=? AND batch IS NULL AND state IN ('waiting','announced','held') ORDER BY created_at, rowid",
        [ws, id],
        line,
    )?;
    // A complaint gets only the owner's acknowledgement. Bundling it with an employer's
    // words would make even that acknowledgement wait for the employer wording to be approved.
    // Interview messages likewise keep their own decision, even after a candidate writes back.
    let present = here(tx, id, tx.now)?;
    let (separate, rest): (Vec<&Line>, Vec<&Line>) = rows
        .iter()
        .filter(|l| present || (l.state == NoticeState::Waiting && l.send_at <= tx.now))
        .partition(|l| l.tell.kind.starts_with(DATED) || l.tell.kind == crate::topics::HOLDING);
    let spent = !present && !rest.is_empty() && spent(tx, id, &zone, tx.now)?;
    for (lines, spent) in separate.chunks(1).map(|d| (d.to_vec(), false)).chain([(rest, spent)]) {
        let at = if present { tx.now } else { time::may_write_at(tx.now, &zone, spent) };
        if at <= tx.now {
            together(tx, ws, id, &lines)?;
        } else {
            for l in lines {
                tx.execute("UPDATE careers_notices SET send_at=? WHERE id=?", params![at, l.id])?;
            }
        }
    }
    Ok(())
}
fn together(tx: &Tx, ws: &str, id: &str, lines: &[&Line]) -> Result<()> {
    if lines.is_empty() {
        return Ok(());
    }
    let batch = new_id("batch");
    for l in lines {
        tx.execute("UPDATE careers_notices SET batch=? WHERE id=?", [&batch, &l.id])?;
    }
    tx.enqueue(
        NewJob::new(ws, JOB, json!({ "candidate_id": id, "batch": batch }))
            .dedupe(format!("{JOB}:{batch}"))
            .lane(format!("tell:{id}"))
            .attempts(4),
    )?;
    Ok(())
}
/// What is due for anybody.
pub fn tick(tx: &Tx, ws: &str) -> Result<()> {
    for id in strings(
        tx,
        "SELECT DISTINCT candidate_id FROM careers_notices WHERE workspace_id=? AND state='waiting' AND batch IS NULL AND send_at<=?",
        params![ws, tx.now],
    )? {
        plan(tx, ws, &id)?;
    }
    Ok(())
}
/// Nothing that waits is wanted any more: they stopped, are paused, or it is over.
pub fn drop_all(tx: &Tx, candidate: &str, why: &str) -> Result<()> {
    for id in strings(
        tx,
        "SELECT id FROM careers_notices WHERE candidate_id=? AND state IN ('waiting','announced','held')",
        [candidate],
    )? {
        tx.advance::<NoticeMachine>(&id, NoticeEvent::Drop, Some(why))?;
    }
    Ok(())
}

/// What became of one, unless it changed meanwhile: they may have said stop while it was on its way.
fn settle(
    tx: &Tx,
    l: &Line,
    e: NoticeEvent,
    message: Option<&str>,
    t: Option<&str>,
    problem: Option<&str>,
) -> Result<()> {
    let now: NoticeState = {
        let raw: String =
            tx.query_row("SELECT state FROM careers_notices WHERE id=?", [&l.id], |r| r.get(0))?;
        <NoticeMachine as chausar_kernel::Machine>::parse(&raw).unwrap_or(NoticeState::Dropped)
    };
    let left = matches!(e, NoticeEvent::Send | NoticeEvent::Announce | NoticeEvent::Ask);
    if <NoticeMachine as chausar_kernel::Machine>::next(now, e).is_some() {
        tx.advance::<NoticeMachine>(&l.id, e, problem)?;
    }
    tx.execute(
        "UPDATE careers_notices SET batch=NULL, message_id=coalesce(?,message_id), template=coalesce(?,template), problem=?, sent_at=CASE WHEN ? THEN ? ELSE sent_at END WHERE id=?",
        params![message, t, problem, left, tx.now, l.id],
    )?;
    if e == NoticeEvent::Send {
        // It had become a to-do when it could not go out.
        let ws: String =
            tx.query_row("SELECT workspace_id FROM careers_notices WHERE id=?", [&l.id], |r| r.get(0))?;
        if let Some(todo) = opt(
            tx,
            "SELECT id FROM careers_todos WHERE workspace_id=? AND key=? AND state='open'",
            [&ws, &l.tell.key],
            |r| r.get::<_, String>(0),
        )? {
            tx.advance::<TodoMachine>(&todo, TodoEvent::Finish, Some("it has been sent"))?;
        }
    }
    Ok(())
}

/// One message to one person, from everything that waited for the same moment.
pub struct Deliver;
#[derive(Deserialize)]
struct Batch {
    candidate_id: String,
    batch: String,
}
fn batch(c: &Connection, ws: &str, id: &str, b: &str) -> Result<Vec<Line>> {
    all(
        c,
        "SELECT * FROM careers_notices WHERE workspace_id=? AND candidate_id=? AND batch=? AND state IN ('waiting','announced','held') ORDER BY created_at, rowid",
        [ws, id, b],
        line,
    )
}
fn done(sent: bool, why: &str) -> Result<Outcome> {
    Ok(Outcome::Done(json!({ "sent": sent, "why": why })))
}
#[async_trait::async_trait]
impl JobHandler for Deliver {
    async fn run(&self, job: JobCtx) -> Result<Outcome> {
        let b: Batch = job.payload()?;
        let (ws, now) = (job.workspace()?.to_string(), job.k.now());
        let (who, wrote, lines) = job.read(|c| {
            Ok((
                candidates::get_in(c, &ws, &b.candidate_id)?,
                wrote(c, &b.candidate_id)?,
                batch(c, &ws, &b.candidate_id, &b.batch)?,
            ))
        })?;
        let here = wrote.is_some_and(|t| now - t < HERE);
        // The night began while this waited its turn.
        if !here && lines.iter().any(|l| l.proactive) && time::quiet(now, &who.timezone) {
            job.write(|tx| {
                tx.execute("UPDATE careers_notices SET batch=NULL WHERE workspace_id=? AND candidate_id=? AND batch=?", [&ws, &who.id, &b.batch])?;
                plan(tx, &ws, &who.id)
            })?;
            return done(false, "it waits for the morning");
        }
        let (mut going, mut parts, mut filled) = (vec![], vec![], false);
        for l in lines {
            let made =
                match messages::ready(&job, &ws, &who, &l.tell, here && l.state == NoticeState::Announced)
                    .await?
                {
                    Ok(wording) => messages::words(&job, &ws, &who, &l.tell, &wording).await?,
                    Err(why) => Err(why),
                };
            match made {
                Ok(w) => {
                    filled |= w.filled;
                    parts.push(w.text);
                    going.push(l);
                }
                Err(why) => job.write(|tx| settle(tx, &l, NoticeEvent::Drop, None, None, Some(&why)))?,
            }
        }
        if going.is_empty() {
            return done(false, "nothing is left to say");
        }
        if here {
            job.write(|tx| {
                tx.execute("UPDATE careers_notices SET proactive=0 WHERE workspace_id=? AND candidate_id=? AND batch=?", [&ws, &who.id, &b.batch])?;
                Ok(())
            })?;
        }
        let Some(to) = who.phone.clone().or(who.email.clone()) else {
            return Err(Error::new(Code::Missing, format!("{} has no phone number or email.", who.name)));
        };
        let via = messages::connector(&job, &who).await?;
        let by: Vec<Actor> = going.iter().map(|l| l.tell.by.clone()).collect();
        let key = match &going[..] {
            [one] if !one.again => format!("careers:{}", one.tell.key),
            _ => format!("careers:notice:{}", b.batch),
        };
        let go = Going { job: &job, ws: &ws, who: &who, to: &to, via: &via, lines: &going };
        // WhatsApp would refuse it, so nobody is asked about a message that cannot go.
        if via == "whatsapp" && wrote.is_some_and(|t| now - t >= WINDOW) {
            return go.announce(&by, &b.batch, wrote).await;
        }
        let text = bundle(&parts);
        let message =
            json!({"to": to, "channel": via, "text": text, "purpose": messages::purpose(&who), "key": key});
        match go.send(messages::sender(&by, filled), message).await {
            Ok(id) => go
                .settled(NoticeEvent::Send, Some(&id), None, None)
                .map(|()| Outcome::Done(json!({"sent": true, "message_id": id}))),
            // The owner has been shown exactly this message, and it goes out if they say yes.
            Err(e) if e.code == Code::ApprovalRequired => go.asked(NoticeEvent::Ask, &e, None),
            Err(e) if retry_or_check(&e) => Err(e),
            Err(e) if capped(&e.message, e.detail.as_deref(), e.data.as_ref()) => {
                go.settled(NoticeEvent::Hold, None, None, Some("WhatsApp held it back"))?;
                templates::held_back(&job, &ws, None, &who.name).await?;
                done(false, "WhatsApp held it back")
            }
            Err(e) if via == "whatsapp" && e.code == Code::NotAllowedNow => {
                go.announce(&by, &b.batch, wrote).await
            }
            // Not connected, or refused: a person has to look.
            Err(e) => go.give_to_a_person(&e.message),
        }
    }
    async fn gave_up(&self, k: &Kernel, job: &chausar_kernel::job::Job, error: &Error) {
        // Whether it arrived is not known, so it stays tied to this attempt and is never sent again.
        if error.code == Code::Uncertain {
            return;
        }
        let (Some(ws), Some(b)) = (job.workspace_id.clone(), job.payload["batch"].as_str()) else { return };
        let Some(id) = job.payload["candidate_id"].as_str() else { return };
        let done = k.db().write_as("system:careers", |tx| {
            for l in batch(tx, &ws, id, b)? {
                let name = candidates::name(tx, &l.tell.candidate_id)?;
                hand_over(tx, &ws, &name, &l, &error.message)?;
            }
            Ok(())
        });
        if let Err(e) = done {
            tracing::error!(error = %e.message, "could not record a message that was not sent");
        }
    }
}
/// It becomes work for a person, and goes out by itself only if the candidate writes first.
fn hand_over(tx: &Tx, ws: &str, name: &str, l: &Line, why: &str) -> Result<()> {
    let what = format!("A message to {name} was not sent. {why}");
    todo(tx, ws, Some(&l.tell.candidate_id), &l.tell.kind, &l.tell.key, &what, l.tell.vars.clone())?;
    settle(tx, l, NoticeEvent::Hold, None, None, Some(why))
}
struct Going<'a> {
    job: &'a JobCtx,
    ws: &'a str,
    who: &'a candidates::Candidate,
    to: &'a str,
    via: &'a str,
    lines: &'a [Line],
}
impl Going<'_> {
    async fn send(&self, as_: Actor, message: Value) -> Result<String> {
        let c = Ctx::clone(self.job).with_actor(as_);
        let v = out::call_as(&c, &self.who.id, "inbox.send", "Messaging", message).await?;
        Ok(v["message"]["id"].as_str().unwrap_or_default().to_string())
    }
    fn settled(
        &self,
        e: NoticeEvent,
        message: Option<&str>,
        t: Option<&str>,
        problem: Option<&str>,
    ) -> Result<()> {
        self.job.write(|tx| self.lines.iter().try_for_each(|l| settle(tx, l, e, message, t, problem)))
    }
    /// The request is kept with it, so the answer is seen.
    fn asked(&self, e: NoticeEvent, asked: &Error, t: Option<&str>) -> Result<Outcome> {
        let id = asked.data.as_ref().and_then(|d| d["approval_id"].as_str());
        self.settled(e, None, t, Some("waiting for your yes"))?;
        self.job.write(|tx| {
            for l in self.lines {
                tx.execute("UPDATE careers_notices SET approval_id=? WHERE id=?", params![id, l.id])?;
            }
            Ok(())
        })?;
        done(false, "waiting for your yes")
    }
    fn give_to_a_person(&self, why: &str) -> Result<Outcome> {
        self.job
            .write(|tx| self.lines.iter().try_for_each(|l| hand_over(tx, self.ws, &self.who.name, l, why)))?;
        done(false, why)
    }
    // A prompt only says that there is news. Even when its receipt was lost we never repeat it,
    // and the actual news has yet to go. A reply during dispatch must also release that news.
    fn wait_for_reply(
        &self,
        template: &str,
        message: Option<&str>,
        problem: Option<&str>,
        before: Option<Ms>,
    ) -> Result<()> {
        self.job.write(|tx| {
            for l in self.lines {
                settle(tx, l, NoticeEvent::Announce, message, Some(template), problem)?;
            }
            if wrote(tx, &self.who.id)? != before && here(tx, &self.who.id, tx.now)? {
                plan(tx, self.ws, &self.who.id)?;
            }
            Ok(())
        })
    }
    /// The approved template goes instead. It says nothing about what waits, so nobody but the owner
    /// wrote any of it.
    async fn announce(&self, by: &[Actor], batch: &str, before: Option<Ms>) -> Result<Outcome> {
        // Announced before, and they have not answered: once is enough.
        if self.lines.iter().all(|l| l.state == NoticeState::Announced) {
            return self
                .settled(NoticeEvent::Announce, None, None, None)
                .and_then(|()| done(false, "announced already"));
        }
        let invite = self.lines.iter().all(|l| INVITES.contains(&l.tell.kind.as_str()));
        let which = if invite { templates::Which::Invite } else { templates::Which::Notice };
        let Some(t) = self.job.read(|c| setting::<Template>(c, self.ws, which.key()))? else {
            return self.give_to_a_person(
                "WhatsApp only allows a free message within 24 hours of their last message, and you have not chosen a template for this.",
            );
        };
        let after = if invite { NoticeEvent::Send } else { NoticeEvent::Announce };
        let message = json!({
            "to": self.to, "channel": self.via, "purpose": messages::purpose(self.who), "key": format!("careers:notice:{batch}:template"),
            "template": {"name": t.name, "language": t.language, "params": t.params(&self.who.name)},
        });
        match self.send(messages::sender(by, false), message).await {
            Ok(id) => {
                if invite {
                    self.settled(NoticeEvent::Send, Some(&id), Some(&t.name), None)?;
                } else {
                    self.wait_for_reply(&t.name, Some(&id), None, before)?;
                }
                Ok(Outcome::Done(json!({"sent": true, "template": t.name, "message_id": id})))
            }
            Err(e) if !invite && e.code == Code::Uncertain => {
                self.wait_for_reply(&t.name, None, Some(&e.message), before)?;
                Err(e)
            }
            Err(e) if e.code == Code::ApprovalRequired => {
                self.asked(if invite { NoticeEvent::Ask } else { after }, &e, Some(&t.name))
            }
            Err(e) if retry_or_check(&e) => Err(e),
            Err(e) if capped(&e.message, e.detail.as_deref(), e.data.as_ref()) => {
                self.settled(NoticeEvent::Hold, None, Some(&t.name), Some("WhatsApp held it back"))?;
                templates::held_back(self.job, self.ws, Some(&t), &self.who.name).await?;
                done(false, "WhatsApp held it back")
            }
            Err(e) => self.give_to_a_person(&e.message),
        }
    }
}
// A shutdown is not a refusal. Return the interruption to the runner so it can resume
// the same batch with the same inbox key. An uncertain send always needs checking first.
fn retry_or_check(error: &Error) -> bool {
    error.code.is_transient() || matches!(error.code, Code::Cancelled | Code::Uncertain)
}

fn capped(message: &str, detail: Option<&str>, data: Option<&Value>) -> bool {
    let all = format!(
        "{message} {} {}",
        detail.unwrap_or_default(),
        data.map(Value::to_string).unwrap_or_default()
    );
    CAPPED.iter().any(|c| all.contains(c))
}

/// Several messages as one: each in its own paragraph, with one greeting at the top.
fn bundle(parts: &[String]) -> String {
    let greeting = parts.first().and_then(|p| p.split_once(',')).map(|(g, _)| format!("{g},"));
    let greeting = greeting.filter(|g| g.chars().count() <= 40 && !g.contains('\n'));
    let rest = parts.iter().skip(1).map(|p| match &greeting {
        Some(g) if p.starts_with(g.as_str()) => crate::terms::capital(p[g.len()..].trim_start()),
        _ => p.clone(),
    });
    parts.iter().take(1).cloned().chain(rest).collect::<Vec<_>>().join("\n\n")
}

/// The owner answered about a message they were shown.
fn answered(k: &Kernel, e: &Event) -> Result<()> {
    let Some(ws) = e.workspace_id.as_deref().filter(|_| e.kind == "state") else { return Ok(()) };
    let lines = k.db().read(|c| {
        all(c, "SELECT * FROM careers_notices WHERE workspace_id=? AND approval_id=? AND state IN ('asked','announced')", [ws, &e.entity_id], line)
    })?;
    let Some(first) = lines.first() else { return Ok(()) };
    let (a, name) = k
        .db()
        .read(|c| Ok((approval::get(c, &e.entity_id)?, candidates::name(c, &first.tell.candidate_id)?)))?;
    let id = a.result.as_ref().and_then(|r| r["message"]["id"].as_str());
    k.db().write_as("system:careers", |tx| {
        for l in &lines {
            let asked = l.state == NoticeState::Asked;
            match a.state {
                ApprovalState::Done if asked => settle(tx, l, NoticeEvent::Send, id, None, None)?,
                ApprovalState::Done => {
                    tx.execute(
                        "UPDATE careers_notices SET message_id=?, problem=NULL WHERE id=?",
                        params![id, l.id],
                    )?;
                }
                ApprovalState::Failed => {
                    hand_over(tx, ws, &name, l, "You said yes, and it did not go through.")?
                }
                ApprovalState::Declined | ApprovalState::Expired | ApprovalState::Withdrawn if asked => {
                    settle(tx, l, NoticeEvent::Drop, None, None, Some("it was not approved"))?;
                }
                _ => {}
            }
        }
        Ok(())
    })
}

/// Delivery news comes after the send: WhatsApp accepts a message and says later that it held it back.
struct News;
#[async_trait::async_trait]
impl Subscriber for News {
    async fn on_event(&self, k: &Kernel, e: &Event) -> Result<()> {
        if e.topic == "approvals" {
            return answered(k, e);
        }
        let (Some(ws), "delivery", true) =
            (&e.workspace_id, e.kind.as_str(), e.data["delivery_failure"] == true)
        else {
            return Ok(());
        };
        let message = e.data["message_id"].as_str().unwrap_or_default();
        let lines = k.db().read(|c| {
            all(c, "SELECT * FROM careers_notices WHERE workspace_id=? AND message_id=? AND state IN ('sent','announced')", [ws.as_str(), message], line)
        })?;
        let Some(first) = lines.first() else { return Ok(()) };
        let said = e.data["error"]["title"].as_str().unwrap_or("The other side did not say why");
        let why = format!("{}.", said.trim_end_matches('.'));
        let name = k.db().read(|c| candidates::name(c, &first.tell.candidate_id))?;
        let c = k.ctx(Actor::system("careers"), Some(ws));
        if !capped("", None, Some(&e.data["error"])) {
            return c.write(|tx| {
                lines.iter().try_for_each(|l| {
                    let what = format!("A message to {name} did not arrive. {why}");
                    todo(
                        tx,
                        ws,
                        Some(&l.tell.candidate_id),
                        "not_delivered",
                        &format!("not_delivered:{}", l.id),
                        &what,
                        json!({}),
                    )?;
                    settle(tx, l, NoticeEvent::Hold, None, None, Some(&why))
                })
            });
        }
        c.write(|tx| {
            lines
                .iter()
                .try_for_each(|l| settle(tx, l, NoticeEvent::Hold, None, None, Some("WhatsApp held it back")))
        })?;
        let used: Option<String> = c.read(|db| {
            Ok(db.query_row("SELECT template FROM careers_notices WHERE id=?", [&first.id], |r| r.get(0))?)
        })?;
        let t = match used {
            Some(name) => c.read(|db| templates::chosen(db, ws, &name))?,
            None => None,
        };
        templates::held_back(&c, ws, t.as_ref(), &name).await
    }
}

pub fn register(s: &mut Setup) {
    s.job(JOB, Deliver);
    s.subscribe("careers.delivery", &["inbox", "approvals"], News);
    templates::register(s);
    crate::waiting::register(s);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn several_messages_read_as_one() {
        let one = |s: &str| s.to_string();
        assert_eq!(
            bundle(&[
                one("Hello Priya, three roles for you."),
                one("Hello Priya, your pack is ready."),
                one("Orbit Labs closed.")
            ]),
            "Hello Priya, three roles for you.\n\nYour pack is ready.\n\nOrbit Labs closed."
        );
        assert_eq!(bundle(&[one("Just this")]), "Just this");
    }
    #[test]
    fn whatsapps_own_limit_is_told_apart_from_other_failures() {
        assert!(capped("x", Some("WhatsApp HTTP 400: {\"error\":{\"code\":131049}}"), None));
        assert!(capped("", None, Some(&json!({"code": 130472}))));
        assert!(!capped("The number is not on WhatsApp.", None, Some(&json!({"code": 131026}))));
    }
}
