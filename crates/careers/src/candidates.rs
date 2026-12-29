//! The candidate record and the operations that move it.

use crate::db::{all, need, opt};
use crate::guard::{self, Employers};
use crate::heard::{self, Heard};
use crate::machines::*;
use crate::stages::{self, WaitingOn};
use crate::{access, evidence, flags, service_email, text};
use chausar_kernel::rusqlite::{self, Connection, Row, params};
use chausar_kernel::{
    Actor, ById, Code, Ctx, Effect, Empty, Error, Facts, Ms, NewEvent, Op, Result, Setup, Tx, enum_col,
    enum_str, new_id,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Candidate {
    pub id: String,
    /// Short reference, safe to show anywhere.
    #[serde(rename = "ref")]
    pub reference: String,
    pub name: String,
    pub phone: Option<String>,
    pub email: Option<String>,
    pub timezone: String,
    pub stage: Stage,
    pub stage_at: Ms,
    /// When something must happen about this stage. Empty while paused or when nothing is due.
    pub deadline_at: Option<Ms>,
    pub nudges: i64,
    pub clock: ClockState,
    pub pause_reason: Option<String>,
    /// Who the next move belongs to. Separate from the stage.
    pub waiting_on: Option<WaitingOn>,
    pub waiting_for: Option<String>,
    pub employers: Employers,
    pub profile_confirmed_at: Option<Ms>,
    pub consent_at: Option<Ms>,
    pub opted_out_at: Option<Ms>,
    /// `each`: they approve every email. `sequence`: they approve a set at once.
    pub approval_level: String,
    pub close_reason: Option<String>,
    /// A test person, left out of every number.
    pub is_test: bool,
    pub last_activity_at: Ms,
    pub created_at: Ms,
}
const SELECT: &str = "SELECT c.*, k.state AS clock, k.reason AS pause_reason FROM careers_candidates c JOIN careers_clocks k ON k.id=c.id";
fn row(r: &Row) -> rusqlite::Result<Candidate> {
    Ok(Candidate {
        id: r.get("id")?,
        reference: r.get("ref")?,
        name: r.get("name")?,
        phone: r.get("phone")?,
        email: r.get("email")?,
        timezone: r.get("timezone")?,
        stage: enum_col(r, "state")?,
        stage_at: r.get("stage_at")?,
        deadline_at: r.get("deadline_at")?,
        nudges: r.get("nudges")?,
        clock: enum_col(r, "clock")?,
        pause_reason: r.get("pause_reason")?,
        waiting_on: r
            .get::<_, Option<String>>("waiting_on")?
            .and_then(|s| serde_json::from_value(json!(s)).ok()),
        waiting_for: r.get("waiting_for")?,
        employers: Employers { known: false, none: false, domains: vec![] },
        profile_confirmed_at: r.get("profile_confirmed_at")?,
        consent_at: r.get("consent_at")?,
        opted_out_at: r.get("opted_out_at")?,
        approval_level: r.get("approval_level")?,
        close_reason: r.get("close_reason")?,
        is_test: r.get("is_test")?,
        last_activity_at: r.get("last_activity_at")?,
        created_at: r.get("created_at")?,
    })
}
pub fn get(c: &Connection, id: &str) -> Result<Candidate> {
    let mut x = opt(c, &format!("{SELECT} WHERE c.id=?"), [id], row)?
        .ok_or_else(|| Error::not_found("candidate", id))?;
    x.employers = guard::employers(c, id)?;
    Ok(x)
}
/// Settings are read and changed inside the same workspace transaction. In particular,
/// changing an address must never put personal details back into a tombstone.
pub(crate) fn get_in(c: &Connection, ws: &str, id: &str) -> Result<Candidate> {
    let mut x = opt(c, &format!("{SELECT} WHERE c.workspace_id=? AND c.id=?"), [ws, id], row)?
        .ok_or_else(|| Error::not_found("candidate", id))?;
    x.employers = guard::employers(c, id)?;
    Ok(x)
}
pub(crate) fn editable(c: &Connection, ws: &str, id: &str) -> Result<Candidate> {
    let x = get_in(c, ws, id)?;
    if x.name == "Erased" {
        return Err(Error::not_found("candidate", id));
    }
    Ok(x)
}
pub fn list(c: &Connection, ws: &str) -> Result<Vec<Candidate>> {
    let mut out = all(
        c,
        &format!(
            "{SELECT} WHERE c.workspace_id=? ORDER BY c.state='closed', c.deadline_at IS NULL, c.deadline_at, c.created_at LIMIT 1000"
        ),
        [ws],
        row,
    )?;
    for x in &mut out {
        x.employers = guard::employers(c, &x.id)?;
    }
    Ok(out)
}
pub fn name(c: &Connection, id: &str) -> Result<String> {
    opt(c, "SELECT name FROM careers_candidates WHERE id=?", [id], |r| r.get(0))?
        .ok_or_else(|| Error::not_found("candidate", id))
}

pub struct NewCandidate<'a> {
    pub reference: Option<&'a str>,
    pub lead: Option<&'a str>,
    pub name: &'a str,
    pub phone: Option<String>,
    pub email: Option<String>,
    pub operator: Option<&'a str>,
    pub stage: Stage,
    pub is_test: bool,
    pub at: Ms,
    /// For their history: how they came to be here.
    pub how: &'a str,
}
fn fresh_ref(c: &Connection, ws: &str) -> Result<String> {
    const LETTERS: &[u8] = b"abcdefghjkmnpqrstuvwxyz23456789";
    loop {
        let r: String = uuid::Uuid::new_v4().as_bytes()[..8]
            .iter()
            .map(|b| LETTERS[*b as usize % LETTERS.len()] as char)
            .collect();
        let taken = opt(
            c,
            "SELECT 1 FROM careers_candidates WHERE workspace_id=?1 AND ref=?2 UNION SELECT 1 FROM careers_tombstones WHERE workspace_id=?1 AND ref=?2 UNION SELECT 1 FROM careers_leads WHERE workspace_id=?1 AND ref=?2",
            [ws, &r],
            |_| Ok(()),
        )?;
        if taken.is_none() {
            return Ok(r);
        }
    }
}
pub fn new_ref(c: &Connection, ws: &str) -> Result<String> {
    fresh_ref(c, ws)
}
pub fn create(tx: &Tx, ws: &str, n: NewCandidate) -> Result<String> {
    if let Some(p) = &n.phone {
        if stages::tombstoned(tx, ws, p)? {
            return Err(Error::conflict(
                "This person's record was erased, so they cannot be taken on again.",
            ));
        }
        if opt(tx, "SELECT 1 FROM careers_candidates WHERE workspace_id=? AND phone=?", [ws, p], |_| Ok(()))?
            .is_some()
        {
            return Err(Error::conflict("Someone with this phone number is already a candidate."));
        }
    }
    let reference = match n.reference {
        Some(r)
            if opt(
                tx,
                "SELECT 1 FROM careers_tombstones WHERE workspace_id=? AND ref=?",
                [ws, r],
                |_| Ok(()),
            )?
            .is_some() =>
        {
            return Err(Error::conflict(
                "This person's record was erased, so they cannot be taken on again.",
            ));
        }
        Some(r) => r.to_string(),
        None => fresh_ref(tx, ws)?,
    };
    let id = new_id("cand");
    tx.execute(
        "INSERT INTO careers_candidates(id,workspace_id,ref,lead_id,name,phone,email,operator,state,stage_at,deadline_at,waiting_on,is_test,last_activity_at,created_at,updated_at) VALUES(?,?,?,?,?,?,?,?,?,?,?,'candidate',?,?,?,?)",
        params![id, ws, reference, n.lead, n.name.trim(), n.phone, n.email, n.operator, n.stage.as_str(), n.at, stages::limit(n.stage).map(|l| n.at + l), n.is_test, n.at, n.at, tx.now],
    )?;
    tx.execute(
        "INSERT INTO careers_clocks(id,workspace_id,state,since,updated_at) VALUES(?,?,'running',?,?)",
        params![id, ws, n.at, tx.now],
    )?;
    stages::log(tx, ws, &id, None, n.stage, n.how, tx.actor(), n.at)?;
    tx.emit(NewEvent::new(ws, "careers_candidates", "created", &id, json!({ "ref": reference })))?;
    Ok(id)
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct Create {
    pub name: String,
    pub phone: Option<String>,
    pub email: Option<String>,
    /// A test person, left out of every number.
    #[serde(default)]
    pub is_test: bool,
}
#[derive(Debug, Deserialize, JsonSchema)]
pub struct Contact {
    pub id: String,
    pub phone: Option<String>,
    pub email: Option<String>,
    /// Such as `Asia/Kolkata`.
    pub timezone: Option<String>,
}
#[derive(Debug, Deserialize, JsonSchema)]
pub struct OptIn {
    pub id: String,
    /// What they wrote or tapped.
    pub words: String,
    /// The exact notice they agreed to.
    pub notice: String,
    pub notice_version: String,
    /// Where they said it, such as `whatsapp` or `web form`.
    pub channel: Option<String>,
    /// The message they agreed with. Needed from an assistant or a workflow.
    pub heard: Option<Heard>,
}
#[derive(Debug, Deserialize, JsonSchema)]
pub struct Reason {
    pub id: String,
    /// In plain words. The candidate's own words when it was their choice.
    pub why: String,
}
// Accept a whole, affirmative request. A quote from a refusal, a bare yes
// to some other question or an instruction for later must leave the pause in place.
text::pat!(
    RESUME_REQUEST,
    r"^(?:(?:yes,? |please |yes,? please |i (?:am ready|want) to |i'm ready to |let's )?(?:resume|restart|continue|carry on|keep going|start looking again|start applying again)(?: (?:my |the )?job search| searching for jobs| looking for jobs)?(?: now| please)?|(?:कृपया )?(?:मेरी )?(?:नौकरी की तलाश |काम )?(?:फिर से शुरू करें|दोबारा शुरू करें|जारी रखें|आगे बढ़ें)|(?:please )?(?:phir se shuru karo|dobara shuru karo|aage badho))[.!।]?$"
);

#[derive(Debug, Deserialize, JsonSchema)]
pub struct Resume {
    pub id: String,
    /// The message, sent after the pause, where they asked to carry on.
    pub statement_id: String,
    pub quote: String,
}
#[derive(Debug, Deserialize, JsonSchema)]
pub struct Waiting {
    pub id: String,
    pub on: WaitingOn,
    /// For what, in a few words.
    #[serde(rename = "for")]
    pub what: Option<String>,
}
#[derive(Debug, Deserialize, JsonSchema)]
pub struct Answer {
    /// The question.
    pub id: String,
    pub answer: String,
    /// The message they answered with. Needed from an assistant or a workflow.
    pub heard: Option<Heard>,
}
#[derive(Debug, Serialize, JsonSchema)]
pub struct StageEntry {
    pub from: Option<String>,
    pub to: String,
    pub reason: Option<String>,
    pub actor: String,
    pub at: Ms,
}
#[derive(Debug, Serialize, JsonSchema)]
pub struct Detail {
    pub candidate: Candidate,
    pub questions: Vec<flags::Question>,
    pub history: Vec<StageEntry>,
}
#[derive(Debug, Deserialize, JsonSchema)]
pub struct Approval {
    pub id: String,
    /// `each` or `sequence`.
    pub level: ApprovalLevel,
}
#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalLevel {
    Each,
    Sequence,
}

/// Keep an answer word for word, and act on it only where a tap has one clear meaning. Anything
/// typed is read by whoever runs the service, who then quotes it.
pub(crate) fn answered(
    tx: &Tx,
    ws: &str,
    q: &flags::Question,
    said: &str,
    picked: Option<usize>,
    source: evidence::ProfileReply<'_>,
) -> Result<evidence::Statement> {
    let who = q.candidate_id.as_str();
    let reference = format!("question:{}", q.id);
    let s = match (q.kind.as_str(), q.data["card_id"].as_str()) {
        ("profile", Some(card)) => {
            let (answer, s) = evidence::answer_card(tx, ws, who, card, (said, Some(&reference)), source)?;
            if answer.confirmed {
                return Ok(s);
            }
            s
        }
        _ => evidence::add_statement(tx, ws, who, source.kind(), Some(&reference), said, tx.now)?,
    };
    tx.advance::<QuestionMachine>(&q.id, QuestionEvent::Answer, None)?;
    tx.execute("UPDATE careers_questions SET answer=? WHERE id=?", params![said, q.id])?;
    let slot = picked
        .and_then(|n| serde_json::from_value::<crate::interviews::Slot>(q.data["slots"][n].clone()).ok());
    if let (true, Some(x)) = (q.kind == "availability", slot) {
        crate::interviews::free(tx, ws, who, x, said)?;
    }
    crate::db::todo(
        tx,
        ws,
        Some(who),
        "read_answer",
        &format!("read_answer:{}", q.id),
        &format!("They answered \"{}\": {}", q.text, text::clip(said, 300)),
        json!({"question_id": q.id, "statement_id": s.id, "opportunity_id": q.data["opportunity_id"]}),
    )?;
    Ok(s)
}

pub fn register(s: &mut Setup) {
    s.ops.add(Op::read("careers.candidates", "List candidates").describe("Everyone in the service, most urgent first. An agent working for one candidate sees only that one."), |c: Ctx, _: Empty| async move {
        let ws = c.workspace()?.to_string();
        let pin = access::scope(&c)?;
        Ok(c.read(|db| list(db, &ws))?.into_iter().filter(|x| pin.allows(Some(&x.id))).collect::<Vec<_>>())
    });
    s.ops.add(Op::read("careers.candidate", "Open a candidate"), |c: Ctx, i: ById| async move {
        access::check(&c, &i.id, "careers.candidate")?;
        c.read(|db| {
            let mut candidate = get_in(db, c.workspace()?, &i.id)?;
            if matches!(c.actor, Actor::Workflow { .. }) {
                // A workflow uses this address to decide which desk replies it can act on.
                // Hold it back while the file's confirmation or link needs the owner's review.
                match service_email::for_candidate(db, c.workspace()?, &i.id) {
                    Ok(Some(confirmed)) if !confirmed.matches_email(candidate.email.as_deref()) => candidate.email = None,
                    Err(e) if e.code == Code::Conflict => candidate.email = None,
                    Err(e) => return Err(e),
                    Ok(_) => {}
                }
            }
            Ok(Detail {
                candidate,
                questions: flags::open_questions(db, &i.id)?,
                history: all(db, "SELECT from_stage, to_stage, reason, actor, at FROM careers_stage_log WHERE candidate_id=? ORDER BY at DESC, id DESC LIMIT 100", [&i.id], |r| {
                    Ok(StageEntry { from: r.get(0)?, to: r.get(1)?, reason: r.get(2)?, actor: r.get(3)?, at: r.get(4)? })
                })?,
            })
        })
    });
    s.ops.add(
        Op::write("careers.candidate_create", "Take on a candidate directly").ui_only().for_team(),
        |c: Ctx, i: Create| async move {
            let ws = c.workspace()?.to_string();
            let phone = i
                .phone
                .as_deref()
                .map(|p| {
                    text::phone(p).ok_or_else(|| Error::invalid("That phone number does not look right."))
                })
                .transpose()?;
            let email = i
                .email
                .as_deref()
                .map(|e| {
                    text::email(e).ok_or_else(|| Error::invalid("That email address does not look right."))
                })
                .transpose()?;
            if i.name.trim().len() < 2 || (phone.is_none() && email.is_none()) {
                return Err(Error::invalid("Give a name, and a phone number or an email."));
            }
            c.write(|tx| {
                let id = create(
                    tx,
                    &ws,
                    NewCandidate {
                        reference: None,
                        lead: None,
                        name: &i.name,
                        phone,
                        email,
                        operator: None,
                        stage: Stage::Picked,
                        how: "taken on",
                        is_test: i.is_test,
                        at: tx.now,
                    },
                )?;
                get(tx, &id)
            })
        },
    );
    s.ops.add(
        Op::write("careers.candidate_contact_set", "Correct how to reach a candidate")
            .describe("Leave out what stays the same. A new number or email needs its own yes from them before anything is sent to it.")
            .ui_only().for_team(),
        |c: Ctx, i: Contact| async move {
            let ws = c.workspace()?.to_string();
            let read = |v: &Option<String>, f: fn(&str) -> Option<String>, why: &str| -> Result<Option<String>> {
                v.as_deref().map(|v| f(v).ok_or_else(|| Error::invalid(why))).transpose()
            };
            let phone = read(&i.phone, text::phone, "That phone number does not look right.")?;
            let email = read(&i.email, text::email, "That email address does not look right.")?;
            if i.timezone.as_deref().is_some_and(|z| z.parse::<chrono_tz::Tz>().is_err()) {
                return Err(Error::invalid("Use a timezone such as Asia/Kolkata."));
            }
            c.write(|tx| {
                editable(tx, &ws, &i.id)?;
                let email = if let Some(email) = &email
                    && let Some(confirmed) = service_email::for_candidate(tx, &ws, &i.id)?
                {
                    if !matches!(c.actor, Actor::Owner) {
                        return Err(Error::new(Code::Denied, "Only the owner can change a candidate's private service email."));
                    }
                    if !confirmed.matches_email(Some(email)) {
                        return Err(service_email::check_file());
                    }
                    Some(confirmed.email)
                } else {
                    email
                };
                if let Some(p) = &phone
                    && opt(tx, "SELECT 1 FROM careers_candidates WHERE workspace_id=? AND phone=? AND id!=?", [&ws, p, &i.id], |_| Ok(()))?.is_some()
                {
                    return Err(Error::conflict("Another candidate already has that number."));
                }
                tx.execute(
                    "UPDATE careers_candidates SET phone=coalesce(?,phone), email=coalesce(?,email), timezone=coalesce(?,timezone), updated_at=? WHERE workspace_id=? AND id=?",
                    params![phone, email, i.timezone, tx.now, ws, i.id],
                )?;
                crate::db::changed(tx, &ws, "careers_candidates", &i.id, "updated")?;
                get_in(tx, &ws, &i.id)
            })
        },
    );
    s.ops.add(
        Op::write("careers.candidate_opt_in", "Record that a candidate agreed to take part").describe("Only from something they wrote or tapped, with the exact notice they saw. Never infer agreement."),
        |c: Ctx, i: OptIn| async move {
            access::check(&c, &i.id, "careers.candidate_opt_in")?;
            let ws = c.workspace()?.to_string();
            if i.words.trim().is_empty() || i.notice.trim().is_empty() {
                return Err(Error::invalid("Give what they said and the notice they agreed to."));
            }
            let still_in = |who: &Candidate| {
                if who.opted_out_at.is_some() {
                    return Err(Error::conflict("They asked us to stop. That is final unless they write to us again and the owner reopens the case."));
                }
                Ok(())
            };
            let (who, confirmed) = c.read(|db| {
                let who = get(db, &i.id)?;
                still_in(&who)?;
                let confirmed = service_email::for_candidate(db, &ws, &i.id)?;
                if confirmed.as_ref().is_some_and(|confirmed| !confirmed.matches_email(who.email.as_deref())) {
                    return Err(service_email::check_file());
                }
                Ok((who, confirmed))
            })?;
            let proof = heard::require_for(&c, &who, &i.words, i.heard.as_ref()).await?;
            if let (Some(confirmed), Some(proof)) = (&confirmed, &proof)
                && proof.email.as_ref() != Some(&confirmed.address)
            {
                return Err(service_email::check_file());
            }
            if heard::is_helper(&c.actor.to_string()) && !evidence::means_yes(&i.words) {
                return Err(Error::conflict("Their message is not a clear yes.")
                    .recovery("Ask them to answer yes if they agree, or ask the owner to record it."));
            }
            let same_contact = |db: &Connection| {
                let current = get(db, &i.id)?;
                still_in(&current)?;
                if current.email != who.email || current.phone != who.phone
                    || service_email::for_candidate(db, &ws, &i.id)? != confirmed
                {
                    return Err(service_email::check_file());
                }
                Ok(())
            };
            c.read(same_contact)?;
            let sys = c.clone().with_actor(chausar_kernel::Actor::system("careers"));
            // The desk's email notice only covers the verified service address.
            let phone = if confirmed.is_none() { &who.phone } else { &None };
            let at = [(phone, "whatsapp"), (&who.email, "email")].into_iter().filter(|a| a.0.is_some());
            for (address, channel) in at {
                need(&sys, "consent.record", "Recording consent", json!({
                    "address": address, "about": {"type": "candidate", "id": i.id}, "purpose": "service", "channel": channel, "granted": true,
                    "evidence": {"source": i.channel.as_deref().unwrap_or("recorded by hand"), "text": format!("{}\n\nThey answered: {}", i.notice.trim(), i.words.trim()), "version": i.notice_version, "given_by": "person", "at": c.k.now()}
                })).await?;
            }
            c.write(|tx| {
                same_contact(tx)?;
                evidence::keep(tx, &ws, &i.id, evidence::StatementKind::Chat, None, &i.words, tx.now, proof.as_ref())?;
                stages::opted_in(tx, &ws, &i.id, tx.now)?;
                get(tx, &i.id)
            })
        },
    );
    s.ops.add(
        Op::write("careers.candidate_opt_out", "Stop everything because a candidate asked to").describe("Use for STOP or any clear request to end contact. Cancels everything queued, blocks their number and closes the case. Final."),
        |c: Ctx, i: Reason| async move {
            access::check(&c, &i.id, "careers.candidate_opt_out")?;
            let ws = c.workspace()?.to_string();
            c.write(|tx| {
                stages::opt_out(tx, &ws, &i.id, &i.why)?;
                get(tx, &i.id)
            })
        },
    );
    s.ops.add(
        Op::write("careers.candidate_pause", "Pause a candidate").describe("Stops timers, reminders and anything queued at once, and tells the owner. Carrying on needs a later message from the candidate."),
        |c: Ctx, i: Reason| async move {
            access::check(&c, &i.id, "careers.candidate_pause")?;
            let ws = c.workspace()?.to_string();
            c.write(|tx| {
                stages::pause(tx, &ws, &i.id, &i.why)?;
                get(tx, &i.id)
            })
        },
    );
    s.ops.add(
        Op::write("careers.candidate_resume", "Carry on with a paused candidate")
            .describe("Needs the message, sent after the pause, where the candidate asked to carry on."),
        |c: Ctx, i: Resume| async move {
            access::check(&c, &i.id, "careers.candidate_resume")?;
            let ws = c.workspace()?.to_string();
            c.write(|tx| {
                let said = evidence::own_words(tx, &i.id, &i.statement_id, &i.quote)?;
                let since: Ms =
                    tx.query_row("SELECT since FROM careers_clocks WHERE id=?", [&i.id], |r| r.get(0))?;
                if said.at <= since {
                    return Err(Error::conflict("That message is from before the pause.")
                        .recovery("Wait until the candidate writes that they want to carry on."));
                }
                let candidate = get(tx, &i.id)?;
                if !said.sure
                    || !matches!(
                        said.kind,
                        evidence::StatementKind::Chat
                            | evidence::StatementKind::Email
                            | evidence::StatementKind::Call
                            | evidence::StatementKind::Page
                    )
                    || said.at > tx.now
                    || candidate.stage == Stage::Closed
                    || candidate.opted_out_at.is_some()
                    || !RESUME_REQUEST.is_match(&text::squash(&said.text))
                {
                    return Err(Error::new(
                        Code::NotAllowedNow,
                        "Wait until the candidate writes that they want to carry on.",
                    ));
                }
                stages::resume(tx, &ws, &i.id, &format!("They said \"{}\"", text::clip(&said.text, 120)))?;
                get(tx, &i.id)
            })
        },
    );
    s.ops.add(
        Op::write("careers.candidate_close", "End the service for a candidate"),
        |c: Ctx, i: Reason| async move {
            access::check(&c, &i.id, "careers.candidate_close")?;
            let ws = c.workspace()?.to_string();
            let (candidate, sequences) = c.write(|tx| {
                let sequences = stages::close_with_desk_mail(tx, &ws, &i.id, &i.why)?;
                Ok((get(tx, &i.id)?, sequences))
            })?;
            // Clear the way for the closing workflow's last letter. The queued stops also
            // cover a shutdown or failure between closing and these calls.
            let desk = c.k.ctx(chausar_kernel::Actor::system("careers"), Some(&ws));
            for id in sequences {
                if let Err(e) = desk.call("outreach.stop", json!({"id": id})).await {
                    tracing::warn!(error = ?e, "Could not stop desk mail immediately");
                }
            }
            Ok(candidate)
        },
    );
    s.ops.add(
        Op::write("careers.candidate_reopen", "Start again with a closed candidate").describe("Goes back to finding roles when their agreement still stands, otherwise to the invitation.").ui_only().for_team(),
        |c: Ctx, i: Reason| async move {
            let ws = c.workspace()?.to_string();
            c.write(|tx| {
                let x = get_in(tx, &ws, &i.id)?;
                if x.name == "Erased" {
                    return Err(Error::conflict("This person's record was erased, so it cannot be reopened."));
                }
                let keep = x.consent_at.is_some() && x.opted_out_at.is_none() && x.profile_confirmed_at.is_some();
                // A link made after an offer can answer only the proof question.
                crate::page::revoke_live(tx, &i.id, "reopened")?;
                flags::withdraw_questions(tx, &i.id, "offer_proof", "reopened")?;
                stages::enter(tx, &ws, &i.id, if keep { StageEvent::Reopen } else { StageEvent::Restart }, &i.why)?;
                tx.execute("UPDATE careers_candidates SET close_reason=NULL, last_activity_at=?, opted_out_at=NULL WHERE workspace_id=? AND id=?", params![tx.now, ws, i.id])?;
                get_in(tx, &ws, &i.id)
            })
        },
    );
    s.ops.add(
        Op::write("careers.candidate_waiting", "Say who a candidate's next step is waiting on"),
        |c: Ctx, i: Waiting| async move {
            access::check(&c, &i.id, "careers.candidate_waiting")?;
            let ws = c.workspace()?.to_string();
            c.write(|tx| {
                tx.execute(
                    "UPDATE careers_candidates SET waiting_on=?, waiting_for=? WHERE id=?",
                    params![enum_str(&i.on)?, i.what, i.id],
                )?;
                crate::db::changed(tx, &ws, "careers_candidates", &i.id, "waiting")?;
                get(tx, &i.id)
            })
        },
    );
    s.ops.add(
        Op::write("careers.candidate_approvals", "Choose how a candidate approves emails").ui_only().owner_only(),
        |c: Ctx, i: Approval| async move {
            let ws = c.workspace()?;
            c.write(|tx| {
                editable(tx, ws, &i.id)?;
                tx.execute(
                    "UPDATE careers_candidates SET approval_level=?, updated_at=? WHERE workspace_id=? AND id=?",
                    params![enum_str(&i.level)?, tx.now, ws, i.id],
                )?;
                crate::db::changed(tx, ws, "careers_candidates", &i.id, "updated")?;
                get_in(tx, ws, &i.id)
            })
        },
    );
    s.ops.add(
        Op::write("careers.question_answer", "Record a candidate's answer to a question"),
        |c: Ctx, i: Answer| async move {
            let q = c
                .read(|db| {
                    opt(
                        db,
                        "SELECT q.* FROM careers_questions q
                        JOIN careers_candidates c ON c.id=q.candidate_id AND c.workspace_id=q.workspace_id
                        WHERE q.workspace_id=? AND q.id=?",
                        [c.workspace()?, &i.id],
                        flags::question_row,
                    )
                })?
                .ok_or_else(|| Error::not_found("question", &i.id))?;
            access::check(&c, &q.candidate_id, "careers.question_answer")?;
            let ws = c.workspace()?.to_string();
            let reply = evidence::ProfileReply::recorded(
                &c,
                &q.candidate_id,
                &i.answer,
                i.heard.as_ref(),
                q.kind == "profile",
            )
            .await?;
            c.write(|tx| answered(tx, &ws, &q, &i.answer, None, reply))
        },
    );
    s.ops.add(
        Op::new(Effect::Delete, "careers.candidate_erase", "Erase a candidate's personal data")
            .describe("Clears them from every part of Chausar, with the files they gave and the ones made for them. Says what is kept and why. Cannot be undone.")
            .facts(|v| Facts { object_id: v["id"].as_str().map(Into::into), summary: Some("Erase a candidate's personal data for good".into()), ..Default::default() })
            .ready(|c, _| async move { crate::forget::require_desk_notice(&c) }),
        |c: Ctx, i: Reason| async move {
            crate::forget::require_desk_notice(&c)?;
            access::check(&c, &i.id, "careers.candidate_erase")?;
            crate::forget::everywhere(&c, &i.id, &i.why)
        },
    );
}
