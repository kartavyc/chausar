//! Twilio's per-call callback proves which create request owns a SID. The receipt
//! keeps that evidence across restarts. Only an explicit check can confirm it.
use super::{
    PhoneLine,
    calls::PhoneCall,
    changed, lock, number, owner, sid, token_name,
    twilio::{Api, CallLookup},
};
use crate::{Hub, content_hash};
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::StatusCode;
use chausar_kernel::rusqlite::{Connection, OptionalExtension, params};
use chausar_kernel::{
    ById, Code, Ctx, DONE, Done, Empty, Error, Kernel, Ms, NewEvent, Op, Result, SECOND, Setup, external,
};
use hmac::{Hmac, KeyInit, Mac};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sha2::Sha256;

pub(super) const PATH: &str = "/hooks/connect/phone";

// The request can still reach Twilio after its listener is dropped. Allow for
// the HTTP timeout, ringing (including Twilio's extra five seconds), and talk time.
const CALL_WINDOW: Ms = (10 + 25 + 5 + 60) * SECOND;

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
    let terminal = url::form_urlencoded::parse(&body).any(|(key, value)| {
        key == "CallStatus"
            && matches!(value.as_ref(), "completed" | "busy" | "failed" | "canceled" | "no-answer")
    });
    match k.db().write_as("phone.callback", |tx| {
        // The line row also ties the receipt to the current workspace and account.
        // A callback can arrive before the REST response, or long after a restart.
        let row: Option<(String, String, Option<String>)> = tx
            .query_row(
                "SELECT r.id, r.state, r.response FROM receipts r JOIN phone_lines l ON l.workspace_id=r.workspace_id
              WHERE l.id=? AND l.account=? AND l.number=? AND r.tool='phone.speak'
                AND r.state IN ('sending','uncertain','confirmed') AND r.key LIKE 'verified:phone.speak:%'
                AND json_extract(r.request,'$.line_id')=l.id AND json_extract(r.request,'$.from')=l.number
                AND json_extract(r.request,'$.incoming_sid') IS NULL
                AND json_extract(r.request,'$.to')=? AND json_extract(r.request,'$.callback_review')=?",
                params![line, event.account, event.from, event.to, review],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        let Some((receipt, state, raw)) = row else { return Ok(()) };
        let mut evidence: Map<String, Value> = raw.and_then(|raw| serde_json::from_str(&raw).ok()).unwrap_or_default();
        if state == "confirmed" {
            if terminal && evidence.get("parties").is_some_and(|parties| parties["sid"] == event.call) {
                super::conversation::completed(&k, &line, &review, &event);
            }
            return Ok(());
        }
        let mut changed = false;
        match evidence.get("callback_sid") {
            None if !evidence.contains_key("callback_conflict") => {
                evidence.insert("callback_sid".into(), json!(event.call));
                changed = true;
            }
            Some(first) if first.as_str() != Some(event.call.as_str()) && !evidence.contains_key("callback_conflict") => {
                evidence.insert("callback_conflict".into(), Value::Bool(true));
                evidence.insert("conflicting_callback_sid".into(), json!(event.call));
                changed = true;
            }
            _ => {}
        }
        let can_finish = !evidence.contains_key("abandoned_at")
            && !evidence.contains_key("callback_conflict")
            && evidence.get("callback_sid").and_then(Value::as_str) == Some(event.call.as_str());
        if changed {
            tx.execute("UPDATE receipts SET response=? WHERE id=?", params![Value::Object(evidence).to_string(), receipt])?;
        }
        if terminal && can_finish {
            super::conversation::completed(&k, &line, &review, &event);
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

#[derive(Clone, Copy, PartialEq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Proof {
    Unavailable,
    Waiting,
    Ambiguous,
    Ready,
}

impl Proof {
    fn of(request: &Value, response: &Value) -> Self {
        if request["callback_review"].is_null() {
            Self::Unavailable
        } else if response["callback_conflict"] == true {
            Self::Ambiguous
        } else if callback_sid(response).is_some() {
            Self::Ready
        } else {
            Self::Waiting
        }
    }
}

pub(super) fn offers(c: &Ctx, l: &PhoneLine) -> Result<Vec<RecoveryOffer>> {
    let ws = owner(c)?;
    c.read(|db| {
        let mut q = db.prepare(
            "SELECT id, created_at, request, response FROM receipts WHERE workspace_id=? AND tool='phone.speak'
              AND state='uncertain' AND json_extract(request,'$.line_id')=?
              AND json_extract(request,'$.from')=? AND json_extract(request,'$.incoming_sid') IS NULL
              AND json_type(response,'$.abandoned_at') IS NOT 'integer'
              AND json_type(request,'$.to')='text' ORDER BY created_at DESC, id LIMIT 10",
        )?;
        let rows = q.query_map(params![ws, l.id, l.number], |r| {
            let request: String = r.get(2)?;
            let evidence: Option<String> = r.get(3)?;
            let request: Value = serde_json::from_str(&request).unwrap_or_default();
            let evidence: Value = evidence.and_then(|raw| serde_json::from_str(&raw).ok()).unwrap_or_default();
            let proof = Proof::of(&request, &evidence);
            if !request["to"].as_str().is_some_and(number) {
                return Ok(None);
            }
            Ok(Some(RecoveryOffer { id: r.get(0)?, created_at: r.get(1)?, proof }))
        })?;
        Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?.into_iter().flatten().collect())
    })
}

fn callback_sid(response: &Value) -> Option<&str> {
    response["callback_sid"].as_str().filter(|s| response["callback_conflict"] != true && sid(s, "CA"))
}

fn verified_outgoing(db: &Connection, ws: &str, receipt_id: &str) -> Result<external::Receipt> {
    let r =
        external::get(db, receipt_id).map_err(|e| if e.code == Code::NotFound { changed() } else { e })?;
    if r.workspace_id.as_deref() != Some(ws)
        || r.tool != "phone.speak"
        || !r.key.strip_prefix("verified:phone.speak:").is_some_and(|s| id(s, "cns_"))
        || r.state != external::ReceiptState::Uncertain
        || !r.request["line_id"].as_str().is_some_and(|s| id(s, "phl_"))
        || !r.request["incoming_sid"].is_null()
        || !r.request["callback_review"].as_str().is_some_and(|s| id(s, "phr_"))
    {
        return Err(changed());
    }
    Ok(r)
}

fn pending(db: &Connection, ws: &str, l: &PhoneLine, receipt_id: &str) -> Result<external::Receipt> {
    let r = verified_outgoing(db, ws, receipt_id)?;
    if r.request["line_id"] != l.id
        || r.request["from"] != l.number
        || !r.request["to"].as_str().is_some_and(number)
        || abandoned_at(&r).is_some()
    {
        return Err(changed());
    }
    Ok(r)
}

fn no_proof() -> Error {
    Error::new(Code::Uncertain, "Twilio has not proved which call belongs to this receipt.")
}

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
enum VerificationFailure {
    NotFound,
    Malformed,
    Mismatch,
    Claimed,
}

fn has_failed_verification(response: &Value) -> bool {
    response["verification_failure"].is_string()
}

fn claimed_sid(db: &Connection, ws: &str, id: &str, call_sid: &str) -> Result<bool> {
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM receipts WHERE workspace_id=? AND tool='phone.speak' AND id!=?
          AND ((state='confirmed' AND json_extract(response,'$.parties.sid')=?)
            OR (state IN ('sending','uncertain') AND
                (json_extract(response,'$.callback_sid')=?3 OR json_extract(response,'$.conflicting_callback_sid')=?3))))",
        params![ws, id, call_sid],
        |r| r.get(0),
    )?)
}

pub(super) async fn reconcile(c: &Ctx, l: &PhoneLine, api: &Api, id: &str) -> Result<PhoneCall> {
    let ws = owner(c)?;
    let r = c.read(|db| pending(db, ws, l, id))?;
    let call_sid = r.response.as_ref().and_then(callback_sid).ok_or_else(no_proof)?;
    let to = r.request["to"].as_str().ok_or_else(changed)?;
    if c.k.is_forgotten(ws, &[to.to_owned()], None)?[0] {
        return Err(changed());
    }
    let call = match api.find_call(call_sid).await? {
        CallLookup::Found(row) => PhoneCall::parse(l, &row)
            .filter(|v| !v.incoming && v.parties.sid == call_sid && v.parties.to == to)
            .ok_or(VerificationFailure::Mismatch),
        CallLookup::NotFound => Err(VerificationFailure::NotFound),
        CallLookup::Malformed => Err(VerificationFailure::Malformed),
    };
    if c.k.is_forgotten(ws, &[to.to_owned()], None)?[0] || super::line(c)?.as_ref() != Some(l) {
        return Err(changed());
    }
    c.write(|tx| {
        let current = pending(tx, ws, l, id)?;
        if r.request != current.request || r.response != current.response || r.attempts != current.attempts {
            return Err(no_proof());
        }
        let failure = match call {
            Ok(call) if !claimed_sid(tx, ws, id, call_sid)? => {
                tx.execute(
                    "UPDATE receipts SET response=?,error=NULL WHERE id=?",
                    params![json!(call).to_string(), id],
                )?;
                external::settle(tx, id, true, None)?;
                return Ok(Some(call));
            }
            Ok(_) => VerificationFailure::Claimed,
            Err(failure) => failure,
        };
        // Keep the first failed check as evidence without settling the receipt.
        // A later check may still confirm this SID until the owner abandons it.
        if !current.response.as_ref().is_some_and(has_failed_verification) {
            tx.execute(
                "UPDATE receipts SET response=json_set(response,'$.verification_failure',json(?)) WHERE id=?",
                params![json!(failure).to_string(), id],
            )?;
            tx.emit(NewEvent::new(ws, "receipts", "phone_verification_failed", id, json!({})))?;
        }
        Ok(None)
    })?
    .ok_or_else(no_proof)
}

fn abandoned_at(r: &external::Receipt) -> Option<Ms> {
    r.response.as_ref().and_then(|response| response["abandoned_at"].as_i64())
}

fn host(c: &Ctx) -> Result<&str> {
    if !c.is_host_owner() {
        return Err(Error::new(Code::Denied, "Only the owner on this computer can review unverified calls."));
    }
    c.workspace()
}

fn current_line(db: &Connection, ws: &str) -> Result<Option<String>> {
    Ok(db.query_row("SELECT id FROM phone_lines WHERE workspace_id=?", [ws], |r| r.get(0)).optional()?)
}

#[derive(Serialize, JsonSchema)]
struct AbandonOffer {
    id: String,
    created_at: Ms,
    proof: Proof,
    verification_failed: bool,
    original_line_connected: bool,
    review_after: Ms,
    can_review: bool,
    abandoned_at: Option<Ms>,
}

impl AbandonOffer {
    fn for_receipt(r: &external::Receipt, current_line: Option<&str>, now: Ms) -> Self {
        let response = r.response.as_ref().unwrap_or(&Value::Null);
        let proof = Proof::of(&r.request, response);
        let verification_failed = has_failed_verification(response);
        let original_line_connected = current_line == r.request["line_id"].as_str();
        let can_verify = proof == Proof::Ready
            && original_line_connected
            && r.request["from"].as_str().is_some_and(number)
            && r.request["to"].as_str().is_some_and(number);
        let abandoned_at = abandoned_at(r);
        let review_after = r.updated_at.saturating_add(CALL_WINDOW);
        let can_review =
            abandoned_at.is_none() && now >= review_after && (!can_verify || verification_failed);
        Self {
            id: r.id.clone(),
            created_at: r.created_at,
            proof,
            verification_failed,
            original_line_connected,
            review_after,
            can_review,
            abandoned_at,
        }
    }
}

async fn recovery_history(c: Ctx, _: Empty) -> Result<Vec<AbandonOffer>> {
    let ws = host(&c)?;
    c.read(|db| {
        let line = current_line(db, ws)?;
        let now = c.k.now();
        let mut q = db.prepare(
            "SELECT id FROM receipts WHERE workspace_id=? AND tool='phone.speak' AND state='uncertain'
                AND key LIKE 'verified:phone.speak:%' AND json_extract(request,'$.incoming_sid') IS NULL
                AND json_type(request,'$.callback_review')='text'
              ORDER BY (json_type(response,'$.abandoned_at') IS 'integer'), updated_at DESC, id LIMIT 10",
        )?;
        let ids = q.query_map([ws], |r| r.get::<_, String>(0))?;
        let mut offers = Vec::new();
        for id in ids {
            let r = verified_outgoing(db, ws, &id?)?;
            offers.push(AbandonOffer::for_receipt(&r, line.as_deref(), now));
        }
        Ok(offers)
    })
}

#[derive(Serialize, JsonSchema)]
struct AbandonReview {
    id: String,
    created_at: Ms,
    from: Option<String>,
    to: Option<String>,
    proof: Proof,
    original_line_connected: bool,
    version: String,
}

fn abandon_snapshot(db: &Connection, ws: &str, id: &str, now: Ms) -> Result<AbandonReview> {
    let r = verified_outgoing(db, ws, id)?;
    let line = current_line(db, ws)?;
    let offer = AbandonOffer::for_receipt(&r, line.as_deref(), now);
    if !offer.can_review {
        return Err(changed());
    }
    let party = |key: &str| r.request[key].as_str().filter(|s| number(s)).map(str::to_owned);
    let version = content_hash(&json!([ws, r.id, r.key, r.attempts, r.request, r.response, line]));
    Ok(AbandonReview {
        id: r.id,
        created_at: r.created_at,
        from: party("from"),
        to: party("to"),
        proof: offer.proof,
        original_line_connected: offer.original_line_connected,
        version,
    })
}

async fn abandon_review(c: Ctx, i: ById) -> Result<AbandonReview> {
    let ws = host(&c)?;
    c.read(|db| abandon_snapshot(db, ws, &i.id, c.k.now()))
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Abandon {
    id: String,
    version: String,
}

async fn abandon(c: Ctx, i: Abandon) -> Result<Done> {
    let ws = host(&c)?;
    let _guard = lock(&c).await?;
    c.write(|tx| {
        let review = abandon_snapshot(tx, ws, &i.id, tx.now)?;
        if review.version != i.version {
            return Err(changed());
        }
        // Keep the same uncertain receipt and key so neither Activity nor a
        // later callback can confirm or reissue the attempt or release consent.
        tx.execute(
            "UPDATE receipts SET response=json_set(coalesce(response,'{}'),'$.abandoned_at',?) WHERE id=?",
            params![tx.now, i.id],
        )?;
        tx.emit(NewEvent::new(ws, "receipts", "phone_abandoned", &i.id, json!({})))?;
        Ok(DONE)
    })
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("phone.recovery", "List unverified phone attempts").ui_only().owner_only(),
        recovery_history,
    );
    s.ops.add(
        Op::read("phone.abandon_review", "Review an unverified phone attempt").ui_only().owner_only(),
        abandon_review,
    );
    s.ops.add(
        Op::write("phone.abandon", "Abandon an unverified phone attempt").ui_only().owner_only(),
        abandon,
    );
}
