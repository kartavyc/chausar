//! Reviewing is local. Only a verified end on the last join receipt opens the room again.
use super::{
    MeetingJoin, MeetingRequest, MeetingReview, MeetingVisit, link, owner, participant, recall, streaming,
    visit,
};
use crate::content_hash;
use chausar_kernel::{
    Code, Ctx, Dispatch, Error, Receipt, Result,
    external::{self, ReceiptState},
    rusqlite::Connection,
};
use serde_json::{Value, json};
use uuid::Uuid;

fn previous(db: &Connection, ws: &str, room: &str) -> Result<Option<Receipt>> {
    use chausar_kernel::rusqlite::OptionalExtension;
    // Receipts are inserted in visit order, even when the clock moves backwards. Include
    // failed and owner-cleared attempts so the old review cannot be replayed after either.
    let id = db
        .query_row(
            "SELECT id FROM receipts WHERE workspace_id=? AND tool='meetings.join'
             AND json_extract(request,'$.room')=? ORDER BY rowid DESC LIMIT 1",
            [ws, room],
            |r| r.get::<_, String>(0),
        )
        .optional()?;
    id.map(|id| external::get(db, &id)).transpose()
}

struct Plan {
    display: MeetingReview,
    key: String,
    attempt: u32,
    request: Value,
    body: Value,
}

fn changed() -> Error {
    Error::conflict("The meeting or account changed. Review the link again.")
}

fn prepare(c: &Ctx, i: &MeetingRequest, live_captions: bool) -> Result<Plan> {
    let ws = c.workspace()?;
    let stream = c.k.ext::<streaming::Streaming>();
    let link = link::parse(ws, &i.link)?;
    let chat_available = stream.is_some() && live_captions && link.platform == "Google Meet";
    if i.chat_mentions && !chat_available {
        return Err(changed());
    }
    let ((api, binding), last, revision) = c.read(|db| {
        let revision = if live_captions {
            Some(streaming::workspace_revision(db, ws)?.ok_or_else(changed)?)
        } else {
            None
        };
        Ok((recall::account_in(c, db, &i.connection_id)?, previous(db, ws, &link.room)?, revision))
    })?;
    // Across accounts and invitation aliases there is only one receipt key for the next
    // visit. Activity's "done" confirms creation, never departure.
    let (key, attempt) = match &last {
        None => (format!("meeting:join:{}:first", link.room), 1),
        Some(r) => match r.state {
            ReceiptState::Sending | ReceiptState::Uncertain => return Err(external::uncertain(r)),
            ReceiptState::NotDone | ReceiptState::Failed if r.request.get("grant").is_none() => {
                (r.key.clone(), r.attempts + 1)
            }
            ReceiptState::NotDone | ReceiptState::Failed => {
                (format!("meeting:join:{}:{}", link.room, r.id), 1)
            }
            ReceiptState::Confirmed if participant::terminal(r).is_some() => {
                (format!("meeting:join:{}:{}", link.room, r.id), 1)
            }
            ReceiptState::Confirmed => {
                return Err(Error::conflict(
                    "A participant was already requested for this room. Check its status first.",
                ));
            }
        },
    };
    let mut body = recall::create(&link.url);
    let mut request = json!({"room":link.room,"platform":link.platform,"connection_id":i.connection_id,
        "region":api.region,"binding":binding,"everyone_agreed":true,"confirm_cost":true});
    if let Some(revision) = revision {
        stream
            .as_ref()
            .ok_or_else(|| Error::unavailable("Live captions are not set up on this server."))?
            .configure(&mut request, &mut body, revision);
        if i.chat_mentions {
            streaming::subscribe_chat(&mut request, &mut body);
        }
    }
    let review = content_hash(&json!([
        "meeting-review-v2",
        key,
        attempt,
        request,
        body,
        last.as_ref().and_then(|r| r.response.as_ref())
    ]));
    Ok(Plan {
        display: MeetingReview {
            platform: link.platform.into(),
            region: api.region,
            review,
            live_captions_available: stream.is_some(),
            chat_mentions_available: chat_available,
        },
        key,
        attempt,
        request,
        body,
    })
}

pub(super) fn review(c: &Ctx, meeting: &MeetingRequest) -> Result<MeetingReview> {
    owner(c)?;
    Ok(prepare(c, meeting, meeting.live_captions)?.display)
}

pub(super) async fn join(c: &Ctx, i: MeetingJoin) -> Result<MeetingVisit> {
    owner(c)?;
    if !i.everyone_agreed || !i.confirm_cost || i.meeting.chat_mentions && !i.everyone_agreed_chat {
        return Err(Error::new(
            Code::Denied,
            "Get everyone’s permission and approve Recall.ai charges for this meeting.",
        ));
    }
    if i.meeting.live_captions && (!i.everyone_agreed_live_captions || !i.confirm_live_captions_cost) {
        return Err(Error::new(
            Code::Denied,
            "Get everyone’s permission for Recall.ai to process meeting audio and approve any additional live transcription charges.",
        ));
    }
    let plan = prepare(c, &i.meeting, i.meeting.live_captions)?;
    if plan.display.review != i.review {
        return Err(changed());
    }
    dispatch(c, &i.meeting, plan, |_, _| Ok(())).await
}

/// Only the calendar job calls this, after verifying the owner's exact grant
/// against the original calendar. The same participant and receipt rules apply.
pub(crate) async fn scheduled(
    c: &Ctx,
    meeting: &MeetingRequest,
    occurrence: &str,
    starts_at: i64,
    grant: &str,
    guard: impl Fn(&Connection) -> Result<()> + Send,
) -> Result<MeetingVisit> {
    let mut plan = prepare(c, meeting, false)?;
    let ws = c.workspace()?;
    let room = link::parse(ws, &meeting.link)?.room;
    let unused = move |db: &Connection, except: &str| -> Result<()> {
        guard(db)?;
        if scheduled_taken(db, ws, occurrence, &room, starts_at, except)? {
            return Err(Error::conflict("This calendar meeting was already requested."));
        }
        Ok(())
    };
    c.read(|db| unused(db, ""))?;
    plan.request["occurrence"] = json!(occurrence);
    plan.request["starts_at"] = json!(starts_at);
    plan.request["grant"] = json!(grant);
    plan.request["notice_given"] = json!(true);
    plan.request["approve_invite"] = json!(true);
    dispatch(c, meeting, plan, move |db, r| unused(db, &r.id)).await
}

pub(crate) fn scheduled_taken(
    db: &Connection,
    ws: &str,
    occurrence: &str,
    room: &str,
    starts_at: i64,
    except: &str,
) -> Result<bool> {
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM receipts WHERE workspace_id=?1 AND tool='meetings.join'
              AND id<>?2 AND (json_extract(request,'$.occurrence')=?3
                OR (json_extract(request,'$.room')=?4 AND json_extract(request,'$.starts_at')=?5)))",
        chausar_kernel::rusqlite::params![ws, except, occurrence, room, starts_at],
        |r| r.get(0),
    )?)
}

async fn dispatch(
    c: &Ctx,
    meeting: &MeetingRequest,
    mut plan: Plan,
    guard: impl FnOnce(&Connection, &Receipt) -> Result<()> + Send,
) -> Result<MeetingVisit> {
    let ws = c.workspace()?;
    // One random marker per dispatch, kept in the intent before posting. A recovered
    // participant must carry this exact marker, even for another visit to the same room.
    let marker = Uuid::new_v4().to_string();
    plan.request["visit"] = json!(marker);
    streaming::reserve(&mut plan.request, c.k.now());
    plan.body["metadata"] = json!({"chausar_visit":marker});
    let summary = if meeting.chat_mentions {
        "Ask Recall.ai to join one meeting and share live captions and chat, with additional charges possible"
    } else if plan.request.get("streaming").is_some() {
        "Ask Recall.ai to join one meeting and process its audio for live captions, with additional charges possible"
    } else {
        "Ask Recall.ai to join one meeting and capture captions"
    };
    let receipt = c
        .external("meetings.join", &plan.key, summary, plan.request.clone(), || async {
            // A repair or an owner decision could race the reservation. Recheck the
            // actual reserved attempt before sending any invitation.
            let current = c.read(|db| {
                let (api, binding) = recall::account_in(c, db, &meeting.connection_id)?;
                let r = previous(db, ws, plan.request["room"].as_str().ok_or_else(changed)?)?
                    .ok_or_else(changed)?;
                if plan.request["binding"] != binding
                    || r.state != ReceiptState::Sending
                    || r.attempts != plan.attempt
                    || r.request != plan.request
                    || streaming::selected(&r)
                        && !streaming::current_grant(db, ws, &r.request["streaming"], c.k.now())?
                {
                    return Err(changed());
                }
                guard(db, &r)?;
                Ok((api, r.id))
            });
            let Ok((api, id)) = current else { return Dispatch::Rejected(changed()) };
            let mut body = plan.body;
            streaming::bind_callback(&plan.request, &mut body, &id, &marker);
            let result = api.post("", Some(body)).await;
            if let Dispatch::Confirmed(answer) = &result
                && !matches!(c.read(|db| participant::unused(db, ws, &answer["bot"])), Ok(true))
            {
                return Dispatch::Unknown("Check the result in Recall.ai before trying again.".into());
            }
            result
        })
        .await?;
    // An explicit stop can race the provider's create response. Preserve the original
    // request and return the exact visit so the owner can still ask the bot to leave.
    let mut dispatched = receipt.request.clone();
    if let Some(fields) = dispatched.as_object_mut() {
        fields.remove("streaming_revoked");
    }
    if dispatched != plan.request {
        return Err(changed());
    }
    visit(&receipt)
}
