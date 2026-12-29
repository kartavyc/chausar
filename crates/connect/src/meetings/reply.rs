//! One owner review covers one reply to everyone in one verified visit. Keep review
//! state and answer provenance in memory, and no meeting words in receipts.
use super::{
    MeetingPhase, departure, owner,
    participant::{Session, session, session_at},
    phase, streaming, transcript,
};
use crate::content_hash;
use chausar_kernel::{
    Code, Ctx, Dispatch, Effect, Error, MINUTE, Ms, Op, Result, Setup, external, new_id,
    rusqlite::{OptionalExtension, params},
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{HashSet, VecDeque},
    sync::{Arc, Mutex},
};

const REVIEW_LIFETIME: Ms = 5 * MINUTE;
const KEPT: usize = 128;

#[derive(Deserialize, JsonSchema)]
struct MeetingDraft {
    id: String,
    message: String,
    participant: String,
}

#[derive(Deserialize, JsonSchema)]
struct MeetingReply {
    id: String,
    message: String,
    review: String,
    confirm_everyone: bool,
}

#[derive(Serialize, JsonSchema)]
struct MeetingReplyResult {
    submitted: bool,
}

fn reply_body(message: &str) -> Result<Value> {
    let text = message.trim();
    if text.is_empty()
        || text.chars().count() > 1000
        || text.contains(['<', '>'])
        || text.contains(char::is_control)
    {
        return Err(Error::invalid(
            "Write one line of plain text, up to 1,000 characters, without angle brackets.",
        ));
    }
    Ok(json!({"to":"everyone","message":text}))
}

fn changed() -> Error {
    Error::conflict("Check the participant again before replying.")
}

fn running(c: &Ctx) -> Result<()> {
    if c.cancel.is_cancelled() {
        return Err(Error::new(Code::Cancelled, "Stopped."));
    }
    Ok(())
}

// The API sends to the whole live visit. Status history distinguishes a change of admission
// or recording state. The caption projection excludes signed links and hidden participant fields.
pub(super) fn status_context(bot: &Value) -> String {
    let states: Vec<_> = bot["status_changes"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|state| json!([state["code"], state["created_at"]]))
        .collect();
    content_hash(&json!([states, transcript::recording_context(bot)]))
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Context {
    pub status: String,
    pub captions: Option<String>,
    pub mention: Option<String>,
}

async fn active(c: &Ctx, id: &str, s: &Session) -> Result<Value> {
    running(c)?;
    let bot = s.read(c, id).await?;
    if !matches!(phase(&bot), MeetingPhase::InCall | MeetingPhase::Recording) {
        return Err(changed());
    }
    Ok(bot)
}

async fn context(c: &Ctx, id: &str, s: &Session) -> Result<Context> {
    let bot = active(c, id, s).await?;
    let status = status_context(&bot);
    let captions = if !s.live_captions
        && matches!(transcript::captions(&bot, false), transcript::MeetingCaptions::Ready)
    {
        let words = transcript::fetch(&s.api, &bot, &s.review).await?;
        // A download can finish after a leave, an admission change or a recording change.
        if status_context(&active(c, id, s).await?) != status {
            return Err(changed());
        }
        Some(transcript::fingerprint(&bot, &words))
    } else {
        None
    };
    Ok(Context { status, captions, mention: None })
}

#[derive(Clone)]
struct Review {
    id: String,
    participant: String,
    content: String,
    context: Context,
    leave_attempts: u32,
    workspace_revision: i64,
    live_revoked: bool,
    expires_at: Ms,
    spent: bool,
}

impl Review {
    fn current(&self, c: &Ctx, ws: &str) -> Result<Session> {
        running(c)?;
        let current = c.read(|db| {
            let session = session_at(c, db, ws, &self.id)?;
            if session.review != self.participant
                || session.terminal.is_some()
                || session.live_revoked != self.live_revoked
                || streaming::workspace_revision(db, ws)? != Some(self.workspace_revision)
                || departure(db, ws, &self.id)? != (self.leave_attempts, false)
                || c.k.now() >= self.expires_at
            {
                return Err(changed());
            }
            running(c)?;
            Ok(session)
        })?;
        if let Some(reference) = &self.context.mention {
            streaming::mention(c, &self.id, &self.participant, reference)?;
        }
        Ok(current)
    }
}

#[derive(Default)]
struct State {
    approvals: VecDeque<(String, Review)>,
    answers: VecDeque<(String, String, Context)>,
    busy: HashSet<String>,
}

#[derive(Default)]
pub(super) struct Reviews(Mutex<State>);

impl Reviews {
    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(|p| p.into_inner())
    }

    // The receipt handles recovery across restarts. This guard serializes reviews and
    // submissions for one visit, including attempts with different wording.
    fn enter<'a>(&'a self, id: &'a str) -> Result<Permit<'a>> {
        if !self.lock().busy.insert(id.to_owned()) {
            return Err(changed());
        }
        Ok(Permit { reviews: self, id })
    }

    fn add(&self, review: Review) -> String {
        let token = new_id("reply");
        let mut state = self.lock();
        if state.approvals.len() == KEPT {
            state.approvals.pop_front();
        }
        state.approvals.push_back((token.clone(), review));
        token
    }

    fn get(&self, token: &str) -> Result<Review> {
        self.lock()
            .approvals
            .iter()
            .find(|(id, _)| id == token)
            .map(|(_, review)| review.clone())
            .ok_or_else(changed)
    }

    fn spend(&self, token: &str) -> Result<()> {
        let mut state = self.lock();
        let (_, review) =
            state.approvals.iter().find(|(id, review)| id == token && !review.spent).ok_or_else(changed)?;
        let visit = review.id.clone();
        for (_, approval) in &mut state.approvals {
            if approval.id == visit {
                approval.spent = true;
            }
        }
        Ok(())
    }

    pub(super) fn remember_answer(&self, participant: &str, message: &str, context: Context) -> Result<()> {
        let content = content_hash(&reply_body(message)?);
        let mut state = self.lock();
        state.answers.retain(|(known, body, _)| known != participant || *body != content);
        if state.answers.len() == KEPT {
            state.answers.pop_front();
        }
        state.answers.push_back((participant.to_owned(), content, context));
        Ok(())
    }

    fn bind_answer(&self, participant: &str, content: &str, context: &mut Context) -> Result<()> {
        let state = self.lock();
        if let Some((_, _, original)) =
            state.answers.iter().find(|(p, m, _)| p == participant && m == content)
        {
            if original.status != context.status
                || original
                    .captions
                    .as_ref()
                    .is_some_and(|captions| context.captions.as_ref() != Some(captions))
            {
                return Err(changed());
            }
            context.mention.clone_from(&original.mention);
        }
        Ok(())
    }
}

struct Permit<'a> {
    reviews: &'a Reviews,
    id: &'a str,
}

impl Drop for Permit<'_> {
    fn drop(&mut self) {
        self.reviews.lock().busy.remove(self.id);
    }
}

fn unresolved(c: &Ctx, ws: &str, id: &str) -> Result<()> {
    c.read(|db| {
        let pending = db.query_row(
            "SELECT id FROM receipts WHERE workspace_id=? AND tool='meetings.reply'
             AND json_extract(request,'$.meeting')=? AND state IN ('sending','uncertain') ORDER BY rowid LIMIT 1",
            [ws, id], |r| r.get::<_, String>(0),
        ).optional()?;
        if let Some(id) = pending {
            return Err(external::uncertain(&external::get(db, &id)?));
        }
        Ok(())
    })
}

fn confirmed(c: &Ctx, ws: &str, key: &str) -> Result<bool> {
    c.read(|db| {
        Ok(db.query_row(
            "SELECT EXISTS(SELECT 1 FROM receipts WHERE workspace_id=? AND key=?
         AND tool='meetings.reply' AND state='confirmed')",
            params![ws, key],
            |r| r.get(0),
        )?)
    })
}

async fn review(c: &Ctx, reviews: &Reviews, i: MeetingDraft) -> Result<String> {
    let ws = owner(c)?;
    let session = session(c, &i.id)?;
    if session.terminal.is_some() || session.review != i.participant {
        return Err(changed());
    }
    let _permit = reviews.enter(&i.id)?;
    unresolved(c, ws, &i.id)?;
    let (leave_attempts, leaving) = c.read(|db| departure(db, ws, &i.id))?;
    if leaving {
        return Err(changed());
    }
    let content = content_hash(&reply_body(&i.message)?);
    let expires_at = c.k.now() + REVIEW_LIFETIME;
    let workspace_revision = c.read(|db| streaming::workspace_revision(db, ws))?.ok_or_else(changed)?;
    let mut context = context(c, &i.id, &session).await?;
    reviews.bind_answer(&session.review, &content, &mut context)?;
    let review = Review {
        id: i.id.clone(),
        participant: session.review,
        content,
        context,
        leave_attempts,
        workspace_revision,
        live_revoked: session.live_revoked,
        expires_at,
        spent: false,
    };
    review.current(c, ws)?;
    Ok(reviews.add(review))
}

async fn reply(c: &Ctx, reviews: &Reviews, i: MeetingReply) -> Result<MeetingReplyResult> {
    let ws = owner(c)?;
    if !i.confirm_everyone {
        return Err(Error::new(Code::Denied, "Approve this exact reply to everyone in the meeting."));
    }
    let body = reply_body(&i.message)?;
    let s = session(c, &i.id)?;
    let review = reviews.get(&i.review)?;
    if review.id != i.id || review.participant != s.review || review.content != content_hash(&body) {
        return Err(changed());
    }
    // Keep the original key so replies accepted before an upgrade still deduplicate.
    let key = format!("meeting:reply:{}:{}", i.id, review.content);
    let _permit = reviews.enter(&i.id)?;
    if confirmed(c, ws, &key)? {
        return Ok(MeetingReplyResult { submitted: false });
    }
    unresolved(c, ws, &i.id)?;
    reviews.spend(&i.review)?;
    review.current(c, ws)?;
    let mut current = context(c, &i.id, &s).await?;
    // The source is pinned by the review and checked again in current(), including
    // after the receipt reservation. A later draft cannot replace it.
    current.mention.clone_from(&review.context.mention);
    if current != review.context {
        return Err(changed());
    }
    review.current(c, ws)?;
    let mut submitted = false;
    c.external(
        "meetings.reply",
        &key,
        "Send one reply to everyone in the meeting",
        json!({"meeting":i.id,"to":"everyone","participant":review.participant,"content":review.content}),
        || {
            submitted = true;
            async {
                // Receipt reservation and its recovery mark can outlive the authorization.
                let current = match review.current(c, ws) {
                    Ok(current) => current,
                    Err(err) => return Dispatch::Rejected(err),
                };
                current.api.post(&format!("{}/send_chat_message/", current.bot), Some(body)).await
            }
        },
    )
    .await?;
    Ok(MeetingReplyResult { submitted })
}

pub(super) fn register(s: &mut Setup) -> Arc<Reviews> {
    let reviews = Arc::new(Reviews::default());
    let for_review = reviews.clone();
    s.ops.add(
        Op::new(Effect::Fetch, "meetings.review_reply", "Review one reply to the meeting").ui_only(),
        move |c: Ctx, i: MeetingDraft| {
            let reviews = for_review.clone();
            async move { review(&c, &reviews, i).await }
        },
    );
    let for_reply = reviews.clone();
    s.ops.add(
        Op::new(Effect::Send, "meetings.reply", "Reply to everyone in the meeting").ui_only(),
        move |c: Ctx, i: MeetingReply| {
            let reviews = for_reply.clone();
            async move { reply(&c, &reviews, i).await }
        },
    );
    reviews
}
