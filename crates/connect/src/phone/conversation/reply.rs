use super::{ConversationKey, Grant, Phase, Sessions, access, stale};
use crate::content_hash;
use crate::phone::calls::{self, PhoneCall};
use crate::phone::review::{self, PhoneLanguage};
use crate::phone::{load, lock};
use chausar_kernel::{Code, Ctx, Dispatch, Effect, Error, Facts, Ms, Op, Result, Setup, new_id};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Instant;

#[derive(Serialize, JsonSchema)]
#[serde(tag = "state", rename_all = "snake_case")]
enum ConversationStatus {
    WaitingForConsent,
    WaitingForReply,
    ReplyReady { text: String, remaining_ms: Ms },
}

async fn status(c: Ctx, key: ConversationKey) -> Result<Option<ConversationStatus>> {
    access(&c)?;
    let sessions = Sessions::find(&c.k)?;
    let Ok(grant) = sessions.change(&c, &key, |s| Ok(s.grant.clone())) else { return Ok(None) };
    let status = sessions
        .authorized(&c, &key, &grant, |_, s| {
            Ok(match &s.phase {
                Phase::Dialing | Phase::Finished => None,
                Phase::Consent => Some(ConversationStatus::WaitingForConsent),
                Phase::Listening { .. } => Some(ConversationStatus::WaitingForReply),
                Phase::Reply { text, .. } => Some(ConversationStatus::ReplyReady {
                    text: text.clone(),
                    remaining_ms: (s.deadline.saturating_duration_since(Instant::now()).as_millis() as Ms)
                        .min(s.expires_at - c.k.now())
                        .max(0),
                }),
            })
        })
        .await;
    match status {
        Err(error) if error.code == Code::Conflict => Ok(None),
        result => result,
    }
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ReplyRequest {
    key: ConversationKey,
    message: String,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ReplyReview {
    request: ReplyRequest,
    id: String,
    call_id: String,
    recipient: String,
    language: PhoneLanguage,
}

fn ready(c: &Ctx, key: &ConversationKey) -> Result<(Arc<Sessions>, Grant)> {
    access(c)?;
    let sessions = Sessions::find(&c.k)?;
    let grant = sessions.change(c, key, |s| match s.phase {
        Phase::Reply { .. } => Ok(s.grant.clone()),
        _ => Err(stale()),
    })?;
    Ok((sessions, grant))
}

async fn review(c: Ctx, request: ReplyRequest) -> Result<ReplyReview> {
    if !PhoneLanguage::valid_words(&request.message, 300) {
        return Err(Error::invalid("Enter one line of up to 300 characters for the response."));
    }
    let (sessions, grant) = ready(&c, &request.key)?;
    let review = ReplyReview {
        request,
        id: new_id("phr"),
        call_id: grant.parties.sid.clone(),
        recipient: grant.parties.to.clone(),
        language: grant.message.language.clone(),
    };
    sessions
        .authorized(&c, &review.request.key, &grant, |_, s| {
            let Phase::Reply { review_hash, .. } = &mut s.phase else { return Err(stale()) };
            *review_hash = Some(content_hash(&json!(review)));
            Ok(())
        })
        .await?;
    Ok(review)
}

async fn answer(c: Ctx, review: ReplyReview) -> Result<PhoneCall> {
    let ws = access(&c)?;
    let _guard = lock(&c).await?;
    let key = &review.request.key;
    let (sessions, grant) = ready(&c, key)?;
    let digest = content_hash(&json!(review));
    let matches_review =
        |phase: &Phase| matches!(phase, Phase::Reply { review_hash: Some(hash), .. } if hash == &digest);
    sessions
        .authorized(&c, key, &grant, |_, s| matches_review(&s.phase).then_some(()).ok_or_else(stale))
        .await?;
    if calls::unresolved(&c)? {
        return Err(calls::uncertain());
    }
    let (line, api) = load(&c, &key.line_id)?;
    let call = calls::checked(&c, &line, &api, &grant.parties).await?;
    if call.incoming || call.status != "in-progress" {
        sessions.forget(ws, key);
        return Err(stale());
    }
    let xml = format!("<Response>{}<Hangup/></Response>", review.language.say(&review.request.message));
    let request = api.post(Some(&grant.parties.sid), &[("Twiml", xml.as_str())])?;
    let receipt = c
        .external(
            "phone.reply",
            &format!("phone.reply:{}", grant.parties.sid),
            "One reviewed response on a live phone call",
            json!({"parties":grant.parties, "content":content_hash(&json!(review.request.message))}),
            || async {
                let result =
                    review::dispatch(&c, &grant.message, request, &line, &grant.parties, |tx, id, post| {
                        if id != grant.consent_id {
                            return Err(stale());
                        }
                        sessions.change(&c, key, |s| {
                            if !matches_review(&s.phase) || !s.proves_call(tx, ws, &grant.parties.sid)? {
                                return Err(stale());
                            }
                            post.try_send()?;
                            if post.complete() {
                                s.phase = Phase::Finished;
                            }
                            Ok(())
                        })?;
                        if post.complete() {
                            sessions.forget(ws, key);
                        }
                        Ok(())
                    })
                    .await;
                if !matches!(result, Dispatch::Rejected(_)) || !c.cancel.is_cancelled() {
                    sessions.forget(ws, key);
                }
                result
            },
        )
        .await?;
    serde_json::from_value(receipt.response.ok_or_else(stale)?).map_err(|_| stale())
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(Op::read("phone.conversation_status", "See the private caller reply").ui_only(), status);
    s.ops.add(Op::write("phone.reply_review", "Review one exact response to the caller").ui_only(), review);
    s.ops.add(
        Op::new(Effect::Send, "phone.reply", "Speak the reviewed response on this call").ui_only().facts(
            |v: &Value| Facts {
                recipient: v["recipient"].as_str().map(Into::into),
                connector: Some("twilio".into()),
                object_id: v["call_id"].as_str().map(Into::into),
                content: Some(content_hash(v)),
                ..Default::default()
            },
        ),
        answer,
    );
}
