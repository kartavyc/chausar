//! Twilio's per-call callback proves which create request owns a SID. The receipt
//! keeps that evidence across restarts. Only an explicit check can settle it.
use super::{PhoneLine, calls::PhoneCall, changed, number, owner, sid, token_name, twilio::Api};
use crate::Hub;
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::StatusCode;
use chausar_kernel::rusqlite::{Connection, OptionalExtension, params};
use chausar_kernel::{Code, Ctx, Error, Kernel, Ms, Result, external};
use hmac::{Hmac, KeyInit, Mac};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::Sha256;

pub(super) const PATH: &str = "/hooks/connect/phone";

// This engine must serve PATH on the configured HTTPS origin. Proxies in front
// of the engine must keep callback query strings out of their access logs.
pub(super) fn origin(c: &Ctx) -> Option<String> {
    let raw =
        c.k.ext::<Hub>()
            .and_then(|h| h.base_override("phone_callback_origin"))
            .or_else(|| std::env::var("CHAUSAR_PHONE_CALLBACK_ORIGIN").ok())?;
    let url = url::Url::parse(&raw).ok()?;
    (url.scheme() == "https"
        && url.domain().is_some_and(|host| host.contains('.'))
        && url.username().is_empty()
        && url.password().is_none()
        && url.path() == "/"
        && url.query().is_none()
        && url.fragment().is_none())
    .then(|| url.origin().ascii_serialization())
}

fn tag(k: &Kernel, line: &str, review: &str) -> Result<Hmac<Sha256>> {
    let token = k.vault().get(&token_name(line))?.ok_or_else(changed)?;
    let mut mac = Hmac::<Sha256>::new_from_slice(token.expose().as_bytes()).expect("HMAC accepts any key");
    mac.update(format!("chausar phone callback v1\n{line}\n{review}").as_bytes());
    Ok(mac)
}

pub(super) fn callback(c: &Ctx, l: &PhoneLine, origin: &str, review: &str) -> Result<String> {
    let proof = hex::encode(tag(&c.k, &l.id, review)?.finalize().into_bytes());
    // The bearer proof goes only to Twilio as part of the reviewed create request.
    // Never keep the URL, the bearer proof or the raw webhook body in a receipt.
    Ok(format!("{origin}{PATH}/{}/{review}?proof={proof}", l.id))
}

pub(super) fn authentic(k: &Kernel, line: &str, path: &str, proof: &str) -> bool {
    proof.len() == 64
        && hex::decode(proof)
            .is_ok_and(|proof| tag(k, line, path).is_ok_and(|mac| mac.verify_slice(&proof).is_ok()))
}

#[derive(Deserialize)]
pub(super) struct CallbackProof {
    pub proof: String,
}

pub(super) fn id(s: &str, prefix: &str) -> bool {
    s.strip_prefix(prefix)
        .is_some_and(|suffix| suffix.len() == 32 && suffix.bytes().all(|b| b.is_ascii_hexdigit()))
}

async fn receive(
    State(k): State<Kernel>,
    Path((line, review)): Path<(String, String)>,
    Query(auth): Query<CallbackProof>,
    body: Bytes,
) -> StatusCode {
    if !id(&line, "phl_") || !id(&review, "phr_") || !authentic(&k, &line, &review, &auth.proof) {
        return StatusCode::FORBIDDEN;
    }
    let Some(event) = Callback::parse(&body) else { return StatusCode::BAD_REQUEST };
    if url::form_urlencoded::parse(&body).any(|(key, value)| {
        key == "CallStatus"
            && matches!(value.as_ref(), "completed" | "busy" | "failed" | "canceled" | "no-answer")
    }) {
        super::conversation::completed(&k, &line, &review, &event);
    }
    match k.db().write_as("phone.callback", |tx| {
        // The line row also ties the receipt to the current workspace and account.
        // A callback can arrive before the REST response, or long after a restart.
        let row: Option<(String, Option<String>)> = tx
            .query_row(
                "SELECT r.id, r.response FROM receipts r JOIN phone_lines l ON l.workspace_id=r.workspace_id
              WHERE l.id=? AND l.account=? AND l.number=? AND r.tool='phone.speak'
                AND r.state IN ('sending','uncertain') AND r.key LIKE 'verified:phone.speak:%'
                AND json_extract(r.request,'$.line_id')=l.id AND json_extract(r.request,'$.from')=l.number
                AND json_extract(r.request,'$.incoming_sid') IS NULL
                AND json_extract(r.request,'$.to')=? AND json_extract(r.request,'$.callback_review')=?",
                params![line, event.account, event.from, event.to, review],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        if let Some((receipt, response)) = row {
            let evidence = match response {
                None => json!({"callback_sid": event.call}),
                Some(raw)
                    if serde_json::from_str::<Value>(&raw).is_ok_and(|v| v["callback_sid"] == event.call) =>
                {
                    return Ok(());
                }
                Some(_) => json!({"callback_conflict": true}),
            };
            tx.execute("UPDATE receipts SET response=? WHERE id=?", params![evidence.to_string(), receipt])?;
        }
        Ok(())
    }) {
        Ok(()) => StatusCode::NO_CONTENT,
        Err(_) => StatusCode::SERVICE_UNAVAILABLE,
    }
}

pub(crate) fn routes(k: &Kernel) -> axum::Router {
    axum::Router::new()
        .route(&format!("{PATH}/{{line}}/{{review}}"), axum::routing::post(receive))
        .layer(DefaultBodyLimit::max(8192))
        .with_state(k.clone())
}

#[derive(Default)]
pub(super) struct Callback {
    pub account: String,
    pub call: String,
    pub from: String,
    pub to: String,
}

impl Callback {
    pub fn parse(body: &[u8]) -> Option<Self> {
        let mut event = Self::default();
        for (key, value) in url::form_urlencoded::parse(body) {
            let target = match key.as_ref() {
                "AccountSid" => &mut event.account,
                "CallSid" => &mut event.call,
                "From" => &mut event.from,
                "To" => &mut event.to,
                _ => continue,
            };
            if !target.is_empty() || value.is_empty() {
                return None;
            }
            *target = value.into_owned();
        }
        (sid(&event.account, "AC") && sid(&event.call, "CA") && number(&event.from) && number(&event.to))
            .then_some(event)
    }
}

#[derive(Serialize, JsonSchema)]
pub(super) struct RecoveryOffer {
    id: String,
    created_at: Ms,
    proof: Proof,
}

#[derive(Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Proof {
    Unavailable,
    Waiting,
    Ambiguous,
    Ready,
}

pub(super) fn offers(c: &Ctx, l: &PhoneLine) -> Result<Vec<RecoveryOffer>> {
    let ws = owner(c)?;
    c.read(|db| {
        let mut q = db.prepare(
            "SELECT id, created_at, request, response FROM receipts WHERE workspace_id=? AND tool='phone.speak'
              AND state='uncertain' AND json_extract(request,'$.line_id')=?
              AND json_extract(request,'$.from')=? AND json_extract(request,'$.incoming_sid') IS NULL
              AND json_type(request,'$.to')='text' ORDER BY created_at DESC, id LIMIT 10",
        )?;
        let rows = q.query_map(params![ws, l.id, l.number], |r| {
            let request: String = r.get(2)?;
            let evidence: Option<String> = r.get(3)?;
            let request: Value = serde_json::from_str(&request).unwrap_or_default();
            let evidence: Value = evidence.and_then(|raw| serde_json::from_str(&raw).ok()).unwrap_or_default();
            let proof = if request["callback_review"].is_null() { Proof::Unavailable }
            else if evidence["callback_conflict"] == true { Proof::Ambiguous }
            else if callback_sid(&evidence).is_some() { Proof::Ready }
            else { Proof::Waiting };
            Ok(RecoveryOffer { id: r.get(0)?, created_at: r.get(1)?, proof })
        })?;
        Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
    })
}

fn callback_sid(response: &Value) -> Option<&str> {
    response["callback_sid"].as_str().filter(|s| sid(s, "CA"))
}

fn pending(db: &Connection, ws: &str, l: &PhoneLine, receipt_id: &str) -> Result<external::Receipt> {
    let r =
        external::get(db, receipt_id).map_err(|e| if e.code == Code::NotFound { changed() } else { e })?;
    if r.workspace_id.as_deref() != Some(ws)
        || r.tool != "phone.speak"
        || !r.key.starts_with("verified:phone.speak:")
        || r.state != external::ReceiptState::Uncertain
        || r.request["line_id"] != l.id
        || r.request["from"] != l.number
        || !r.request["incoming_sid"].is_null()
        || !r.request["callback_review"].as_str().is_some_and(|s| id(s, "phr_"))
        || !r.request["to"].as_str().is_some_and(number)
    {
        return Err(changed());
    }
    Ok(r)
}

fn no_proof() -> Error {
    Error::new(Code::Uncertain, "Twilio has not proved which call belongs to this receipt.")
}

pub(super) async fn reconcile(c: &Ctx, l: &PhoneLine, api: &Api, id: &str) -> Result<PhoneCall> {
    let ws = owner(c)?;
    let r = c.read(|db| pending(db, ws, l, id))?;
    let call_sid = r.response.as_ref().and_then(callback_sid).ok_or_else(no_proof)?;
    let to = r.request["to"].as_str().ok_or_else(changed)?;
    if c.k.is_forgotten(ws, &[to.to_owned()], None)?[0] {
        return Err(changed());
    }
    let row = api.fetch(call_sid).await?;
    let call = PhoneCall::parse(l, &row)
        .filter(|v| !v.incoming && v.parties.sid == call_sid && v.parties.to == to)
        .ok_or_else(no_proof)?;
    if c.k.is_forgotten(ws, &[to.to_owned()], None)?[0] || super::line(c)?.as_ref() != Some(l) {
        return Err(changed());
    }
    c.write(|tx| {
        let current = pending(tx, ws, l, id)?;
        if r.request != current.request || r.response != current.response || r.attempts != current.attempts {
            return Err(no_proof());
        }
        let claimed: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM receipts WHERE workspace_id=? AND tool='phone.speak' AND id!=?
              AND ((state='confirmed' AND json_extract(response,'$.parties.sid')=?)
                OR (state IN ('sending','uncertain') AND json_extract(response,'$.callback_sid')=?)))",
            params![ws, id, call_sid, call_sid],
            |r| r.get(0),
        )?;
        if claimed {
            return Err(no_proof());
        }
        tx.execute(
            "UPDATE receipts SET response=?,error=NULL WHERE id=?",
            params![json!(call).to_string(), id],
        )?;
        external::settle(tx, id, true, None)?;
        Ok(call)
    })
}
