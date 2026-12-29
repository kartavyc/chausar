//! A participant belongs to its join receipt. The provider owns the live state, read on
//! demand. Closing a window never creates a new bot or loses the reference to the old one.
mod assist;
pub(crate) mod join;
pub(crate) mod link;
mod live;
mod participant;
pub(crate) mod recall;
mod reply;
pub(crate) mod streaming;
mod transcript;

use participant::{Session, session};
pub(crate) use recall::connector;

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
    /// Ask Recall to process meeting audio for short-lived live captions.
    #[serde(default)]
    pub live_captions: bool,
    /// Subscribe to public mentions during a manually reviewed real-time Google Meet visit.
    #[serde(default)]
    pub chat_mentions: bool,
}

#[derive(Serialize, JsonSchema)]
struct MeetingReview {
    platform: String,
    region: String,
    review: String,
    live_captions_available: bool,
    chat_mentions_available: bool,
}

#[derive(Deserialize, JsonSchema)]
struct MeetingJoin {
    meeting: MeetingRequest,
    review: String,
    everyone_agreed: bool,
    confirm_cost: bool,
    #[serde(default)]
    everyone_agreed_live_captions: bool,
    #[serde(default)]
    confirm_live_captions_cost: bool,
    #[serde(default)]
    everyone_agreed_chat: bool,
}

#[derive(Serialize, JsonSchema)]
pub(crate) struct MeetingVisit {
    id: String,
    platform: String,
    connection_id: String,
    requested_at: Ms,
    bot: Option<String>,
    terminal: Option<MeetingPhase>,
    live_captions: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    chat_mentions: bool,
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
        live_captions: streaming::selected(r),
        chat_mentions: streaming::chat_enabled(r),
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
    live_captions: bool,
    leave_requested: bool,
    can_leave: bool,
    reply_review: Option<String>,
}

fn departure(db: &chausar_kernel::rusqlite::Connection, ws: &str, id: &str) -> Result<(u32, bool)> {
    use chausar_kernel::rusqlite::OptionalExtension;
    Ok(db
        .query_row(
            "SELECT attempts, state IN ('sending','confirmed','uncertain') FROM receipts
         WHERE workspace_id=? AND key=? AND tool='meetings.leave'",
            params![ws, format!("meeting:leave:{id}")],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?
        .unwrap_or_default())
}

fn leaving(c: &Ctx, id: &str) -> Result<bool> {
    let ws = owner(c)?;
    c.read(|db| Ok(departure(db, ws, id)?.1))
}

async fn status(c: &Ctx, id: &str, s: Session) -> Result<MeetingStatus> {
    let bot = s.read(c, id).await?;
    let phase = phase(&bot);
    let leave_requested = leaving(c, id)?;
    let can_leave = !phase.ended() && !leave_requested;
    let reply_review = (can_leave && matches!(phase, MeetingPhase::InCall | MeetingPhase::Recording))
        .then(|| s.review.clone());
    let captions = if s.live_captions {
        if can_leave {
            streaming::snapshot(c, id, &s.review, phase)?.live.unwrap_or(transcript::MeetingCaptions::Pending)
        } else {
            transcript::MeetingCaptions::Unavailable
        }
    } else {
        transcript::captions(
            &bot,
            matches!(phase, MeetingPhase::Finished | MeetingPhase::Failed | MeetingPhase::Expired),
        )
    };
    Ok(MeetingStatus {
        phase,
        captions,
        live_captions: s.live_captions,
        leave_requested,
        can_leave,
        reply_review,
    })
}

async fn leave(c: &Ctx, id: &str) -> Result<Done> {
    let original = session(c, id)?;
    if original.terminal.is_some() {
        return Err(Error::conflict("This participant has already left the meeting."));
    }
    if original.live_captions {
        streaming::revoke(c, id)?;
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
    let replies = reply::register(s);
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
        |c: Ctx, i: transcript::MeetingTranscriptRequest| async move { transcript::review(&c, i).await },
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
        move |c: Ctx, i: assist::MeetingAnswerRequest| {
            let replies = replies.clone();
            async move { assist::answer(&c, &replies, i).await }
        },
    );
    s.ops.add(
        Op::write("meetings.summarize", "Draft a private meeting summary").ui_only().timeout(120),
        |c: Ctx, i: assist::MeetingSummaryRequest| async move { assist::summarize(&c, i).await },
    );
    s.ops.add(
        Op::write("meetings.revoke_live_captions", "Stop sharing live captions with Chausar").ui_only(),
        |c: Ctx, i: ById| async move { streaming::revoke(&c, &i.id) },
    );
    s.ops.add(
        Op::new(Effect::Send, "meetings.leave", "Leave an online meeting").ui_only(),
        |c: Ctx, i: ById| async move { leave(&c, &i.id).await },
    );
}
