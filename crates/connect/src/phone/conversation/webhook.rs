use super::{ConversationKey, Phase, Prompts, REVIEW_TIME, Sessions, stale};
use crate::phone::receipt_recovery::{self, Callback, CallbackProof, PATH};
use crate::phone::review::{PhoneLanguage, PhoneReview};
use crate::phone::{PhoneLine, changed};
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use chausar_kernel::{Actor, Ctx, Kernel, Result};
use std::time::{Duration, Instant};

const HANGUP: &str = "<Response><Hangup/></Response>";
const WAIT: &str = r#"<Response><Pause length="25"/><Hangup/></Response>"#;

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
        .find(|(_, s)| s.matches(&key) && s.grant.matches(event))
        .map(|(ws, _)| ws.clone())
        .ok_or_else(stale)?;
    // The reviewed grant supplies the workspace and parties. The webhook can
    // read their current consent but cannot choose an operation or its input.
    let c = k.ctx(Actor::Owner, Some(&ws));
    let grant = sessions.change(&c, &key, |session| match (step, &session.phase) {
        ("consent", Phase::Consent) | ("reply", Phase::Listening) => Ok(session.grant.clone()),
        _ => Err(stale()),
    })?;
    if let Err(error) = grant.allowed(&c).await {
        sessions.forget(&ws, &key);
        return Err(error);
    }
    let (Ok(digits), Ok(speech)) = (field(body, "Digits"), field(body, "SpeechResult")) else {
        sessions.forget(&ws, &key);
        return Err(changed());
    };
    if step == "consent" {
        if digits.as_deref() != Some("1") || speech.is_some() {
            sessions.forget(&ws, &key);
            return Ok(xml(HANGUP));
        }
        let xml = xml(listen(&c, &key, &grant)?);
        sessions.change(&c, &key, |s| {
            if !matches!(s.phase, Phase::Consent) {
                return Err(stale());
            }
            s.phase = Phase::Listening;
            Ok(())
        })?;
        return Ok(xml);
    }

    let Some(text) = speech.as_deref().map(str::trim).filter(|text| {
        digits.is_none() && !text.contains('\u{fffd}') && PhoneLanguage::valid_words(text, 600)
    }) else {
        sessions.forget(&ws, &key);
        return Ok(xml(HANGUP));
    };
    let deadline = sessions.change(&c, &key, |s| {
        if !matches!(s.phase, Phase::Listening) {
            return Err(stale());
        }
        s.phase = Phase::Reply { text: text.to_owned(), review_hash: None };
        let deadline = Instant::now() + Duration::from_millis(REVIEW_TIME as u64);
        s.deadline = s.deadline.min(deadline);
        s.expires_at = s.expires_at.min(k.now() + REVIEW_TIME);
        Ok(s.deadline)
    })?;
    sessions.expire(deadline);
    Ok(xml(WAIT))
}

pub(in crate::phone) fn routes(k: &Kernel) -> axum::Router {
    axum::Router::new()
        .route(&format!("{PATH}/{{line}}/{{review}}/{{step}}"), axum::routing::post(receive))
        .layer(DefaultBodyLimit::max(8192))
        .with_state(k.clone())
}
