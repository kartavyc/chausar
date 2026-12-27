//! Read-only copies of sequences and consent records among the business records, so an owner sees
//! them on the customer. Our own tables stay the truth: a copy that fails is tried again, and
//! nothing waits for it.

use crate::consent;
use crate::sequence::{SequenceMachine, SequenceState, store};
use chausar_kernel::{Actor, Code, Ctx, JobCtx, JobHandler, Machine, Outcome, Result, Setup};
use serde::Deserialize;
use serde_json::{Value, json};

pub const SEQUENCE_JOB: &str = "outreach.project_sequence";
pub const CONSENT_JOB: &str = "outreach.project_consent";

#[derive(Deserialize)]
struct One {
    id: String,
}

fn sequence_type() -> Value {
    let f = |key: &str, title: &str, kind: &str| json!({ "key": key, "title": title, "kind": kind });
    let states: Vec<Value> = SequenceMachine::STATES
        .iter()
        .map(|s| json!({ "name": s.as_str(), "title": title(*s), "terminal": SequenceMachine::is_terminal(*s) }))
        .collect();
    let moves: Vec<Value> = SequenceMachine::TRANSITIONS
        .iter()
        .map(|(a, e, b)| json!({ "from": a.as_str(), "event": SequenceMachine::event_str(*e), "to": b.as_str() }))
        .collect();
    json!({
        "name": "sequence", "title": "Sequence", "plural": "Sequences", "icon": "send", "title_field": "recipient",
        "fields": [
            f("recipient", "To", "text"), f("channel", "Channel", "text"), f("sender", "From", "text"), f("purpose", "For", "text"), f("subject", "Subject", "text"),
            f("messages", "Messages", "integer"), f("sent", "Sent", "integer"), f("next_at", "Next message", "datetime"), f("reason", "Why", "text")
        ],
        "states": { "states": states, "transitions": moves },
        "managed_by": "outreach", "change_with": "outreach.get", "origin": "outreach"
    })
}
fn title(s: SequenceState) -> &'static str {
    match s {
        SequenceState::Waiting => "Needs approval",
        SequenceState::Active => "Active",
        SequenceState::Paused => "Paused",
        SequenceState::Attention => "Needs you",
        SequenceState::Finished => "All sent",
        SequenceState::Replied => "Replied",
        SequenceState::Stopped => "Stopped",
        SequenceState::Bounced => "Bounced",
    }
}

/// A copy made while the person was being forgotten would bring them back.
async fn withdraw(c: &Ctx, type_: &str, key: &str) -> Result<()> {
    if c.k.ops().get("objects.project").is_some() {
        c.call("objects.project", json!({ "type": type_, "key": key, "gone": true })).await?;
    }
    Ok(())
}
async fn publish(c: &Ctx, mut record: Value) -> Result<()> {
    // Without records there is nowhere to copy to, which is fine.
    if c.k.ops().get("objects.project").is_none() {
        return Ok(());
    }
    match c.call("objects.project", record.clone()).await {
        // What it is about may be gone, or not a business record. The copy is still useful.
        Err(e)
            if e.code == Code::InvalidInput && record["links"].as_array().is_some_and(|l| !l.is_empty()) =>
        {
            record["links"] = json!([]);
            c.call("objects.project", record).await.map(|_| ())
        }
        other => other.map(|_| ()),
    }
}

struct Sequences;
#[async_trait::async_trait]
impl JobHandler for Sequences {
    async fn run(&self, job: JobCtx) -> Result<Outcome> {
        let p: One = job.payload()?;
        let found = job.read(|c| Ok((store::find(c, &p.id)?, store::steps(c, &p.id)?)))?;
        let (Some(s), steps) = found else { return Outcome::done() };
        let c = job.k.ctx(Actor::system("outreach"), Some(&s.workspace_id));
        // Cleared by `outreach.forget_about`: the copy among the records goes, and is never made again.
        if crate::erase::is_removed(&s) {
            withdraw(&c, "sequence", &s.id).await?;
            return Outcome::done();
        }
        if c.k.ops().get("objects.types").is_some() {
            let have = c.call("objects.types", json!({})).await?;
            let known = have.as_array().into_iter().flatten().any(|t| t["name"] == "sequence");
            if !known && let Err(e) = c.call("objects.type_save", sequence_type()).await {
                // Two copies at once: the other one made it.
                if e.code != Code::Conflict {
                    return Err(e);
                }
            }
        }
        let who = s.name.clone().unwrap_or_else(|| s.address.clone());
        let mut fields = json!({
            "recipient": who, "channel": s.channel, "purpose": s.purpose,
            "messages": steps.len(), "sent": steps.iter().filter(|x| x.sent_at.is_some()).count()
        });
        for (k, v) in [
            ("sender", s.sender.map(Value::from)),
            ("subject", steps.iter().find_map(|x| x.subject.clone()).map(Value::from)),
            ("next_at", s.next_at.map(Value::from)),
            ("reason", s.reason.map(Value::from)),
        ] {
            if let Some(v) = v {
                fields[k] = v;
            }
        }
        let links: Vec<Value> = s.about.iter().map(|a| json!({ "rel": "about", "to": a.id })).collect();
        publish(&c, json!({ "type": "sequence", "key": s.id, "title": who, "fields": fields, "state": s.state, "links": links, "archived": false })).await?;
        if job.read(|c| store::find(c, &s.id))?.is_none() {
            withdraw(&c, "sequence", &s.id).await?;
        }
        Outcome::done()
    }
}

struct Consents;
#[async_trait::async_trait]
impl JobHandler for Consents {
    async fn run(&self, job: JobCtx) -> Result<Outcome> {
        let p: One = job.payload()?;
        let nobody = |r: &consent::ConsentRecord| r.address.is_none() && r.about.is_none();
        let r = job.read(|c| consent::get(c, &p.id))?;
        if nobody(&r) {
            return Outcome::done();
        }
        let c = job.ctx.clone();
        let subject =
            r.address.clone().or_else(|| r.about.as_ref().map(|a| a.id.clone())).unwrap_or_default();
        let scope =
            r.channel.as_ref().map_or_else(|| r.purpose.clone(), |ch| format!("{} by {ch}", r.purpose));
        let mut fields = json!({
            "subject": subject, "scope": scope, "evidence": r.evidence.text, "source": r.evidence.source,
            "decision": if r.granted { "granted" } else if r.purpose == consent::ANY || r.purpose == consent::MESSAGES { "opted_out" } else { "withdrawn" },
            "wording_digest": hex::encode(<sha2::Sha256 as sha2::Digest>::digest(r.evidence.text.as_bytes()))
        });
        if let Some(d) = r.valid_until.and_then(chrono::DateTime::from_timestamp_millis) {
            fields["valid_until"] = json!(d.format("%Y-%m-%d").to_string());
        }
        let links: Vec<Value> = r.about.iter().map(|a| json!({ "rel": "about", "to": a.id })).collect();
        publish(&c, json!({ "type": "consent", "key": r.id, "title": subject, "fields": fields, "links": links, "archived": false })).await?;
        if nobody(&job.read(|c| consent::get(c, &r.id))?) {
            withdraw(&c, "consent", &r.id).await?;
        }
        Outcome::done()
    }
}

pub fn register(s: &mut Setup) {
    s.job(SEQUENCE_JOB, Sequences);
    s.job(CONSENT_JOB, Consents);
}
