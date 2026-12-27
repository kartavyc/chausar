//! Sequences and steps as rows, and as people see them.

use super::{Ended, SequenceState, StepState};
use crate::preflight::Verdict;
use crate::suppression::Covers;
use crate::{About, From};
use chausar_connect::attach::Attached;
use chausar_kernel::rusqlite::{self, Connection, OptionalExtension, Row, params};
use chausar_kernel::{Actor, Error, Machine, Ms, Result, enum_col, json_col};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalMode {
    /// Approve every message by itself.
    #[default]
    Each,
    /// Approve all messages at once.
    Sequence,
}

#[derive(Debug, Clone)]
pub struct Seq {
    pub id: String,
    pub workspace_id: String,
    pub state: SequenceState,
    pub name: Option<String>,
    pub address: String,
    pub match_key: String,
    pub channel: String,
    pub connection_id: String,
    /// Who it goes out as, when last approved.
    pub sender: Option<String>,
    pub about: Option<About>,
    /// The client the sending account was checked against when this was made, if it was one's.
    pub client: Option<About>,
    pub first_key: String,
    pub purpose: String,
    pub unasked: bool,
    pub basis: Option<crate::Basis>,
    pub intents: Vec<Intent>,
    pub ended_by: Option<Ended>,
    pub approval: ApprovalMode,
    pub stop_on: Vec<String>,
    pub timezone: Option<String>,
    pub evidence: Vec<String>,
    pub origin: Option<String>,
    pub thread_id: Option<String>,
    pub reason: Option<String>,
    pub plan: i64,
    pub job_id: Option<String>,
    pub next_at: Option<Ms>,
    pub created_by: String,
    /// Agents that wrote or changed the words.
    pub authors: Vec<String>,
    pub created_at: Ms,
    pub updated_at: Ms,
}
/// A WhatsApp template: its name and language as the service approved it, and the values to fill in,
/// all written by code before anybody says yes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "StepTemplate")]
pub struct Template {
    pub name: String,
    pub language: String,
    #[serde(default)]
    pub params: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct Step {
    pub id: String,
    pub n: u32,
    pub state: StepState,
    pub subject: Option<String>,
    pub text: String,
    pub after_days: Option<u32>,
    pub working_days: Option<u32>,
    pub after_hours: Option<u32>,
    pub at: Option<Ms>,
    pub template: Option<Template>,
    /// In words, the rule that gives its time, such as "two hours before the appointment".
    pub timing: Option<String>,
    /// It goes only while every one of these still holds.
    pub only_while: Vec<crate::condition::Condition>,
    /// The files that go with it, as they were when they were attached.
    pub files: Vec<Attached>,
    pub approved_fingerprint: Option<String>,
    pub approved_by: Option<String>,
    /// The same person, to send it as.
    pub approved_as: Option<Actor>,
    pub approved_at: Option<Ms>,
    pub approved_until: Option<Ms>,
    /// Raised only when we know the last try did not leave.
    pub attempt: u32,
    pub tries: u32,
    pub sending_at: Option<Ms>,
    pub sent_at: Option<Ms>,
    pub message_id: Option<String>,
    pub receipt_id: Option<String>,
    pub problem: Option<String>,
    /// Goes up with every change to it.
    pub revision: u32,
    /// When it came to say what it says now.
    pub revised_at: Ms,
}
impl Step {
    /// Names this one real-world message for `inbox.send` and for the limits.
    pub fn send_key(&self) -> String {
        format!("outreach:{}:{}", self.id, self.attempt)
    }
}

fn load(r: &Row) -> rusqlite::Result<Seq> {
    let about = match (r.get::<_, Option<String>>("about_type")?, r.get::<_, Option<String>>("about_id")?) {
        (Some(kind), Some(id)) => Some(About { kind, id }),
        _ => None,
    };
    Ok(Seq {
        id: r.get("id")?,
        workspace_id: r.get("workspace_id")?,
        state: enum_col(r, "state")?,
        name: r.get("name")?,
        address: r.get("address")?,
        match_key: r.get("match_key")?,
        channel: r.get("channel")?,
        connection_id: r.get("connection_id")?,
        sender: r.get("sender")?,
        about,
        client: match (r.get::<_, Option<String>>("client_type")?, r.get::<_, Option<String>>("client_id")?) {
            (Some(kind), Some(id)) => Some(About { kind, id }),
            _ => None,
        },
        first_key: r.get("first_key")?,
        purpose: r.get("purpose")?,
        unasked: r.get("unasked")?,
        basis: r.get::<_, Option<String>>("basis")?.map(|_| json_col(r, "basis")).transpose()?,
        intents: json_col(r, "intents")?,
        ended_by: r.get::<_, Option<String>>("ended_by")?.map(|_| enum_col(r, "ended_by")).transpose()?,
        approval: enum_col(r, "approval")?,
        stop_on: json_col(r, "stop_on")?,
        timezone: r.get("timezone")?,
        evidence: json_col(r, "evidence")?,
        origin: r.get("origin")?,
        thread_id: r.get("thread_id")?,
        reason: r.get("reason")?,
        plan: r.get("plan")?,
        job_id: r.get("job_id")?,
        next_at: r.get("next_at")?,
        created_by: r.get("created_by")?,
        authors: json_col(r, "authors")?,
        created_at: r.get("created_at")?,
        updated_at: r.get("updated_at")?,
    })
}
fn load_step(r: &Row) -> rusqlite::Result<Step> {
    Ok(Step {
        id: r.get("id")?,
        n: r.get("n")?,
        state: enum_col(r, "state")?,
        subject: r.get("subject")?,
        text: r.get("text")?,
        after_days: r.get("after_days")?,
        working_days: r.get("working_days")?,
        after_hours: r.get("after_hours")?,
        at: r.get("at_ms")?,
        template: r.get::<_, Option<String>>("template")?.and_then(|t| serde_json::from_str(&t).ok()),
        timing: r.get("timing")?,
        only_while: r
            .get::<_, Option<String>>("only_while")?
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default(),
        files: r
            .get::<_, Option<String>>("files")?
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default(),
        approved_fingerprint: r.get("approved_fingerprint")?,
        approved_by: r.get("approved_by")?,
        approved_as: r.get::<_, Option<String>>("approved_as")?.and_then(|a| serde_json::from_str(&a).ok()),
        approved_at: r.get("approved_at")?,
        approved_until: r.get("approved_until")?,
        attempt: r.get("attempt")?,
        tries: r.get("tries")?,
        sending_at: r.get("sending_at")?,
        sent_at: r.get("sent_at")?,
        message_id: r.get("message_id")?,
        receipt_id: r.get("receipt_id")?,
        problem: r.get("problem")?,
        revision: r.get("revision")?,
        revised_at: r.get("revised_at")?,
    })
}
type Rows<T> = rusqlite::Result<Vec<T>>;

/// Nothing when the person it was for has been forgotten.
pub fn find(c: &Connection, id: &str) -> Result<Option<Seq>> {
    Ok(c.prepare_cached("SELECT * FROM outreach_sequences WHERE id=?")?.query_row([id], load).optional()?)
}
pub fn get(c: &Connection, id: &str) -> Result<Seq> {
    find(c, id)?.ok_or_else(|| Error::not_found("sequence", id))
}
/// The same, but only inside one workspace. Everything that takes an id from outside uses this.
pub fn get_in(c: &Connection, ws: &str, id: &str) -> Result<Seq> {
    get(c, id).ok().filter(|s| s.workspace_id == ws).ok_or_else(|| Error::not_found("sequence", id))
}
pub fn steps(c: &Connection, id: &str) -> Result<Vec<Step>> {
    let mut q = c.prepare_cached("SELECT * FROM outreach_steps WHERE sequence_id=? ORDER BY n")?;
    Ok(q.query_map([id], load_step)?.collect::<Rows<_>>()?)
}
/// The next message that has not left.
pub fn next(steps: &[Step]) -> Option<&Step> {
    steps.iter().find(|s| matches!(s.state, StepState::Draft | StepState::Approved))
}
/// By id, or by its number.
pub fn pick<'a>(steps: &'a [Step], which: &str) -> Result<&'a Step> {
    steps
        .iter()
        .find(|s| s.id == which || which.parse() == Ok(s.n))
        .ok_or_else(|| Error::not_found("message in this sequence", which))
}

const LIVE: &str = "state NOT IN ('replied','stopped','bounced')";
fn many(c: &Connection, filter: &str, p: impl rusqlite::Params) -> Result<Vec<Seq>> {
    let mut q = c.prepare_cached(&format!("SELECT * FROM outreach_sequences WHERE {filter}"))?;
    Ok(q.query_map(p, load)?.collect::<Rows<_>>()?)
}
pub fn live_to(c: &Connection, ws: &str, key: &str) -> Result<Vec<Seq>> {
    many(c, &format!("workspace_id=? AND match_key=? AND {LIVE} ORDER BY created_at, id"), params![ws, key])
}
pub fn live_covered(c: &Connection, ws: &str, covers: Covers, key: &str) -> Result<Vec<Seq>> {
    match covers {
        Covers::Address if crate::unplaced::is_tail(key) => many(
            c,
            &format!(
                "workspace_id=?1 AND match_key LIKE '+%' AND substr(match_key, -length(?2))=?2 AND {LIVE} ORDER BY created_at, id"
            ),
            params![ws, &key[crate::unplaced::PREFIX.len()..]],
        ),
        Covers::Address => live_to(c, ws, key),
        Covers::Domain | Covers::DomainAndSubdomains => {
            let tree = covers == Covers::DomainAndSubdomains;
            let other = match key {
                "gmail.com" => "googlemail.com",
                "googlemail.com" => "gmail.com",
                k => k,
            };
            many(
                c,
                &format!(
                    "workspace_id=?1 AND (domain IN (?2,?4) OR (?3 AND substr(domain, -length(?2)-1)='.'||?2)) AND {LIVE}"
                ),
                params![ws, key, tree, other],
            )
        }
    }
}
pub fn all_to(c: &Connection, ws: &str, key: &str) -> Result<Vec<Seq>> {
    many(c, "workspace_id=? AND match_key=? ORDER BY created_at, id", params![ws, key])
}
pub fn in_thread(c: &Connection, ws: &str, thread: &str) -> Result<Vec<Seq>> {
    many(c, "workspace_id=? AND thread_id=? ORDER BY created_at, id", params![ws, thread])
}
pub fn live_at(c: &Connection, ws: &str, domain: &str) -> Result<Vec<Seq>> {
    many(c, &format!("workspace_id=? AND domain=? AND {LIVE} ORDER BY created_at, id"), params![ws, domain])
}
fn by_step(c: &Connection, ws: &str, column: &str, value: &str) -> Result<Option<(Seq, Step)>> {
    let hit: Option<(String, String)> = c
        .prepare_cached(&format!(
            "SELECT sequence_id, id FROM outreach_steps WHERE {column}=? AND workspace_id=? LIMIT 1"
        ))?
        .query_row(params![value, ws], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?;
    let Some((seq, step)) = hit else { return Ok(None) };
    let st = steps(c, &seq)?
        .into_iter()
        .find(|s| s.id == step)
        .ok_or_else(|| Error::not_found("message", &step))?;
    Ok(Some((get(c, &seq)?, st)))
}
/// The message of ours with this mail id.
pub fn by_rfc_id(c: &Connection, ws: &str, id: &str) -> Result<Option<(Seq, Step)>> {
    by_step(c, ws, "rfc_message_id", id)
}
/// The message of ours with this inbox id.
pub fn by_message(c: &Connection, ws: &str, id: &str) -> Result<Option<(Seq, Step)>> {
    by_step(c, ws, "message_id", id)
}
pub fn live_about(c: &Connection, ws: &str, id: &str) -> Result<Vec<Seq>> {
    many(c, &format!("workspace_id=? AND about_id=? AND {LIVE}"), params![ws, id])
}
pub fn active(c: &Connection, ws: Option<&str>) -> Result<Vec<Seq>> {
    many(c, "(?1 IS NULL OR workspace_id=?1) AND state='active'", params![ws])
}

/// A step that is on its way right now, for `inbox.send`'s own check of the same message.
#[derive(Debug, Clone)]
pub struct InFlight {
    pub sequence: String,
    pub step: String,
    pub must_match: bool,
    pub send_key: String,
    pub exact: String,
    pub connection_id: String,
    pub purpose: String,
    pub about: Option<About>,
    pub evidence: Vec<String>,
    pub timezone: Option<String>,
    /// Timed to the hour: the day-long gap between messages does not apply.
    pub timed: bool,
    /// What has to still be true when it goes.
    pub only_while: Vec<crate::condition::Condition>,
}
pub fn in_flight(c: &Connection, ws: &str, text: &str) -> Result<Vec<InFlight>> {
    let mut q = c.prepare_cached("SELECT sequence_id, id, attempt, at_ms IS NOT NULL OR after_hours IS NOT NULL, only_while FROM outreach_steps WHERE workspace_id=? AND state='sending' AND text=?")?;
    let rows = q.query_map(params![ws, text], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, u32>(2)?,
            r.get::<_, bool>(3)?,
            r.get::<_, Option<String>>(4)?,
        ))
    })?;
    rows.map(|r| {
        let (seq, step, attempt, timed, only_while) = r?;
        let s = get(c, &seq)?;
        let only_while: Vec<crate::condition::Condition> =
            only_while.and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        Ok(InFlight {
            must_match: checks_draft(&s),
            sequence: seq,
            send_key: format!("outreach:{step}:{attempt}"),
            step,
            exact: s.address,
            connection_id: s.connection_id,
            purpose: s.purpose,
            about: s.about,
            evidence: s.evidence,
            timezone: s.timezone,
            timed,
            only_while,
        })
    })
    .collect()
}

pub fn digest(v: &Value) -> String {
    hex::encode(Sha256::digest(v.to_string().as_bytes()))
}
/// Exactly what the person approving sees: from whom, to whom, the subject and every character of
/// the text. Change any of it and the approval no longer fits.
pub fn fingerprint(s: &Seq, st: &Step, sender: Option<&str>) -> String {
    let content = content_fingerprint(s, st, sender);
    if let Some(required) = s.basis.as_ref().and_then(|b| b.requires.as_ref()) {
        return digest(&json!([
            6,
            s.id,
            st.id,
            st.revision,
            st.n,
            st.after_days,
            st.working_days,
            content,
            required
        ]));
    }
    if versioned(s) {
        digest(&json!([5, s.id, st.id, st.revision, st.n, st.after_days, st.working_days, content]))
    } else {
        content
    }
}

/// Candidate approval uses the same version the owner reviewed, even after an edit is undone.
pub fn versioned(s: &Seq) -> bool {
    s.purpose == "job_application"
        || (crate::address::family(&s.channel) == crate::address::Family::Email
            && s.about.as_ref().is_some_and(|a| a.kind == "candidate"))
}

/// Give the delivery guard the exact step for job-search service emails, including older drafts.
pub fn checks_draft(s: &Seq) -> bool {
    versioned(s)
        || s.basis.as_ref().is_some_and(|b| b.requires.is_some())
        || (crate::address::family(&s.channel) == crate::address::Family::Email
            && s.about.as_ref().is_some_and(|a| a.kind == "js_client"))
}

fn content_fingerprint(s: &Seq, st: &Step, sender: Option<&str>) -> String {
    // The files that go with it, by name and by what is in them, are part of what is approved.
    if !st.files.is_empty() {
        let files: Vec<Value> =
            st.files.iter().map(|f| json!([f.id, f.name, f.path, f.mime, f.size, f.sha256])).collect();
        return digest(&json!([
            4,
            s.channel,
            s.connection_id,
            sender,
            s.address,
            s.name,
            st.subject,
            st.text,
            st.after_hours,
            st.at,
            st.template,
            st.timing,
            st.only_while,
            files
        ]));
    }
    // What goes when, the template with its values, and what has to stay true are part of what is approved.
    if !st.only_while.is_empty() {
        return digest(&json!([
            3,
            s.channel,
            s.connection_id,
            sender,
            s.address,
            s.name,
            st.subject,
            st.text,
            st.after_hours,
            st.at,
            st.template,
            st.timing,
            st.only_while
        ]));
    }
    if st.after_hours.is_none() && st.at.is_none() && st.template.is_none() && st.timing.is_none() {
        return digest(&json!([
            1,
            s.channel,
            s.connection_id,
            sender,
            s.address,
            s.name,
            st.subject,
            st.text
        ]));
    }
    digest(&json!([
        2,
        s.channel,
        s.connection_id,
        sender,
        s.address,
        s.name,
        st.subject,
        st.text,
        st.after_hours,
        st.at,
        st.template,
        st.timing
    ]))
}
/// All messages still to go, with the waits between them.
pub fn whole_fingerprint(s: &Seq, steps: &[Step], sender: Option<&str>) -> String {
    let rest: Vec<Value> = steps
        .iter()
        .filter(|st| st.state == StepState::Draft || (!versioned(s) && st.state == StepState::Approved))
        .map(|st| {
            json!([st.n, st.after_days, st.working_days, st.after_hours, st.at, fingerprint(s, st, sender)])
        })
        .collect();
    digest(&json!([1, rest]))
}

/// Something a reply may mean, in a playbook's own terms.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "ReplyIntent")]
pub struct Intent {
    /// What a playbook switches on, such as `promise`.
    pub id: String,
    /// In plain words, such as "They say when they will pay".
    pub means: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "OutreachRecipient")]
pub struct Recipient {
    #[serde(default)]
    pub name: Option<String>,
    pub address: String,
    /// The connected service to write through, such as `gmail` or `whatsapp`.
    pub channel: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SequenceStep {
    pub id: String,
    pub n: u32,
    pub state: StepState,
    /// What the state means, in one sentence.
    pub explain: String,
    pub subject: Option<String>,
    pub text: String,
    pub after_days: Option<u32>,
    pub working_days: Option<u32>,
    /// Hours after the one before.
    #[serde(default)]
    pub after_hours: Option<u32>,
    /// Or an exact moment. Moved earlier, never later, if it falls in quiet hours.
    #[serde(default)]
    pub at: Option<Ms>,
    /// What WhatsApp is given instead of free text, when it has to be a template.
    #[serde(default)]
    pub template: Option<Template>,
    /// The rule that gives its time, in words.
    #[serde(default)]
    pub timing: Option<String>,
    /// It goes only while every one of these still holds, checked again just before it leaves.
    #[serde(default)]
    pub only_while: Vec<crate::condition::Condition>,
    /// The files that go with it, as they were when they were attached.
    #[serde(default)]
    pub files: Vec<Attached>,
    /// When it goes, in words, including how quiet hours are treated.
    #[serde(default)]
    pub when: Option<String>,
    /// When it goes, or would go if approved now.
    pub due_at: Option<Ms>,
    /// Pass this to `outreach.approve` to approve exactly this message.
    pub fingerprint: String,
    /// When it came to say what it says now.
    #[serde(default)]
    pub revised_at: Ms,
    pub approved_by: Option<String>,
    pub approved_at: Option<Ms>,
    pub approved_until: Option<Ms>,
    pub sent_at: Option<Ms>,
    pub message_id: Option<String>,
    pub receipt_id: Option<String>,
    pub problem: Option<String>,
    /// How it fares against the rules right now. Only in `outreach.get`, for messages still to go.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checks: Option<Verdict>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Sequence {
    pub id: String,
    pub state: SequenceState,
    /// What the state means, in one sentence.
    pub explain: String,
    /// Why it is in this state, when there is more to say.
    pub reason: Option<String>,
    pub recipient: Recipient,
    pub from: From,
    /// The address or name of that account, as they will see it.
    pub sender: Option<String>,
    pub about: Option<About>,
    pub purpose: String,
    /// What the message rests on, for purposes within an existing relationship.
    pub basis: Option<crate::Basis>,
    pub ended_by: Option<Ended>,
    /// `outreach.start` found this one open and started nothing new.
    #[serde(default)]
    pub existing: bool,
    pub approval: ApprovalMode,
    pub steps: Vec<SequenceStep>,
    /// The most messages a yes to the whole sequence can send: the ones still to go.
    #[serde(default)]
    pub at_most: u32,
    /// Pass this to `outreach.approve` to approve everything still to go.
    pub fingerprint: String,
    pub next_at: Option<Ms>,
    pub stop_on: Vec<String>,
    pub timezone: Option<String>,
    pub evidence: Vec<String>,
    pub thread_id: Option<String>,
    pub created_by: String,
    pub created_at: Ms,
    pub updated_at: Ms,
}

pub fn view(c: &Connection, s: Seq, sender: Option<&str>, now: Ms) -> Result<Sequence> {
    let steps = steps(c, &s.id)?;
    let due = super::plan::projected(c, &s, &steps, now)?;
    let live = super::is_live(s.state);
    let whole = whole_fingerprint(&s, &steps, sender);
    let quiet = {
        let set = crate::settings::load(c, &s.workspace_id)?;
        (set.quiet_from, set.quiet_to, crate::calendar::zone(c, &s.workspace_id, s.timezone.as_deref())?)
    };
    let shown = steps
        .iter()
        .zip(due)
        .map(|(st, due)| SequenceStep {
            fingerprint: st
                .approved_fingerprint
                .clone()
                .filter(|_| st.sending_at.is_some() && st.state != StepState::Draft)
                .unwrap_or_else(|| fingerprint(&s, st, sender)),
            revised_at: st.revised_at,
            id: st.id.clone(),
            n: st.n,
            state: st.state,
            explain: super::StepMachine::explain(st.state).into(),
            subject: st.subject.clone(),
            text: st.text.clone(),
            after_days: st.after_days,
            working_days: st.working_days,
            after_hours: st.after_hours,
            at: st.at,
            template: st.template.clone(),
            timing: st.timing.clone(),
            only_while: st.only_while.clone(),
            files: st.files.clone(),
            when: [
                crate::calendar::timed_words(st, &quiet),
                crate::condition::words(c, &s.workspace_id, &st.only_while),
            ]
            .into_iter()
            .flatten()
            .reduce(|a, b| format!("{a}. {b}")),
            due_at: due.filter(|_| live),
            approved_by: st.approved_by.clone(),
            approved_at: st.approved_at,
            approved_until: st.approved_until,
            sent_at: st.sent_at,
            message_id: st.message_id.clone(),
            receipt_id: st.receipt_id.clone(),
            problem: st.problem.clone(),
            checks: None,
        })
        .collect();
    Ok(Sequence {
        id: s.id,
        state: s.state,
        explain: super::SequenceMachine::explain(s.state).into(),
        reason: s.reason,
        recipient: Recipient { name: s.name, address: s.address, channel: s.channel },
        from: From { connection_id: s.connection_id },
        sender: sender.map(Into::into).or(s.sender),
        about: s.about,
        purpose: s.purpose,
        basis: s.basis,
        ended_by: s.ended_by,
        existing: false,
        approval: s.approval,
        steps: shown,
        at_most: steps.iter().filter(|st| matches!(st.state, StepState::Draft | StepState::Approved)).count()
            as u32,
        fingerprint: whole,
        next_at: s.next_at,
        stop_on: s.stop_on,
        timezone: s.timezone,
        evidence: s.evidence,
        thread_id: s.thread_id,
        created_by: s.created_by,
        created_at: s.created_at,
        updated_at: s.updated_at,
    })
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct OutreachList {
    pub state: Option<SequenceState>,
    pub about: Option<About>,
    /// Any way of writing the address.
    pub address: Option<String>,
    pub purpose: Option<String>,
    pub limit: Option<u32>,
    pub offset: Option<u32>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct OutreachPage {
    pub sequences: Vec<SequenceSummary>,
    pub total: u32,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SequenceSummary {
    pub id: String,
    pub state: SequenceState,
    pub explain: String,
    pub reason: Option<String>,
    pub recipient: Recipient,
    pub about: Option<About>,
    pub purpose: String,
    pub subject: Option<String>,
    pub sent: u32,
    pub steps: u32,
    pub next_at: Option<Ms>,
    pub updated_at: Ms,
}
pub fn list(c: &Connection, ws: &str, i: &OutreachList, key: Option<String>) -> Result<OutreachPage> {
    let filter = "workspace_id=?1 AND (?2 IS NULL OR state=?2) AND (?3 IS NULL OR about_id=?3) AND (?4 IS NULL OR match_key=?4) AND (?5 IS NULL OR purpose=?5)";
    let state = i.state.map(SequenceState::as_str);
    let about = i.about.as_ref().map(|a| &a.id);
    let total = c.query_row(
        &format!("SELECT count(*) FROM outreach_sequences WHERE {filter}"),
        params![ws, state, about, key, i.purpose],
        |r| r.get(0),
    )?;
    // What needs a decision comes first.
    let order =
        "CASE state WHEN 'attention' THEN 0 WHEN 'needs_approval' THEN 1 ELSE 2 END, updated_at DESC, id";
    let mut q = c.prepare_cached(&format!(
        "SELECT * FROM outreach_sequences WHERE {filter} ORDER BY {order} LIMIT ?6 OFFSET ?7"
    ))?;
    let found: Vec<Seq> = q
        .query_map(
            params![ws, state, about, key, i.purpose, i.limit.unwrap_or(50).min(500), i.offset.unwrap_or(0)],
            load,
        )?
        .collect::<Rows<_>>()?;
    let sequences = found
        .into_iter()
        .map(|s| {
            let st = steps(c, &s.id)?;
            Ok(SequenceSummary {
                explain: super::SequenceMachine::explain(s.state).into(),
                id: s.id,
                state: s.state,
                reason: s.reason,
                recipient: Recipient { name: s.name, address: s.address, channel: s.channel },
                about: s.about,
                purpose: s.purpose,
                subject: st.iter().find_map(|x| x.subject.clone()),
                sent: st.iter().filter(|x| x.sent_at.is_some()).count() as u32,
                steps: st.iter().filter(|x| x.state != StepState::Skipped).count() as u32,
                next_at: s.next_at,
                updated_at: s.updated_at,
            })
        })
        .collect::<Result<_>>()?;
    Ok(OutreachPage { sequences, total })
}
