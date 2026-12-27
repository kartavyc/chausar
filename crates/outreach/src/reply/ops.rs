//! What others may ask about replies.

use super::classify::{Letter, ReplyKind, classify, own_words};
use super::{ReplyState, handle, intent};
use crate::sequence::StepState;
use crate::sequence::start::checked_intents;
use crate::sequence::store::{self, Intent};
use crate::{About, person_only};
use chausar_connect::inbox::direct_email::{self, SenderAuthentication};
use chausar_kernel::rusqlite::{Connection, params};
use chausar_kernel::{Ctx, DONE, Error, Ms, Op, Result, Setup, enum_col, json_col};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ClassifyReply {
    /// A message that came into the inbox, such as `message_id` from an outreach event. Nothing else
    /// is needed with it: what code decided when it arrived stands.
    #[serde(default)]
    pub message_id: Option<String>,
    /// The words themselves, when it is not in the inbox.
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub subject: Option<String>,
    /// Who wrote it. A bounce is recognised by its sender.
    #[serde(default)]
    pub from: Option<String>,
    /// Mail headers as the inbox gives them: `auto_submitted`, `precedence`, `x_autoreply`,
    /// `delivery_failure`.
    #[serde(default)]
    pub headers: Option<Value>,
    /// What it may mean in your own terms. Left out: those of the sequence it answers, else
    /// interested, not_now, not_interested, wrong_person, question or other.
    #[serde(default)]
    pub intents: Vec<Intent>,
    /// With `text`: the record of whoever wrote it. It is how an agent's reading of it is found
    /// again when they ask to be forgotten.
    #[serde(default)]
    pub about: Option<About>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Classified {
    /// Decided in code. It always wins over `intent`.
    pub kind: ReplyKind,
    pub why: String,
    /// One of the ids asked about. Only for a `reply`, and empty when none fits or nobody could say.
    pub intent: Option<String>,
    pub summary: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct RepliesQuery {
    /// `unclear` for those that wait for a person.
    pub state: Option<ReplyState>,
    pub sequence_id: Option<String>,
    pub limit: Option<u32>,
}
/// A sequence an unclear reply may belong to.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "ReplyCandidate")]
pub struct Candidate {
    pub sequence_id: String,
    pub recipient: store::Recipient,
    pub subject: Option<String>,
    /// How the latest message we sent in it begins, or the first one if none has gone. Chat
    /// messages have no subject, and two sequences to one person look the same without this.
    pub text: String,
    pub sent_at: Option<Ms>,
    pub purpose: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "OutreachReply")]
pub struct Heard {
    /// The message in the inbox.
    pub id: String,
    pub thread_id: Option<String>,
    pub state: ReplyState,
    pub channel: String,
    pub address: String,
    pub subject: Option<String>,
    pub kind: ReplyKind,
    pub why: String,
    pub intent: Option<String>,
    pub summary: Option<String>,
    pub sequence_id: Option<String>,
    pub candidates: Vec<Candidate>,
    pub received_at: Ms,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct MatchReply {
    /// The reply, from `outreach.replies`.
    pub id: String,
    /// The sequence it answers. Leave out when it answers none of them.
    #[serde(default)]
    pub sequence_id: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct DirectAnswer {
    sequence_id: String,
    /// The fingerprint of the only message, saved when the question was prepared.
    fingerprint: String,
    about: About,
    /// The exact record fields the question was sent under, such as what the recipient reviewed.
    fields: BTreeMap<String, Value>,
    connection_id: String,
    thread_id: String,
    message_id: String,
}

#[derive(Debug, Serialize, JsonSchema)]
struct DirectAnswerCheck {
    verified: bool,
}

fn verify_direct_answer(c: &Ctx, i: &DirectAnswer) -> Result<bool> {
    let ws = c.workspace()?;
    let Some(authentication) = c.k.ext::<SenderAuthentication>() else { return Ok(false) };
    let now = c.k.now();
    c.read(|db| {
        let s = store::get_in(db, ws, &i.sequence_id)?;
        if s.about.as_ref() != Some(&i.about) || s.connection_id != i.connection_id {
            return Ok(false);
        }
        let steps = store::steps(db, &s.id)?;
        let [step] = steps.as_slice() else { return Ok(false) };
        if step.state != StepState::Sent || step.approved_fingerprint.as_deref() != Some(&i.fingerprint) {
            return Ok(false);
        }
        // These values were covered by the approval of the outgoing email. The current record
        // alone cannot tell us which version the candidate was shown.
        if i.fields.is_empty()
            || !i.fields.iter().all(|(field, value)| {
                step.only_while.iter().any(|k| k.id == i.about.id && &k.field == field && &k.is == value)
            })
            || crate::condition::broken(db, ws, &step.only_while)?.is_some()
        {
            return Ok(false);
        }
        let (Some(original), Some(receipt)) = (&step.message_id, &step.receipt_id) else {
            return Ok(false);
        };
        Ok(direct_email::reply(&authentication, db, ws, &i.thread_id, &i.message_id, &s.address, now)?
            .is_some_and(|r| r.original.id == *original && r.original.receipt_id.as_ref() == Some(receipt)))
    })
}

async fn classify_reply(c: &Ctx, i: ClassifyReply) -> Result<Classified> {
    let asked = checked_intents(&i.intents)?;
    if let Some(id) = &i.message_id {
        return known(c, id, asked).await;
    }
    let text = i.text.filter(|t| !t.trim().is_empty()).ok_or_else(|| {
        Error::invalid("There is nothing to read.").recovery("Pass message_id, or the text of the reply.")
    })?;
    let headers = i.headers.unwrap_or(Value::Null);
    let v = classify(&Letter {
        from: i.from.as_deref().unwrap_or_default(),
        subject: i.subject.as_deref().unwrap_or_default(),
        text: &text,
        headers: &headers,
    });
    let out = Classified { kind: v.kind, why: v.why, intent: None, summary: None };
    let asked = if asked.is_empty() { intent::usual() } else { asked };
    meaning(c, out, &text, &asked, None, i.about.as_ref()).await
}

/// A message we already have. Asking about it again never changes what was decided.
async fn known(c: &Ctx, id: &str, asked: Vec<Intent>) -> Result<Classified> {
    let ws = c.workspace()?.to_string();
    let (r, read, usual) = c.read(|db| {
        let r = super::get(db, &ws, id)?;
        let read = intent::stored(db, id)?;
        let s = r.sequence_id.as_deref().map(|s| store::find(db, s)).transpose()?.flatten();
        Ok((r, read, s.as_ref().map_or_else(intent::usual, intent::of)))
    })?;
    let out = Classified { kind: r.kind, why: r.why.clone(), intent: None, summary: None };
    let own_list = !asked.is_empty() && asked != usual;
    if let Some(x) = read.filter(|_| !own_list) {
        return Ok(Classified { intent: x.intent, summary: x.summary, ..out });
    }
    if out.kind != ReplyKind::Reply {
        return Ok(out);
    }
    let Some(text) = super::fetch(c, &r).await? else { return Ok(out) };
    // A list of meanings of one's own is a different question, so it gets its own answer.
    let key = if own_list {
        let said = serde_json::to_vec(&asked)?;
        format!("{}:{}", intent::key(id), hex::encode(&Sha256::digest(said)[..8]))
    } else {
        intent::key(id)
    };
    let about = intent::about(id);
    meaning(c, out, &text, if own_list { &asked } else { &usual }, Some(&key), Some(&about)).await
}

async fn meaning(
    c: &Ctx,
    mut out: Classified,
    text: &str,
    asked: &[Intent],
    key: Option<&str>,
    about: Option<&About>,
) -> Result<Classified> {
    let own = own_words(text);
    if out.kind != ReplyKind::Reply || own.is_empty() || !intent::available(c) {
        return Ok(out);
    }
    match intent::read(c, &own, asked, key, about).await {
        Ok(r) => {
            (out.intent, out.summary) = (r.intent, r.summary);
            if r.asks_to_stop {
                (out.kind, out.why, out.intent) =
                    (ReplyKind::Stop, "They asked not to be contacted, in their own words.".into(), None);
            }
        }
        Err(e) => tracing::info!(error = ?e, "no agent could say what a reply meant"),
    }
    Ok(out)
}

fn replies(db: &Connection, ws: &str, i: &RepliesQuery) -> Result<Vec<Heard>> {
    // Without a filter: what concerns a sequence, not every message that ever came in.
    let mut q = db.prepare_cached(
        "SELECT * FROM outreach_replies WHERE workspace_id=?1 AND (?2 IS NULL OR state=?2) AND (?3 IS NULL OR sequence_id=?3 OR EXISTS(SELECT 1 FROM json_each(candidates) WHERE value=?3)) AND (?2 IS NOT NULL OR ?3 IS NOT NULL OR sequence_id IS NOT NULL OR state='unclear') ORDER BY state='unclear' DESC, received_at DESC LIMIT ?4",
    )?;
    let rows = q.query_map(
        params![ws, i.state.map(ReplyState::as_str), i.sequence_id, i.limit.unwrap_or(50).min(500)],
        |r| {
            let read: Option<intent::Reading> =
                r.get::<_, Option<String>>("reading")?.map(|_| json_col(r, "reading")).transpose()?;
            let (intent, summary) = read.map(|x| (x.intent, x.summary)).unwrap_or_default();
            Ok((
                Heard {
                    id: r.get("id")?,
                    thread_id: r.get("thread_id")?,
                    state: enum_col(r, "state")?,
                    channel: r.get("channel")?,
                    address: r.get("address")?,
                    subject: r.get("subject")?,
                    kind: enum_col(r, "kind")?,
                    why: r.get("why")?,
                    intent,
                    summary,
                    sequence_id: r.get("sequence_id")?,
                    candidates: vec![],
                    received_at: r.get("received_at")?,
                },
                json_col::<Vec<String>>(r, "candidates")?,
            ))
        },
    )?;
    rows.map(|r| {
        let (mut h, ids) = r?;
        for id in ids {
            let Some(s) = store::find(db, &id)? else { continue };
            let steps = store::steps(db, &id)?;
            let shown = steps.iter().rfind(|st| st.sent_at.is_some()).or(steps.first());
            h.candidates.push(Candidate {
                text: shown.map(|st| st.text.chars().take(200).collect()).unwrap_or_default(),
                sent_at: shown.and_then(|st| st.sent_at),
                subject: steps.iter().find_map(|st| st.subject.clone()),
                sequence_id: id,
                recipient: store::Recipient { name: s.name, address: s.address, channel: s.channel },
                purpose: s.purpose,
            });
        }
        Ok(h)
    })
    .collect()
}

pub fn register(s: &mut Setup) {
    let o = &mut s.ops;
    o.add(
        Op::read("outreach.verify_direct_answer", "Verify a direct answer to an exact message"),
        |c: Ctx, i: DirectAnswer| async move { Ok(DirectAnswerCheck { verified: verify_direct_answer(&c, &i)? }) },
    );
    o.add(
        Op::read("outreach.classify_reply", "Say what kind of reply this is")
            .describe("Whether a message is a bounce, an automatic answer, a complaint, a request to stop or a person's reply, decided in code. For a reply, also which of the given meanings fits, when an agent can tell.")
            .timeout(600),
        |c: Ctx, i: ClassifyReply| async move { classify_reply(&c, i).await },
    );
    o.add(
        Op::read("outreach.replies", "List replies to sequences")
            .describe("What came back and what it meant. With state unclear: replies that may belong to more than one sequence and wait for a person."),
        |c: Ctx, i: RepliesQuery| async move {
            let ws = c.workspace()?.to_string();
            c.read(|db| replies(db, &ws, &i))
        },
    );
    o.add(
        Op::write("outreach.match_reply", "Say which sequence a reply belongs to").ui_only().for_team(),
        |c: Ctx, i: MatchReply| async move {
            person_only(&c, "say which sequence a reply belongs to")?;
            let ws = c.workspace()?.to_string();
            c.write(|tx| handle::resolve(tx, &ws, &i.id, i.sequence_id.as_deref()))?;
            Ok(DONE)
        },
    );
}
