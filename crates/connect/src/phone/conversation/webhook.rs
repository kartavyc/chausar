use super::{ConversationKey, Phase, Prompts, REVIEW_TIME, Sessions, stale};
use crate::phone::receipt_recovery::{self, Callback, CallbackProof, PATH};
use crate::phone::review::{PhoneLanguage, PhoneReview};
use crate::phone::{PhoneLine, changed};
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use chausar_kernel::{Actor, Ctx, Kernel, Result};
use sha2::{Digest, Sha256};
use std::time::{Duration, Instant};

const HANGUP: &str = "<Response><Hangup/></Response>";
const WAIT: &str = r#"<Response><Pause length="25"/><Hangup/></Response>"#;
const PROOF_WAIT: Duration = Duration::from_secs(1);

pub(in crate::phone) fn opening(
    c: &Ctx,
    line: &PhoneLine,
    review: &PhoneReview,
    spoken: &str,
    prompts: &Prompts,
) -> Result<String> {
    let origin = review.callback_origin.as_deref().ok_or_else(super::no_callback)?;
    let url = receipt_recovery::callback(c, line, origin, &format!("{}/consent", review.review_id))?;
    let disclosure = review.request.language.say(&prompts.disclosure);
    let opt_in = review.request.language.say(&prompts.opt_in);
    Ok(format!(
        r#"<Response>{spoken}{disclosure}<Gather input="dtmf" numDigits="1" timeout="5" actionOnEmptyResult="true" action="{url}" method="POST">{opt_in}</Gather><Hangup/></Response>"#
    ))
}

fn listen(c: &Ctx, key: &ConversationKey, grant: &super::Grant) -> Result<String> {
    let url = receipt_recovery::callback(c, &grant.line, &grant.origin, &format!("{}/reply", key.review_id))?;
    let voice = &grant.message.language;
    let prompt = voice.say(&super::prompts(voice).listen);
    let language = match voice {
        PhoneLanguage::English => "en-US",
        PhoneLanguage::Hindi => "hi-IN",
    };
    Ok(format!(
        r#"<Response><Gather input="speech" language="{language}" timeout="5" speechTimeout="auto" actionOnEmptyResult="true" action="{url}" method="POST">{prompt}</Gather><Hangup/></Response>"#
    ))
}

fn field<'a>(body: &'a [u8], name: &str) -> Result<Option<std::borrow::Cow<'a, str>>> {
    let mut fields = url::form_urlencoded::parse(body).filter(|(key, _)| key == name);
    let value = fields.next().map(|(_, value)| value);
    if fields.next().is_some() {
        return Err(changed());
    }
    Ok(value)
}

fn xml(body: impl IntoResponse) -> Response {
    ([(header::CONTENT_TYPE, "text/xml; charset=utf-8"), (header::CACHE_CONTROL, "no-store")], body)
        .into_response()
}

async fn await_dial_proof(
    c: &Ctx,
    sessions: &Sessions,
    key: &ConversationKey,
    event: &Callback,
) -> Result<()> {
    let ws = c.workspace()?;
    // Gather and the initiated callback are independent provider requests.
    // Give the receipt a short window to acquire its independent SID evidence.
    tokio::time::timeout(PROOF_WAIT, async {
        loop {
            let proved = sessions.change(c, key, |s| {
                if !s.grant.callback_matches(event) {
                    return Err(stale());
                }
                c.read(|db| s.proved_call(db, ws))
            })?;
            if let Some(sid) = proved {
                return if sid == event.call { Ok(()) } else { Err(stale()) };
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .map_err(|_| stale())?
}

async fn receive(
    State(k): State<Kernel>,
    Path((line, review, step)): Path<(String, String, String)>,
    Query(auth): Query<CallbackProof>,
    body: Bytes,
) -> Response {
    if !matches!(step.as_str(), "consent" | "reply")
        || !receipt_recovery::id(&line, "phl_")
        || !receipt_recovery::id(&review, "phr_")
        || !receipt_recovery::authentic(&k, &line, &format!("{review}/{step}"), &auth.proof)
    {
        return StatusCode::FORBIDDEN.into_response();
    }
    let Some(event) = Callback::parse(&body) else { return StatusCode::BAD_REQUEST.into_response() };
    match gather(&k, ConversationKey { line_id: line, review_id: review }, &step, &event, &body).await {
        Ok(response) => response,
        Err(_) => xml(HANGUP),
    }
}

async fn gather(
    k: &Kernel,
    key: ConversationKey,
    step: &str,
    event: &Callback,
    body: &[u8],
) -> Result<Response> {
    let sessions = Sessions::find(k)?;
    let ws = sessions
        .lock()?
        .iter()
        .find(|(_, s)| s.matches(&key) && s.grant.callback_matches(event))
        .map(|(ws, _)| ws.clone())
        .ok_or_else(stale)?;
    // The reviewed grant supplies the workspace and parties. The webhook can
    // read their current consent but cannot choose an operation or its input.
    let c = k.ctx(Actor::Owner, Some(&ws));
    let grant = sessions.change(&c, &key, |s| Ok(s.grant.clone()))?;
    if step == "consent" && grant.parties.sid.is_empty() {
        await_dial_proof(&c, &sessions, &key, event).await?;
    }
    let fingerprint: [u8; 32] = Sha256::digest(body).into();
    let (response, deadline) = sessions
        .authorized(&c, &key, &grant, |tx, s| {
            if !s.grant.callback_matches(event) {
                return Err(stale());
            }
            match (step, &s.phase) {
                ("consent", Phase::Listening { consent }) if *consent == fingerprint => {
                    return Ok((listen(&c, &key, &s.grant)?, None));
                }
                ("reply", Phase::Reply { speech, .. }) if *speech == fingerprint => {
                    return Ok((WAIT.into(), None));
                }
                ("consent", Phase::Dialing | Phase::Consent) => {
                    if s.grant.parties.sid.is_empty() && !s.proves_call(tx, &ws, &event.call)? {
                        return Err(stale());
                    }
                }
                ("reply", Phase::Listening { .. }) => {}
                _ => return Err(stale()),
            }

            if let (Ok(digits), Ok(speech)) = (field(body, "Digits"), field(body, "SpeechResult")) {
                if step == "consent" && digits.as_deref() == Some("1") && speech.is_none() {
                    let response = listen(&c, &key, &s.grant)?;
                    s.grant.parties.sid.clone_from(&event.call);
                    s.phase = Phase::Listening { consent: fingerprint };
                    return Ok((response, None));
                }
                if step == "reply"
                    && digits.is_none()
                    && let Some(text) = speech
                        .as_deref()
                        .map(str::trim)
                        .filter(|text| !text.contains('\u{fffd}') && PhoneLanguage::valid_words(text, 600))
                {
                    s.phase = Phase::Reply { text: text.into(), speech: fingerprint, review_hash: None };
                    let deadline = Instant::now() + Duration::from_millis(REVIEW_TIME as u64);
                    s.deadline = s.deadline.min(deadline);
                    s.expires_at = s.expires_at.min(k.now() + REVIEW_TIME);
                    return Ok((WAIT.into(), Some(s.deadline)));
                }
            }
            s.phase = Phase::Finished;
            Ok((HANGUP.into(), None))
        })
        .await?;
    if let Some(deadline) = deadline {
        sessions.expire(deadline);
    }
    if response == HANGUP {
        sessions.forget(&ws, &key);
    }
    Ok(xml(response))
}

pub(in crate::phone) fn routes(k: &Kernel) -> axum::Router {
    axum::Router::new()
        .route(&format!("{PATH}/{{line}}/{{review}}/{{step}}"), axum::routing::post(receive))
        .layer(DefaultBodyLimit::max(8192))
        .with_state(k.clone())
}
