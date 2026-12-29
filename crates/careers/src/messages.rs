//! Messages from the service to a candidate. This module decides that one is due; the wording is
//! data that the playbook or the owner supplies. Without wording, the work becomes a to-do instead
//! of a message nobody approved.

use crate::db::{maybe, need, setting, todo};
use crate::{candidates, due, flags, heard, lint, notices, stages};
use chausar_kernel::{Actor, Code, Ctx, Error, JobCtx, JobHandler, NewJob, Op, Outcome, Result, Setup, Tx};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

/// A message is due. `key` is the real-world message, so it can go out once only.
/// `by` is whose action made it due, and it goes out on no more than their authority.
pub fn tell(
    tx: &Tx,
    ws: &str,
    candidate: &str,
    kind: &str,
    vars: Value,
    key: &str,
    by: &Actor,
) -> Result<()> {
    tx.enqueue(
        NewJob::new(
            ws,
            "careers.tell",
            json!({"candidate_id": candidate, "kind": kind, "vars": vars, "key": key, "by": by}),
        )
        .dedupe(format!("tell:{key}"))
        .lane(format!("tell:{candidate}"))
        .attempts(4),
    )?;
    Ok(())
}

/// How we reach someone: WhatsApp when we have their number, otherwise email.
pub fn channel(who: &candidates::Candidate) -> &'static str {
    if who.phone.is_some() { "whatsapp" } else { "email" }
}
/// The connector a message leaves through. Email can be any mailbox that is signed in.
pub async fn connector(c: &Ctx, who: &candidates::Candidate) -> Result<String> {
    if channel(who) == "whatsapp" {
        return Ok("whatsapp".into());
    }
    let all = maybe(c, "connections.list", json!({})).await?.unwrap_or_default();
    let ready = |name: &str| {
        all.as_array().into_iter().flatten().any(|x| x["connector"] == name && x["state"] == "ready")
    };
    Ok(["gmail", "outlook", "mail"].into_iter().find(|n| ready(n)).unwrap_or("gmail").into())
}
/// Whether the candidate agreed to this use. No record, or no way to check, means no.
pub async fn consented(c: &Ctx, who: &candidates::Candidate, purpose: &str) -> Result<(bool, String)> {
    consented_at(c, who, purpose, who.phone.as_deref().or(who.email.as_deref()), channel(who)).await
}

pub(super) async fn consented_at(
    c: &Ctx,
    who: &candidates::Candidate,
    purpose: &str,
    address: Option<&str>,
    channel: &str,
) -> Result<(bool, String)> {
    // Before they join, the only record is what they ticked on the form, kept under their address.
    let about = who.consent_at.map(|_| json!({"type": "candidate", "id": who.id}));
    let q = json!({"address": address, "about": about, "purpose": purpose, "channel": channel});
    let v = need(c, "consent.check", "Checking consent", q).await?;
    Ok((v["allowed"] == true, v["why"].as_str().unwrap_or("there is no record of consent").to_string()))
}

/// Someone past the invitation whose agreement was never written on their record: copy it from the
/// consent record if one exists, and tell the owner either way. Agreement is never assumed.
pub async fn reconcile(c: &Ctx) -> Result<()> {
    let ws = c.workspace()?.to_string();
    let gaps = c.read(|db| crate::db::strings(db, "SELECT id FROM careers_candidates WHERE workspace_id=? AND consent_at IS NULL AND opted_out_at IS NULL AND state NOT IN ('picked','closed')", [&ws]))?;
    for id in gaps {
        let who = c.read(|db| candidates::get(db, &id))?;
        // One question about the person and their address together, so a no under either is seen.
        let q = json!({"about": {"type": "candidate", "id": id}, "address": who.phone.as_ref().or(who.email.as_ref()), "purpose": "service", "channel": channel(&who)});
        let v = need(c, "consent.check", "Checking consent", q).await?;
        let r = &v["record"];
        let at = (v["allowed"] == true)
            .then(|| r["evidence"]["at"].as_i64().or(r["recorded_at"].as_i64()).unwrap_or(c.k.now()));
        c.write(|tx| {
            let words = match at {
                Some(t) => {
                    tx.execute("UPDATE careers_candidates SET consent_at=? WHERE id=?", chausar_kernel::rusqlite::params![t, id])?;
                    format!("{}'s agreement was recorded but missing from their record. It has been copied over.", who.name)
                }
                None => format!("{} is being helped, but there is no record that they agreed. Nothing is sent until there is.", who.name),
            };
            flags::raise(tx, &ws, Some(&id), "consent", if at.is_some() { "copied" } else { "none" }, &words)
        })?;
    }
    Ok(())
}

#[derive(Debug, Clone, Deserialize)]
pub struct Tell {
    pub candidate_id: String,
    pub kind: String,
    pub vars: Value,
    pub key: String,
    pub by: Actor,
}
/// Blanks whose value this module makes up itself: counts and times. Everything else, such as an
/// employer's name, was written by a job board or an assistant.
const OURS: &[&str] = &["name", "page", "count", "times", "when"];
/// The first name if it is one. A sign-up form can hold anything, and this goes out under our name.
pub fn first_name(name: &str) -> &str {
    let n = name.split_whitespace().next().unwrap_or_default();
    let plain = |c: char| c.is_alphabetic() || matches!(c, '\'' | '-' | '\u{900}'..='\u{dff}');
    if !n.is_empty() && n.chars().count() <= 30 && n.chars().all(plain) { n } else { "there" }
}
/// Either something, or why not.
pub type Maybe<T> = std::result::Result<T, String>;

/// The owner's wording for a message that may go now, or why it does not go. What has to be noted
/// about not sending it is noted here.
pub async fn ready(
    c: &Ctx,
    ws: &str,
    who: &candidates::Candidate,
    t: &Tell,
    announced_reply: bool,
) -> Result<Maybe<String>> {
    if let Err(e) = crate::policy::check(&c.clone().with_actor(t.by.clone()), "careers.write") {
        if e.code == Code::NotAllowedNow {
            return Ok(Err(e.message));
        }
        return Err(e);
    }
    if c.read(|db| stages::paused(db, &who.id))? || who.opted_out_at.is_some() {
        return Ok(Err("they are paused or asked us to stop".into()));
    }
    let about = due::about(&t.key);
    if matches!(t.kind.as_str(), "interview_confirm" | "interview_prep") {
        // A delayed template reply or restart can come after the interview, or a reschedule.
        let meeting = c.read(|db| crate::interviews::get(db, about))?;
        if meeting.calendar_review.is_some() {
            return Ok(Err(crate::booking_review::CHECK.into()));
        }
        if meeting.candidate_id != who.id
            || !matches!(
                meeting.state,
                crate::machines::InterviewState::Scheduled | crate::machines::InterviewState::Confirmed
            )
            || meeting.starts_at.is_none_or(|time| time <= c.k.now())
        {
            return Ok(Err("it has happened already".into()));
        }
    }
    let wanted = c.read(|db| {
        if t.kind == "shortlist_ready" {
            // A reply can come after they accepted through the page. The announced list still
            // belongs in that digest, but a later list must never revive an obsolete notice.
            return Ok(crate::db::opt(db,
                "SELECT 1 FROM careers_opportunities WHERE workspace_id=? AND candidate_id=?
                 AND 'shortlist:' || candidate_id || ':' || shown_at=?
                 AND (state='shown' OR (? AND state IN ('accepted','working','replied','interview','resting','won'))) LIMIT 1",
                chausar_kernel::rusqlite::params![ws, who.id, t.key, announced_reply && who.stage != crate::machines::Stage::Closed],
                |_| Ok(()))?.is_some());
        }
        due::wanted(db, &who.id, &t.kind, &t.key, 0)
    })?;
    if !wanted {
        return Ok(Err("it has happened already".into()));
    }
    if let Some(why) = c.read(|db| crate::out::shut(db, ws, &who.id))? {
        // Kept so a comparison can show who would have been written to. Never sent later.
        c.write(|tx| {
            tx.execute(
                "INSERT INTO careers_held(workspace_id,candidate_id,kind,key,at) VALUES(?,?,?,?,?)",
                chausar_kernel::rusqlite::params![ws, who.id, t.kind, t.key, tx.now],
            )?;
            Ok(())
        })?;
        return Ok(Err(why.into()));
    }
    let Some(text) = c.read(|db| setting::<String>(db, ws, &format!("text.{}", t.kind)))? else {
        c.write(|tx| {
            // A reminder that comes round again while the last one still waits is the same piece of
            // work: one to-do per person and kind, not one per reminder.
            let again = t.kind.starts_with("nudge_") || t.kind == "opt_in_reminder";
            if again
                && tx.execute(
                    "UPDATE careers_todos SET data=?, updated_at=? WHERE workspace_id=? AND candidate_id=? AND kind=? AND state='open'",
                    chausar_kernel::rusqlite::params![t.vars.to_string(), tx.now, ws, who.id, t.kind],
                )? > 0
            {
                return Ok(false);
            }
            let what = format!("Write to {}: {}. This message has no wording yet.", who.name, t.kind.replace('_', " "));
            todo(tx, ws, Some(&who.id), &t.kind, &t.key, &what, t.vars.clone())
        })?;
        return Ok(Err("no wording yet".into()));
    };
    let purpose = purpose(who);
    let (ok, why) = consented(c, who, purpose).await?;
    if !ok {
        c.write(|tx| {
            let what = format!("A message to {} was not sent: {why}.", who.name);
            flags::raise(tx, ws, Some(&who.id), "consent", purpose, &what)
        })?;
        return Ok(Err(why));
    }
    Ok(Ok(text))
}
/// What they agreed to: to be asked whether they want this, or to be helped.
pub fn purpose(who: &candidates::Candidate) -> &'static str {
    if who.consent_at.is_none() { "invite" } else { "service" }
}

pub struct Words {
    pub text: String,
    /// Words a job board or an assistant wrote are in it.
    pub filled: bool,
}
/// The finished words of one message, or why they cannot be used.
pub async fn words(
    job: &JobCtx,
    ws: &str,
    who: &candidates::Candidate,
    t: &Tell,
    wording: &str,
) -> Result<Maybe<Words>> {
    let filled = t
        .vars
        .as_object()
        .into_iter()
        .flatten()
        .any(|(k, _)| !OURS.contains(&k.as_str()) && wording.contains(&format!("{{{k}}}")));
    let link: Option<String> = if wording.contains("{page}") {
        // One link for everything that goes in the same message: making another ends the first.
        let made = job.step("page", || async { crate::page::fresh(job, ws, &who.id) }).await?;
        if made.is_none() {
            let what = format!(
                "Write to {}: {}. The wording has a link to their page in it, and there is no address yet where they could open it.",
                who.name,
                t.kind.replace('_', " ")
            );
            job.write(|tx| todo(tx, ws, Some(&who.id), &t.kind, &t.key, &what, t.vars.clone()))?;
            return Ok(Err("no address for their page".into()));
        }
        made
    } else {
        None
    };
    let mut text = wording.replace("{name}", first_name(&who.name));
    if let Value::Object(m) = &t.vars {
        for (k, v) in m {
            text = text.replace(&format!("{{{k}}}"), &v.as_str().map_or_else(|| v.to_string(), Into::into));
        }
    }
    let found = job.read(|c| lint::review(c, ws, &who.id, &text, lint::Audience::Candidate))?;
    if lint::blocked(&found) {
        job.write(|tx| {
            let what = format!(
                "The saved wording for \"{}\" cannot be used. {}",
                t.kind.replace('_', " "),
                lint::say(&found)
            );
            flags::raise(tx, ws, Some(&who.id), "wording", &t.kind, &what)
        })?;
        return Ok(Err("wording".into()));
    }
    // Our own link goes in last, after the wording was checked for links that are not ours.
    Ok(Ok(Words { text: text.replace("{page}", link.as_deref().unwrap_or_default()), filled }))
}
/// Whose authority it goes out on. The owner wrote the wording, so Chausar may send it, or the
/// assistant that made it due may, as far as its own permissions go. Once a job board's or an
/// assistant's words go in, the owner sees the finished message first.
pub fn sender(by: &[Actor], filled: bool) -> Actor {
    match heard::least(by) {
        Actor::System { .. } if filled => heard::asked(),
        a => a,
    }
}

/// Puts a message that is due in line. `notices` decides when it goes and sends it.
pub struct TellJob;
#[async_trait::async_trait]
impl JobHandler for TellJob {
    async fn run(&self, job: JobCtx) -> Result<Outcome> {
        let t: Tell = job.payload()?;
        let ws = job.workspace()?.to_string();
        let who = job.read(|c| candidates::get_in(c, &ws, &t.candidate_id))?;
        if let Err(why) = ready(&job, &ws, &who, &t, false).await? {
            return Ok(Outcome::Done(json!({ "sent": false, "why": why })));
        }
        job.write(|tx| notices::add(tx, &ws, &t))?;
        Ok(Outcome::Done(json!({ "in_line": true })))
    }
}

/// Words written to one candidate, by whoever runs the service.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct Write {
    pub candidate_id: String,
    /// The message. It may not promise a result, state a term you have not decided, or carry
    /// anybody else's details.
    pub text: String,
    /// The same key is never sent twice. Give the message you answer, or any name of your own.
    pub key: String,
}
/// Checked as a service message is, and sent as whoever wrote it, so their permissions decide.
async fn write(c: &Ctx, i: Write) -> Result<Value> {
    let ws = c.workspace()?.to_string();
    let who = c.read(|db| candidates::get_in(db, &ws, &i.candidate_id))?;
    if who.opted_out_at.is_some() || c.read(|db| stages::paused(db, &who.id))? {
        return Err(Error::new(Code::NotAllowedNow, format!("{} is paused or asked us to stop.", who.name)));
    }
    let found = c.read(|db| lint::review(db, &ws, &who.id, &i.text, lint::Audience::Candidate))?;
    if lint::blocked(&found) {
        return Err(Error::invalid(format!("That message cannot be sent. {}", lint::say(&found)))
            .recovery("Take it out. For a price, a refund or a promise use careers.terms_say.")
            .data(json!({ "findings": found })));
    }
    let (ok, why) = consented(&c.clone().with_actor(Actor::system("careers")), &who, purpose(&who)).await?;
    if !ok {
        return Err(Error::new(
            Code::NotAllowedNow,
            format!("A message to {} was not sent: {why}.", who.name),
        ));
    }
    let to = who.phone.clone().or(who.email.clone());
    let message = json!({"to": to, "channel": connector(c, &who).await?, "text": i.text.trim(), "purpose": purpose(&who), "key": format!("careers:write:{}:{}", who.id, i.key.trim())});
    crate::policy::check(c, "careers.write")?;
    crate::out::call_as(c, &who.id, "inbox.send", "Messaging", message).await
}
#[derive(Debug, serde::Serialize, JsonSchema)]
pub struct Written {
    pub sent: bool,
    /// The message in the inbox.
    pub message_id: Option<String>,
}

pub fn register(s: &mut Setup) {
    s.job("careers.tell", TellJob);
    s.ops.add(
        Op::write("careers.write", "Write to a candidate")
            .describe("Answer a candidate in your own words. Refused when it promises a result, states a price, refund or other term nobody has decided, or mentions somebody else. Asks for a yes wherever sending a message would."),
        |c: Ctx, i: Write| async move {
            crate::access::check(&c, &i.candidate_id, "careers.write")?;
            let v = write(&c, i).await?;
            Ok(Written { sent: v["state"] == "sent", message_id: v["message"]["id"].as_str().map(str::to_string) })
        },
    );
}
