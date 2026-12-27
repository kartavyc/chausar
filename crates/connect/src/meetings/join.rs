//! Reviewing is local. Only a verified end on the last join receipt opens the room again.
use super::{
    MeetingJoin, MeetingRequest, MeetingReview, MeetingVisit, link, owner, participant, recall, visit,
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

fn prepare(c: &Ctx, i: &MeetingRequest) -> Result<Plan> {
    let ws = owner(c)?;
    let link = link::parse(ws, &i.link)?;
    let ((api, binding), last) =
        c.read(|db| Ok((recall::account_in(c, db, &i.connection_id)?, previous(db, ws, &link.room)?)))?;
    // Across accounts and invitation aliases there is only one receipt key for the next
    // visit. Activity's "done" confirms creation, never departure.
    let (key, attempt) = match &last {
        None => (format!("meeting:join:{}:first", link.room), 1),
        Some(r) => match r.state {
            ReceiptState::Sending | ReceiptState::Uncertain => return Err(external::uncertain(r)),
            ReceiptState::NotDone | ReceiptState::Failed => (r.key.clone(), r.attempts + 1),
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
    let body = recall::create(&link.url);
    let request = json!({"room":link.room,"platform":link.platform,"connection_id":i.connection_id,
        "region":api.region,"binding":binding,"everyone_agreed":true,"confirm_cost":true});
    let review = content_hash(&json!([
        "meeting-review-v2",
        key,
        attempt,
        request,
        body,
        last.as_ref().and_then(|r| r.response.as_ref())
    ]));
    Ok(Plan {
        display: MeetingReview { platform: link.platform.into(), region: api.region, review },
        key,
        attempt,
        request,
        body,
    })
}

pub(super) fn review(c: &Ctx, meeting: &MeetingRequest) -> Result<MeetingReview> {
    Ok(prepare(c, meeting)?.display)
}

pub(super) async fn join(c: &Ctx, i: MeetingJoin) -> Result<MeetingVisit> {
    let ws = owner(c)?;
    if !i.everyone_agreed || !i.confirm_cost {
        return Err(Error::new(
            Code::Denied,
            "Get everyone’s permission and approve Recall.ai charges for this meeting.",
        ));
    }
    let mut plan = prepare(c, &i.meeting)?;
    if plan.display.review != i.review {
        return Err(changed());
    }
    // One random marker per dispatch, kept in the intent before posting. A recovered
    // participant must carry this exact marker, even for another visit to the same room.
    let marker = Uuid::new_v4().to_string();
    plan.request["visit"] = json!(marker);
    plan.body["metadata"] = json!({"chausar_visit":marker});
    let receipt = c
        .external(
            "meetings.join",
            &plan.key,
            "Ask Recall.ai to join one meeting and capture captions",
            plan.request.clone(),
            || async {
                // A repair or an owner decision could race the reservation. Recheck the
                // actual reserved attempt before sending any invitation.
                let current = c.read(|db| {
                    let (api, binding) = recall::account_in(c, db, &i.meeting.connection_id)?;
                    let r = previous(db, ws, plan.request["room"].as_str().ok_or_else(changed)?)?
                        .ok_or_else(changed)?;
                    if plan.request["binding"] != binding
                        || r.state != ReceiptState::Sending
                        || r.attempts != plan.attempt
                        || r.request != plan.request
                    {
                        return Err(changed());
                    }
                    Ok(api)
                });
                let Ok(api) = current else { return Dispatch::Rejected(changed()) };
                let result = api.post("", Some(plan.body)).await;
                if let Dispatch::Confirmed(answer) = &result
                    && !matches!(c.read(|db| participant::unused(db, ws, &answer["bot"])), Ok(true))
                {
                    return Dispatch::Unknown("Check the result in Recall.ai before trying again.".into());
                }
                result
            },
        )
        .await?;
    if receipt.request != plan.request {
        return Err(changed());
    }
    visit(&receipt)
}
