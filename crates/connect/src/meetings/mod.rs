//! A participant belongs to its join receipt. The provider owns the live state, read on
//! demand. Closing a window never creates a new bot or loses the reference to the old one.
mod assist;
pub(crate) mod join;
pub(crate) mod link;
mod participant;
pub(crate) mod recall;
mod transcript;

use participant::{Session, session};
pub(crate) use recall::connector;

use crate::content_hash;
use chausar_kernel::{
    Actor, ById, Code, Ctx, DONE, Dispatch, Done, Effect, Empty, Error, Ms, Op, Receipt, Result, Setup,
    external, rusqlite::params,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub(crate) fn owner(c: &Ctx) -> Result<&str> {
    if c.actor != Actor::Owner {
        return Err(Error::new(Code::Denied, "Only the owner can manage online meetings."));
    }
    c.workspace()
}

#[derive(Deserialize, JsonSchema)]
pub(crate) struct MeetingRequest {
    pub connection_id: String,
    pub link: String,
}

#[derive(Serialize, JsonSchema)]
struct MeetingReview {
    platform: String,
    region: String,
    review: String,
}

#[derive(Deserialize, JsonSchema)]
struct MeetingJoin {
    meeting: MeetingRequest,
    review: String,
    everyone_agreed: bool,
    confirm_cost: bool,
}

#[derive(Serialize, JsonSchema)]
pub(crate) struct MeetingVisit {
    id: String,
    platform: String,
    connection_id: String,
    requested_at: Ms,
    bot: Option<String>,
    terminal: Option<MeetingPhase>,
}

pub(crate) fn visit(r: &Receipt) -> Result<MeetingVisit> {
    let request = &r.request;
    let field = |key: &str| {
        request[key]
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| Error::conflict("This meeting reference is incomplete. Check Recall.ai."))
    };
    Ok(MeetingVisit {
        id: r.id.clone(),
        platform: field("platform")?,
        connection_id: field("connection_id")?,
        requested_at: r.created_at,
        bot: participant::bot_id(r).map(|id| id.to_string()),
        terminal: participant::terminal(r),
    })
}

fn visits(c: &Ctx) -> Result<Vec<MeetingVisit>> {
    let ws = owner(c)?;
    c.read(|db| {
        let mut q = db.prepare(
            "SELECT id FROM receipts WHERE workspace_id=? AND tool='meetings.join'
            AND state IN ('sending','confirmed','uncertain') ORDER BY created_at DESC, rowid DESC LIMIT 100",
        )?;
        let ids = q.query_map([ws], |r| r.get::<_, String>(0))?;
        ids.map(|id| visit(&external::get(db, &id?)?)).collect()
    })
}

#[derive(Clone, Copy, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum MeetingPhase {
    Requested,
    Joining,
    Waiting,
    InCall,
    Denied,
    Recording,
    Left,
    Finished,
    Failed,
    Expired,
    Unknown,
}

impl MeetingPhase {
    fn ended(&self) -> bool {
        matches!(self, Self::Left | Self::Finished | Self::Failed | Self::Expired)
    }

    // Status checks can finish out of order, including after a newer visit starts.
    fn may_advance_to(self, next: Self) -> bool {
        self == next || next == Self::Expired || self == Self::Left && next.ended()
    }
}

// Project just the documented states. An acknowledgement or an unfamiliar code is never proof of entry.
fn phase(bot: &Value) -> MeetingPhase {
    use MeetingPhase::*;
    let changes = bot["status_changes"].as_array().map_or(&[][..], Vec::as_slice);
    match changes.last().and_then(|v| v["code"].as_str()) {
        None if changes.is_empty() => Requested,
        Some("ready") => Requested,
        Some("joining_call") => Joining,
        Some("in_waiting_room") => Waiting,
        Some("in_call_not_recording" | "recording_permission_allowed") => InCall,
        Some("recording_permission_denied") => Denied,
        Some("in_call_recording") => Recording,
        Some("call_ended") => Left,
        Some("done" | "analysis_done" | "analysis_failed") => Finished,
        Some("fatal") => Failed,
        Some("media_expired") => Expired,
        _ => Unknown,
    }
}

#[derive(Serialize, JsonSchema)]
struct MeetingStatus {
    phase: MeetingPhase,
    captions: transcript::MeetingCaptions,
    leave_requested: bool,
    can_leave: bool,
    reply_review: Option<String>,
}

fn leaving(c: &Ctx, id: &str) -> Result<bool> {
    let ws = owner(c)?;
    c.read(|db| {
        Ok(db.query_row(
            "SELECT EXISTS(SELECT 1 FROM receipts WHERE workspace_id=? AND key=?
        AND state IN ('sending','confirmed','uncertain'))",
            params![ws, format!("meeting:leave:{id}")],
            |r| r.get(0),
        )?)
    })
}

async fn status(c: &Ctx, id: &str, s: Session) -> Result<MeetingStatus> {
    let bot = s.read(c, id).await?;
    let phase = phase(&bot);
    let leave_requested = leaving(c, id)?;
    let can_leave = !phase.ended() && !leave_requested;
    let reply_review =
        (can_leave && matches!(phase, MeetingPhase::InCall | MeetingPhase::Recording)).then_some(s.review);
    let captions = transcript::captions(
        &bot,
        matches!(phase, MeetingPhase::Finished | MeetingPhase::Failed | MeetingPhase::Expired),
    );
    Ok(MeetingStatus { phase, captions, leave_requested, can_leave, reply_review })
}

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

fn approval(participant: &str, body: &Value) -> String {
    content_hash(&json!([participant, body]))
}

fn review_reply(c: &Ctx, i: MeetingDraft) -> Result<String> {
    let session = session(c, &i.id)?;
    if session.terminal.is_some() || session.review != i.participant || leaving(c, &i.id)? {
        return Err(Error::conflict("Check the participant again before replying."));
    }
    Ok(approval(&session.review, &reply_body(&i.message)?))
}

#[derive(Serialize, JsonSchema)]
struct MeetingReplyResult {
    submitted: bool,
}

async fn reply(c: &Ctx, i: MeetingReply) -> Result<MeetingReplyResult> {
    owner(c)?;
    if !i.confirm_everyone {
        return Err(Error::new(Code::Denied, "Approve this exact reply to everyone in the meeting."));
    }
    let body = reply_body(&i.message)?;
    let s = session(c, &i.id)?;
    if approval(&s.review, &body) != i.review || status(c, &i.id, s).await?.reply_review.is_none() {
        return Err(Error::conflict("Check the participant again before replying."));
    }
    let key = format!("meeting:reply:{}:{}", i.id, content_hash(&body));
    // The kernel returns a confirmed receipt without calling the dispatch closure on a replay.
    let mut submitted = false;
    c.external(
        "meetings.reply",
        &key,
        "Send one reply to everyone in the meeting",
        json!({"meeting":i.id,"to":"everyone"}),
        || {
            submitted = true;
            async {
                match session(c, &i.id) {
                    Ok(s)
                        if s.terminal.is_none()
                            && approval(&s.review, &body) == i.review
                            && matches!(leaving(c, &i.id), Ok(false)) =>
                    {
                        s.api.post(&format!("{}/send_chat_message/", s.bot), Some(body)).await
                    }
                    _ => Dispatch::Rejected(Error::conflict("Check the participant again before replying.")),
                }
            }
        },
    )
    .await?;
    Ok(MeetingReplyResult { submitted })
}

async fn leave(c: &Ctx, id: &str) -> Result<Done> {
    let original = session(c, id)?;
    if original.terminal.is_some() {
        return Err(Error::conflict("This participant has already left the meeting."));
    }
    c.external(
        "meetings.leave",
        &format!("meeting:leave:{id}"),
        "Ask the participant to leave this meeting",
        json!({"meeting":id}),
        || async {
            match session(c, id) {
                Ok(s) if s.terminal.is_none() && original.review == s.review => {
                    s.api.post(&format!("{}/leave_call/", s.bot), None).await
                }
                _ => Dispatch::Rejected(Error::conflict(
                    "Reconnect the original Recall.ai account to check this meeting.",
                )),
            }
        },
    )
    .await?;
    Ok(DONE)
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("meetings.list", "List recent online meetings").ui_only(),
        |c: Ctx, _: Empty| async move { visits(&c) },
    );
    s.ops.add(
        Op::read("meetings.review", "Review a meeting link and account").ui_only(),
        |c: Ctx, i: MeetingRequest| async move { join::review(&c, &i) },
    );
    s.ops.add(
        Op::new(Effect::Spend, "meetings.join", "Join a meeting with Recall.ai").ui_only(),
        |c: Ctx, i: MeetingJoin| async move { join::join(&c, i).await },
    );
    s.ops.add(
        Op::new(Effect::Fetch, "meetings.reconcile", "Verify a missing Recall.ai participant").ui_only(),
        |c: Ctx, i: participant::MeetingReconcile| async move { participant::reconcile(&c, i).await },
    );
    s.ops.add(
        Op::new(Effect::Fetch, "meetings.status", "Check a meeting participant").ui_only(),
        |c: Ctx, i: ById| async move { status(&c, &i.id, session(&c, &i.id)?).await },
    );
    s.ops.add(
        Op::new(Effect::Fetch, "meetings.transcript", "Review meeting captions and speakers").ui_only(),
        |c: Ctx, i: ById| async move {
            let s = session(&c, &i.id)?;
            let data = s.read(&c, &i.id).await?;
            transcript::fetch(&s.api, &data, &s.review).await
        },
    );
    s.ops.add(
        Op::new(Effect::Fetch, "meetings.review_ai", "Review which AI would draft from this meeting")
            .ui_only(),
        |c: Ctx, i: assist::MeetingAiRequest| async move { assist::review(&c, i).await },
    );
    s.ops.add(
        Op::write("meetings.draft_answer", "Draft an answer to a participant’s question")
            .ui_only()
            .timeout(120),
        |c: Ctx, i: assist::MeetingAnswerRequest| async move { assist::answer(&c, i).await },
    );
    s.ops.add(
        Op::write("meetings.summarize", "Draft a private meeting summary").ui_only().timeout(120),
        |c: Ctx, i: assist::MeetingSummaryRequest| async move { assist::summarize(&c, i).await },
    );
    s.ops.add(
        Op::read("meetings.review_reply", "Review one reply to the meeting").ui_only(),
        |c: Ctx, i: MeetingDraft| async move { review_reply(&c, i) },
    );
    s.ops.add(
        Op::new(Effect::Send, "meetings.reply", "Reply to everyone in the meeting").ui_only(),
        |c: Ctx, i: MeetingReply| async move { reply(&c, i).await },
    );
    s.ops.add(
        Op::new(Effect::Send, "meetings.leave", "Leave an online meeting").ui_only(),
        |c: Ctx, i: ById| async move { leave(&c, &i.id).await },
    );
}
