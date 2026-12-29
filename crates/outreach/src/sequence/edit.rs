//! What people and agents do to a sequence. Agents may write and stop; only a person approves,
//! resumes, or says what became of a message we lost track of.

use super::store::{self, ApprovalMode, Seq, Step, fingerprint, whole_fingerprint};
use super::{
    Ended, SequenceEvent, SequenceMachine, SequenceState, StepEvent, StepMachine, StepState, authority, plan,
    release,
};
use crate::address::{Address, Family, family};
use crate::outside::Account;
use crate::preflight::{self, Asked, Block, BlockKind, PreflightInput, Verdict};
use crate::{From, settings};
use chausar_kernel::rusqlite::params;
use chausar_kernel::{Actor, Code, Ctx, DAY, Error, Facts, HOUR, Kernel, Ms, Result, Tx, new_id};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct StepInput {
    /// Days after the message before it.
    #[serde(default)]
    pub after_days: Option<u32>,
    /// Or working days after it.
    #[serde(default)]
    pub working_days: Option<u32>,
    /// Or hours after it (1 to 8760).
    #[serde(default)]
    pub after_hours: Option<u32>,
    /// Or an exact moment, such as two hours before an appointment. Inside quiet hours it goes
    /// earlier, never later; if its time has passed it is left out, not sent late. Give only one of
    /// after_days, working_days, after_hours and at.
    #[serde(default)]
    pub at: Option<Ms>,
    /// A WhatsApp template to send instead of free text: for a conversation that has been quiet for
    /// a day. Its name, language and values are part of what is approved. Written by code, never
    /// by a model after the yes.
    #[serde(default)]
    pub template: Option<super::store::Template>,
    /// The rule that gives the time, in words, shown where it is approved.
    #[serde(default)]
    pub timing: Option<String>,
    /// It goes only while every one of these still holds: `{id, field, is}` for a record of this
    /// workspace, `is` being the value it holds now. Code looks again just before it leaves. If
    /// anything differs, or the record is gone or archived, it is left out and the owner sees why.
    /// Part of what is approved, so changing it asks again.
    #[serde(default)]
    pub only_while: Vec<crate::condition::Condition>,
    /// Files from this workspace to send with it (ids from Files). Each is shown when the message
    /// is approved, by name, type, size and where to open it, and the yes is for those exact bytes:
    /// a file swapped, changed, moved or taken away afterwards takes the yes back. Email only.
    #[serde(default)]
    pub files: Vec<String>,
    /// The files above as they are, read by code before anything is written.
    #[serde(skip)]
    #[schemars(skip)]
    pub attached: Vec<chausar_connect::attach::Attached>,
    #[serde(default)]
    pub subject: Option<String>,
    /// What is said. With a `template` it is the template's own words with its values filled in,
    /// worked out by Chausar: leave it out, or write exactly that.
    #[serde(default)]
    pub text: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct OutreachApprove {
    pub id: String,
    /// The message, by id or number. Leave out to approve everything still to go.
    #[serde(default)]
    pub step: Option<String>,
    /// From `outreach.get`: proves which text, recipient and sender were read.
    pub fingerprint: String,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct OutreachRevise {
    pub id: String,
    /// The message to change, by id or number. Leave out to add one at the end.
    #[serde(default)]
    pub step: Option<String>,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub subject: Option<String>,
    #[serde(default)]
    pub after_days: Option<u32>,
    #[serde(default)]
    pub working_days: Option<u32>,
    #[serde(default)]
    pub after_hours: Option<u32>,
    #[serde(default)]
    pub at: Option<Ms>,
    #[serde(default)]
    pub template: Option<super::store::Template>,
    #[serde(default)]
    pub timing: Option<String>,
    /// Replaces what the message depends on. An empty list takes the condition away, which asks for a new yes.
    #[serde(default)]
    pub only_while: Option<Vec<crate::condition::Condition>>,
    /// Replaces the files that go with the message (ids from Files). An empty list takes them away,
    /// which asks for a new yes.
    #[serde(default)]
    pub files: Option<Vec<String>>,
    /// The files above as they are, read by code before anything is written.
    #[serde(skip)]
    #[schemars(skip)]
    pub attached: Option<Vec<chausar_connect::attach::Attached>>,
    /// Replaces the facts the messages rely on.
    #[serde(default)]
    pub evidence: Option<Vec<String>>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "SequenceStepRef")]
pub struct OneStep {
    pub id: String,
    /// By id or number. Leave out for the next one.
    #[serde(default)]
    pub step: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "SequenceReason")]
pub struct WithReason {
    pub id: String,
    #[serde(default)]
    pub reason: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct OutreachSettle {
    pub id: String,
    /// By id or number.
    pub step: String,
    /// Whether it was sent, as seen in the sent folder or confirmed by them.
    pub sent: bool,
}

pub(crate) const MAX_STEPS: usize = 20;

/// Set times an hour apart at least, in order: a time written by somebody else cannot make
/// everything go at once. The same for a new sequence and for every change to one.
pub(crate) fn check_times(times: impl IntoIterator<Item = Ms>) -> Result<()> {
    let mut last: Option<Ms> = None;
    for t in times {
        if last.is_some_and(|p| t < p + HOUR) {
            return Err(Error::invalid(
                "Messages for set times have to be at least an hour apart, in order.",
            ));
        }
        last = Some(t);
    }
    Ok(())
}

pub(crate) fn check_step(first: bool, s: &StepInput, email: bool) -> Result<()> {
    let no = |m: &str| Err(Error::invalid(m));
    if s.text.trim().is_empty() {
        return no(if s.template.is_some() {
            "Chausar does not know what that template says, so it cannot show it for approval."
        } else {
            "Every message needs some text."
        });
    }
    if s.text.len() > 50_000 {
        return no("That message is too long to send.");
    }
    if s.subject.as_ref().is_some_and(|x| x.contains(['\r', '\n']) || x.chars().count() > 200) {
        return no("A subject is one line of up to 200 characters.");
    }
    if first && email && s.subject.as_ref().is_none_or(|x| x.trim().is_empty()) {
        return no("Give the first email a subject.");
    }
    if let Some(t) = &s.template {
        if email {
            return no("A template is for WhatsApp, not email.");
        }
        let one_line =
            |x: &str| !x.trim().is_empty() && !x.contains(['\r', '\n']) && x.chars().count() <= 512;
        if !one_line(&t.name)
            || !one_line(&t.language)
            || t.params.len() > 20
            || t.params.iter().any(|p| !one_line(p))
        {
            return no(
                "A template needs a name, a language, and up to 20 values that are one line each and not empty.",
            );
        }
    }
    if s.timing.as_ref().is_some_and(|x| x.contains(['\r', '\n']) || x.chars().count() > 200) {
        return no("Say in one line, up to 200 characters, what gives the time.");
    }
    let timers = [s.after_days.is_some(), s.working_days.is_some(), s.after_hours.is_some(), s.at.is_some()];
    if timers.iter().filter(|x| **x).count() > 1 {
        return no("Give one way to say when: days, working days, hours, or an exact moment.");
    }
    if s.after_hours.is_some_and(|h| h == 0 || h > 8760) {
        return no("Leave at least an hour between messages, and at most a year.");
    }
    if s.at.is_some_and(|t| t <= 0) {
        return no("Give the moment as a time, not as zero.");
    }
    match (s.after_days, s.working_days) {
        (None, None) if !first && s.after_hours.is_none() && s.at.is_none() => {
            no("Say how many days to wait before each later message.")
        }
        (Some(0), _) | (_, Some(0)) if !first => no("Leave at least a day between messages."),
        (Some(n), _) | (_, Some(n)) if n > 365 => no("Wait at most a year between messages."),
        _ => Ok(()),
    }
}

/// What the permission rules look at, for the next message to be approved. The recipient and the
/// account are the same for all of them.
pub async fn facts(c: &Ctx, ws: &str, i: &OutreachApprove) -> Result<Facts> {
    let (m, files) = c.read(|db| {
        let s = store::get_in(db, ws, &i.id)?;
        let steps = store::steps(db, &s.id)?;
        let st = match &i.step {
            Some(w) => Some(store::pick(&steps, w)?),
            None => store::next(&steps),
        };
        // Every message this yes covers, with the files it carries.
        let covered: Vec<&Step> = match &i.step {
            Some(w) => vec![store::pick(&steps, w)?],
            None => steps.iter().filter(|x| x.state == StepState::Draft).collect(),
        };
        let files: Vec<(String, Vec<chausar_connect::attach::Attached>)> = covered
            .iter()
            .filter(|x| !x.files.is_empty())
            .map(|x| (s.channel.clone(), x.files.clone()))
            .collect();
        Ok((st.map(|st| authority::message(&s, st)), files))
    })?;
    // The files are the files that were attached: if one was swapped, changed, moved or taken away,
    // nothing is approved, and the refusal says which and what changed.
    for (channel, then) in files {
        chausar_connect::attach::fresh(c, &channel, &then).await?;
    }
    match m {
        Some(m) => authority::facts(c, &m).await,
        None => Ok(Facts::default()),
    }
}

/// For an agent that changes or leaves out a message: which one is meant, as it is now. If that has
/// changed by the time the owner says yes, the yes was for something else. Nobody is written to, so
/// no recipient is named.
pub fn about_step(c: &Ctx, v: &serde_json::Value, what: &str) -> Facts {
    let look = || -> Result<Facts> {
        let ws = c.workspace()?.to_string();
        let i = OneStep {
            id: v["id"].as_str().unwrap_or_default().into(),
            step: v["step"].as_str().map(Into::into),
        };
        c.read(|db| {
            let s = store::get_in(db, &ws, &i.id)?;
            let steps = store::steps(db, &s.id)?;
            let st = match &i.step {
                Some(w) => Some(store::pick(&steps, w)?),
                None => store::next(&steps),
            };
            let who = s.name.as_deref().unwrap_or(&s.address);
            Ok(Facts {
                object_id: s.about.as_ref().map(|a| a.id.clone()),
                content: Some(match st {
                    Some(st) => format!("{}:{}", st.id, fingerprint(&s, st, None)),
                    None => whole_fingerprint(&s, &steps, None),
                }),
                summary: Some(format!("{what} to {who}")),
                ..Default::default()
            })
        })
    };
    look().unwrap_or_else(|_| Facts { summary: Some(format!("{what} in a sequence")), ..Default::default() })
}

/// How one of a sequence's messages fares right now.
pub fn judge(
    c: &chausar_kernel::rusqlite::Connection,
    s: &Seq,
    st: &Step,
    accounts: &[Account],
    now: Ms,
    approved: bool,
) -> Result<Verdict> {
    let m = as_message(s, st);
    let who = Address::parse(&s.address, Some(&s.channel));
    let mine = store::InFlight {
        sequence: s.id.clone(),
        step: st.id.clone(),
        must_match: store::checks_draft(s),
        send_key: st.send_key(),
        exact: s.address.clone(),
        connection_id: s.connection_id.clone(),
        purpose: s.purpose.clone(),
        about: s.about.clone(),
        evidence: s.evidence.clone(),
        timezone: s.timezone.clone(),
        timed: st.at.is_some() || st.after_hours.is_some(),
        only_while: st.only_while.clone(),
    };
    let mut w = preflight::load(
        c,
        &s.workspace_id,
        now,
        &Asked { message: &m, who: &who, accounts, step: Some(&mine), basis_found: true, reserved: &[] },
    )?;
    w.approved = approved;
    // The mailbox may have been made another client's since this was checked.
    if w.sender_problem.is_none()
        && let Some(a) = accounts.iter().find(|a| a.id == s.connection_id)
        && let Some(words) = crate::outside::belongs_now(a, s.client.as_ref(), s.about.as_ref())
    {
        w.sender_problem = Some(("sender_client", words));
    }
    Ok(preflight::check(&m, &who, &w))
}
pub fn as_message(s: &Seq, st: &Step) -> PreflightInput {
    PreflightInput {
        channel: s.channel.clone(),
        to: s.address.clone(),
        copies: vec![],
        from: Some(crate::Sender::account(&s.connection_id)),
        basis: s.basis.as_ref().map(|b| b.record.clone()),
        subject: st.subject.clone(),
        text: st.text.clone(),
        purpose: Some(s.purpose.clone()),
        about: s.about.clone(),
        reply_to_thread: s.thread_id.clone(),
        send_key: None,
        evidence: s.evidence.clone(),
        timezone: s.timezone.clone(),
    }
}
pub(crate) fn refusal(blocks: &[Block]) -> Error {
    let words: Vec<&str> = blocks.iter().map(|b| b.message.as_str()).collect();
    Error::new(Code::Denied, words.join(" "))
        .recovery(
            "Change the message, or leave this person alone. Do not look for another way to reach them.",
        )
        .data(json!({ "blocks": blocks }))
}

fn files_col(all: &[chausar_connect::attach::Attached]) -> Result<Option<String>> {
    Ok(if all.is_empty() { None } else { Some(serde_json::to_string(all)?) })
}
fn only_while_col(all: &[crate::condition::Condition]) -> Result<Option<String>> {
    Ok(if all.is_empty() { None } else { Some(serde_json::to_string(all)?) })
}

pub(crate) fn add_step(tx: &Tx, ws: &str, seq: &str, n: u32, s: &StepInput) -> Result<()> {
    crate::condition::check_write(tx, ws, &s.only_while)?;
    tx.execute(
        "INSERT INTO outreach_steps(id,workspace_id,sequence_id,n,state,subject,text,after_days,working_days,after_hours,at_ms,template,timing,only_while,files,attempt,tries,created_at,updated_at,revised_at) VALUES(?1,?2,?3,?4,'draft',?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,0,0,?15,?15,?15)",
        params![
            new_id("stp"), ws, seq, n, s.subject.as_deref().map(str::trim).filter(|x| !x.is_empty()), s.text, s.after_days, s.working_days,
            s.after_hours, s.at, s.template.as_ref().map(serde_json::to_string).transpose()?, s.timing.as_deref().map(str::trim).filter(|x| !x.is_empty()),
            only_while_col(&s.only_while)?, files_col(&s.attached)?, tx.now
        ],
    )?;
    Ok(())
}

fn open(s: &Seq) -> Result<()> {
    if super::is_live(s.state) {
        return Ok(());
    }
    Err(Error::new(Code::NotAllowedNow, "This sequence has ended.")
        .recovery("Start a new one if there is something new to say."))
}

/// Withdraw approvals: from one step, or from everything still to go.
pub fn void(tx: &Tx, s: &Seq, only: Option<&str>, why: &str) -> Result<u32> {
    let mut n = 0;
    for st in store::steps(tx, &s.id)?
        .iter()
        .filter(|st| st.state == StepState::Approved && only.is_none_or(|o| o == st.id))
    {
        tx.advance::<StepMachine>(&st.id, StepEvent::Void, Some(why))?;
        tx.execute("UPDATE outreach_steps SET approved_fingerprint=NULL, approved_by=NULL, approved_as=NULL, approved_at=NULL, approved_until=NULL WHERE id=?", [&st.id])?;
        n += 1;
    }
    Ok(n)
}

/// `accounts` are the ones connected right now, so a changed account is never approved unseen.
/// The caller has made sure that a person is asking.
pub fn approve(
    k: &Kernel,
    tx: &Tx,
    ws: &str,
    i: &OutreachApprove,
    accounts: &[Account],
    by: &Actor,
    facts: &Facts,
) -> Result<()> {
    let s = store::get_in(tx, ws, &i.id)?;
    open(&s)?;
    authority::allowed(tx, &s, facts)?;
    let steps = store::steps(tx, &s.id)?;
    let from = crate::outside::choose(
        accounts,
        &s.channel,
        Some(&From { connection_id: s.connection_id.clone() }),
        true,
    )?;
    let sender = Some(from.label.as_str());
    let changed = || {
        Error::conflict("This changed after you read it, so it was not approved.")
            .recovery("Read it again and approve what it says now.")
    };
    let chosen: Vec<&Step> = match &i.step {
        Some(which) => {
            let st = store::pick(&steps, which)?;
            if st.state != StepState::Draft {
                return Err(Error::new(Code::NotAllowedNow, "This message is not waiting for approval."));
            }
            if fingerprint(&s, st, sender) != i.fingerprint {
                return Err(changed());
            }
            vec![st]
        }
        None => {
            if s.approval == ApprovalMode::Each {
                return Err(Error::invalid("This sequence is approved one message at a time.")
                    .recovery("Say which message you are approving."));
            }
            if whole_fingerprint(&s, &steps, sender) != i.fingerprint {
                return Err(changed());
            }
            steps.iter().filter(|st| st.state == StepState::Draft).collect()
        }
    };
    if chosen.is_empty() {
        return Err(Error::new(Code::NotAllowedNow, "There is nothing left to approve."));
    }
    let set = settings::load(tx, ws)?;
    let due = plan::projected(tx, &s, &steps, tx.now)?;
    for st in chosen {
        let v = judge(tx, &s, st, accounts, tx.now, true)?;
        let wrong: Vec<Block> =
            v.blocks.into_iter().filter(|b| matches!(b.kind, BlockKind::Person | BlockKind::Text)).collect();
        if !wrong.is_empty() {
            return Err(refusal(&wrong));
        }
        // The owner's yes does not stand in for somebody else's.
        if let Some(why) = release::withheld(k, tx, &s, st, sender)? {
            return Err(release::refused(&why));
        }
        let due = due[st.n as usize - 1].unwrap_or(tx.now).max(tx.now);
        let each = due + i64::from(set.approval_hours) * HOUR;
        let until = if i.step.is_some() {
            each
        } else {
            each.max(tx.now + i64::from(set.sequence_approval_days) * DAY)
        };
        // A yes for a set time does not outlast it.
        let until = match st.at {
            Some(at) => until.min(at + crate::calendar::GRACE),
            None => until,
        };
        tx.advance::<StepMachine>(&st.id, StepEvent::Approve, None)?;
        tx.execute(
            "UPDATE outreach_steps SET approved_fingerprint=?, approved_by=?, approved_as=?, approved_via=?, approved_at=?, approved_until=?, problem=NULL, tries=0 WHERE id=?",
            params![fingerprint(&s, st, sender), by.to_string(), serde_json::to_string(by)?, if i.step.is_some() { "message" } else { "sequence" }, tx.now, until, st.id],
        )?;
    }
    tx.execute("UPDATE outreach_sequences SET sender=? WHERE id=?", params![sender, s.id])?;
    super::refresh(tx, &s.id, None)
}

pub fn undo(tx: &Tx, ws: &str, i: &OneStep) -> Result<()> {
    let s = store::get_in(tx, ws, &i.id)?;
    open(&s)?;
    let steps = store::steps(tx, &s.id)?;
    let one = i.step.as_deref().map(|w| store::pick(&steps, w)).transpose()?;
    if void(tx, &s, one.map(|st| st.id.as_str()), "approval taken back")? == 0 {
        return Err(Error::new(
            Code::NotAllowedNow,
            "There is no approval to take back. The message may already have left.",
        ));
    }
    super::refresh(tx, &s.id, None)
}

pub fn revise(k: &Kernel, tx: &Tx, ws: &str, i: &OutreachRevise, hands: &[String]) -> Result<()> {
    let s = store::get_in(tx, ws, &i.id)?;
    open(&s)?;
    authority::wrote(tx, &s.id, hands)?;
    let steps = store::steps(tx, &s.id)?;
    let email = family(&s.channel) == Family::Email;
    let mut touched: Option<String> = None;
    match &i.step {
        Some(which) => {
            let st = store::pick(&steps, which)?;
            if !matches!(st.state, StepState::Draft | StepState::Approved) {
                return Err(Error::new(
                    Code::NotAllowedNow,
                    "Only messages that have not left can be changed.",
                ));
            }
            let gap = i.after_days.is_some()
                || i.working_days.is_some()
                || i.after_hours.is_some()
                || i.at.is_some();
            let new = StepInput {
                after_days: if gap { i.after_days } else { st.after_days },
                working_days: if gap { i.working_days } else { st.working_days },
                after_hours: if gap { i.after_hours } else { st.after_hours },
                at: if gap { i.at } else { st.at },
                template: i.template.clone().or_else(|| st.template.clone()),
                timing: i.timing.clone().or_else(|| st.timing.clone()),
                only_while: i.only_while.clone().unwrap_or_else(|| st.only_while.clone()),
                files: vec![],
                attached: i.attached.clone().unwrap_or_else(|| st.files.clone()),
                subject: i.subject.clone().or_else(|| st.subject.clone()),
                text: i.text.clone().unwrap_or_else(|| st.text.clone()),
            };
            check_step(st.n == 1, &new, email)?;
            if i.only_while.is_some() {
                crate::condition::check_write(tx, ws, &new.only_while)?;
            }
            tx.execute(
                "UPDATE outreach_steps SET subject=?, text=?, after_days=?, working_days=?, after_hours=?, at_ms=?, template=?, timing=?, only_while=?, files=?, problem=NULL, updated_at=? WHERE id=?",
                params![
                    new.subject.as_deref().map(str::trim).filter(|x| !x.is_empty()), new.text, new.after_days, new.working_days,
                    new.after_hours, new.at, new.template.as_ref().map(serde_json::to_string).transpose()?,
                    new.timing.as_deref().map(str::trim).filter(|x| !x.is_empty()), only_while_col(&new.only_while)?, files_col(&new.attached)?, tx.now, st.id
                ],
            )?;
            touched = Some(st.id.clone());
        }
        None if i.text.is_some() => {
            if steps.len() >= MAX_STEPS {
                return Err(Error::invalid(format!("A sequence has at most {MAX_STEPS} messages.")));
            }
            let new = StepInput {
                after_days: i.after_days,
                working_days: i.working_days,
                after_hours: i.after_hours,
                at: i.at,
                template: i.template.clone(),
                timing: i.timing.clone(),
                only_while: i.only_while.clone().unwrap_or_default(),
                files: vec![],
                attached: i.attached.clone().unwrap_or_default(),
                subject: i.subject.clone(),
                text: i.text.clone().unwrap_or_default(),
            };
            check_step(false, &new, email)?;
            add_step(tx, ws, &s.id, steps.len() as u32 + 1, &new)?;
        }
        None if i.evidence.is_none() => return Err(Error::invalid("Say what to change.")),
        None => {}
    }
    // Whatever was changed, the times still keep their distance.
    check_times(
        store::steps(tx, &s.id)?
            .iter()
            .filter(|x| !matches!(x.state, StepState::Skipped | StepState::Cancelled))
            .filter_map(|x| x.at),
    )?;
    if let Some(e) = &i.evidence {
        tx.execute(
            "UPDATE outreach_sequences SET evidence=? WHERE id=?",
            params![serde_json::to_string(e)?, s.id],
        )?;
    }
    // Approved as a whole, so changed as a whole. One by one, only the changed message is affected.
    let only = if s.approval == ApprovalMode::Each { touched.as_deref() } else { None };
    if store::versioned(&s) && (s.approval == ApprovalMode::Sequence || touched.is_some()) {
        tx.execute(
            "UPDATE outreach_steps SET revision=revision+1, revised_at=?1 WHERE sequence_id=?2 AND state IN ('draft','approved') AND (?3 IS NULL OR id=?3)",
            params![tx.now, s.id, only],
        )?;
    }
    // Only what was written now: files on another message are taken off one message at a time.
    if i.step.is_some() || i.text.is_some() {
        let last = steps.len() as u32 + 1;
        release::possible(k, tx, &s, |st| match &touched {
            Some(id) => &st.id == id,
            None => st.n == last,
        })?;
    }
    if s.approval == ApprovalMode::Sequence || touched.is_some() {
        void(tx, &s, only, "the text changed")?;
    }
    super::refresh(tx, &s.id, None)
}

pub fn skip(tx: &Tx, ws: &str, i: &OneStep, by_person: bool) -> Result<()> {
    let s = store::get_in(tx, ws, &i.id)?;
    open(&s)?;
    let steps = store::steps(tx, &s.id)?;
    let st = match &i.step {
        Some(w) => store::pick(&steps, w)?,
        None => store::next(&steps)
            .ok_or_else(|| Error::new(Code::NotAllowedNow, "There is nothing left to leave out."))?,
    };
    tx.advance::<StepMachine>(&st.id, StepEvent::Skip, None)?;
    if !by_person {
        // The person approved a set of messages that made sense together.
        void(tx, &s, None, "a message was left out")?;
    }
    super::refresh(tx, &s.id, None)
}

pub fn stop(tx: &Tx, ws: &str, i: &WithReason) -> Result<()> {
    let s = store::get_in(tx, ws, &i.id)?;
    super::end(
        tx,
        &s.id,
        Ended::ByHand,
        i.reason.as_deref().map(str::trim).filter(|r| !r.is_empty()).unwrap_or("Stopped by hand."),
    )
}
pub fn pause(tx: &Tx, ws: &str, i: &WithReason) -> Result<()> {
    let s = store::get_in(tx, ws, &i.id)?;
    if s.state == SequenceState::Paused {
        return Ok(());
    }
    tx.advance::<SequenceMachine>(&s.id, SequenceEvent::Pause, i.reason.as_deref())?;
    tx.execute("UPDATE outreach_sequences SET reason=? WHERE id=?", params![i.reason, s.id])?;
    plan::unplan(tx, &s)?;
    super::announce(tx, &s, "paused", None, i.reason.as_deref())?;
    super::touch(tx, &s)
}
pub fn resume(tx: &Tx, ws: &str, id: &str) -> Result<()> {
    let s = store::get_in(tx, ws, id)?;
    match s.state {
        SequenceState::Paused => {
            tx.advance::<SequenceMachine>(&s.id, SequenceEvent::Resume, None)?;
        }
        // Looked at and fine as it is: forget the problem and try again.
        SequenceState::Attention => {
            tx.execute("UPDATE outreach_steps SET problem=NULL, tries=0 WHERE sequence_id=? AND state IN ('draft','approved')", [&s.id])?;
        }
        _ => return Err(Error::new(Code::NotAllowedNow, "This sequence is not paused.")),
    }
    tx.execute("UPDATE outreach_sequences SET reason=NULL WHERE id=?", [&s.id])?;
    super::refresh(tx, &s.id, None)
}

/// What became of a message we lost track of. `who` found out: a person, or the sent folder.
pub fn settle(tx: &Tx, s: &Seq, st: &Step, sent: bool, why: &str) -> Result<()> {
    if st.state != StepState::Uncertain {
        return Err(Error::new(Code::NotAllowedNow, "We already know what happened to this message."));
    }
    if sent {
        tx.advance::<StepMachine>(&st.id, StepEvent::FoundSent, Some(why))?;
        tx.execute("UPDATE outreach_steps SET sent_at=sending_at, problem=NULL WHERE id=?", [&st.id])?;
        super::announce(tx, s, "sent", Some(st), None)?;
    } else {
        tx.advance::<StepMachine>(&st.id, StepEvent::FoundNotSent, Some(why))?;
        // A new attempt is a new message with its own approval.
        super::uncount(tx, s, st)?;
        tx.execute(
            "UPDATE outreach_steps SET attempt=attempt+1, tries=0, sending_at=NULL, message_id=NULL, receipt_id=NULL, rfc_message_id=NULL, problem=NULL, approved_fingerprint=NULL, approved_by=NULL, approved_as=NULL, approved_at=NULL, approved_until=NULL WHERE id=?",
            [&st.id],
        )?;
    }
    super::refresh(tx, &s.id, None)
}
