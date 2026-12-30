//! Web addresses that start workflows: `POST /hooks/{id}`.
//!
//! A call is checked, its keys and its run are saved in one transaction, and only then is it
//! acknowledged. The work itself happens afterwards.

mod filters;
mod github;
mod own;
mod standard;

pub(crate) use filters::{preview, valid};

use crate::def::{HookCheck, HookFilter, Kind, TriggerConfig};
use crate::engine::store::{Options, Source};
use crate::hands::Hands;
use crate::library;
use crate::trigger::{self, Trigger};
use axum::Json;
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use chausar_kernel::rusqlite::{Connection, params};
use chausar_kernel::{Error, Kernel, MINUTE, Ms, Result, SECOND, Secret, Tx};
use chrono_tz::Tz;
use hmac::{Hmac, KeyInit, Mac};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

const MAX_BODY: usize = 1024 * 1024;
/// A signed time may be this far from ours.
const FRESH: Ms = 5 * MINUTE;
const PER_MINUTE: u32 = 120;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Hook {
    pub id: String,
    pub workflow_id: String,
    pub node_id: String,
    pub title: String,
    /// Put this after the address Chausar is reached at.
    pub path: String,
    pub check: HookCheck,
    pub configured: bool,
    /// Off until the workflow is live.
    pub enabled: bool,
    pub last_at: Option<Ms>,
}
pub fn list(c: &Connection, ws: &str, workflow_id: Option<&str>) -> Result<Vec<Hook>> {
    let mut out = vec![];
    for w in library::list(c, ws, false)? {
        if workflow_id.is_some_and(|id| id != w.id) {
            continue;
        }
        let mut draft = None;
        for t in trigger::of_workflow(c, &w.id)? {
            let (check, enabled, last_at) = match t.config {
                TriggerConfig::Webhook { check, .. } => (check, t.enabled, t.last_at),
                // A draft can reuse the id of a live schedule. Show its address without
                // changing what runs or counting schedule ticks as webhook deliveries.
                _ if w.live_version != Some(w.version) => {
                    if draft.is_none() {
                        draft = Some(library::definition(c, &w.id, w.version)?);
                    }
                    let start = draft
                        .as_ref()
                        .and_then(|d| d.node(&t.node_id))
                        .filter(|n| n.kind == Kind::Trigger)
                        .and_then(|n| n.config().ok());
                    let Some(TriggerConfig::Webhook { check, .. }) = start else { continue };
                    (check, false, None)
                }
                _ => continue,
            };
            out.push(Hook {
                path: format!("/hooks/{}", t.id),
                configured: configured(c, &t.id)?,
                id: t.id,
                workflow_id: w.id.clone(),
                node_id: t.node_id,
                title: w.title.clone(),
                check,
                enabled,
                last_at,
            });
        }
    }
    Ok(out)
}
pub(crate) fn vault_name(id: &str) -> String {
    format!("hook:{id}:secret")
}
/// A settings view needs only the presence of the vault entry, never its contents.
pub(crate) fn configured(c: &Connection, id: &str) -> Result<bool> {
    Ok(c.query_row("SELECT EXISTS (SELECT 1 FROM secrets WHERE name=?)", [vault_name(id)], |r| r.get(0))?)
}
/// Only a freshly generated value may leave the vault in the setup response.
pub(crate) fn rotate(k: &Kernel, tx: &Tx, id: &str, given: Option<&str>) -> Result<Option<Secret>> {
    let s = match given.map(str::trim) {
        Some(s) if s.len() < 16 => {
            return Err(Error::invalid("That secret is too short.").recovery("Use at least 16 characters."));
        }
        Some(s) => Secret::new(s),
        None => {
            Secret::new(format!("whsec_{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple()))
        }
    };
    k.vault().put(tx, &vault_name(id), &s)?;
    Ok(given.is_none().then_some(s))
}

#[derive(Debug, PartialEq)]
enum Refusal {
    /// No such address, or not live. The same answer for both, so addresses cannot be probed.
    Nobody,
    Wrong,
    Old,
    Paused,
    SavedSignin,
}
fn same(a: &[u8], b: &[u8]) -> bool {
    // Comparing digests takes the same time wherever the two differ.
    Sha256::digest(a) == Sha256::digest(b)
}
fn mac(secret: &str, parts: &[&[u8]]) -> Result<String, Refusal> {
    let mut m = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).map_err(|_| Refusal::Wrong)?;
    for p in parts {
        m.update(p);
    }
    Ok(hex::encode(m.finalize().into_bytes()))
}
/// Reserve an authenticated replay key even when the workflow has a custom dedupe expression.
#[derive(Debug, PartialEq)]
enum Proof {
    Signature(String),
    SignedId(String),
}
fn admit(
    check: HookCheck,
    secret: &str,
    h: &HeaderMap,
    body: &[u8],
    now: Ms,
) -> Result<Option<Proof>, Refusal> {
    // A bare webhook-id has historically named a delivery on secret-authenticated hooks.
    // Once a signing header is present, never fall back to another credential.
    let standard = standard::present(h) || (check != HookCheck::Secret && h.contains_key("webhook-id"));
    let credentials = [
        "authorization",
        "x-chausar-secret",
        "stripe-signature",
        "x-chausar-signature",
        "x-hub-signature-256",
    ];
    let count: usize = credentials.iter().map(|n| h.get_all(*n).iter().count()).sum();
    if count + usize::from(standard) != 1 {
        return Err(Refusal::Wrong);
    }
    if standard {
        if check != HookCheck::Signature {
            return Err(Refusal::Wrong);
        }
        return standard::verify(secret, h, body, now).map(|id| Some(Proof::SignedId(id)));
    }
    let get = |n: &str| h.get(n).and_then(|v| v.to_str().ok()).map(str::trim);
    match check {
        HookCheck::Secret => {
            let given = get("x-chausar-secret")
                .or_else(|| {
                    get("authorization")
                        .and_then(|a| a.split_once(' '))
                        .filter(|a| a.0.eq_ignore_ascii_case("bearer"))
                        .map(|a| a.1.trim())
                })
                .ok_or(Refusal::Wrong)?;
            same(given.as_bytes(), secret.as_bytes()).then_some(None).ok_or(Refusal::Wrong)
        }
        HookCheck::Signature => {
            let line =
                get("x-chausar-signature").or_else(|| get("stripe-signature")).ok_or(Refusal::Wrong)?;
            let parts: Vec<(&str, &str)> = line.split(',').filter_map(|p| p.trim().split_once('=')).collect();
            let t = parts.iter().find(|p| p.0 == "t").map(|p| p.1).ok_or(Refusal::Wrong)?;
            let want = mac(secret, &[t.as_bytes(), b".", body])?;
            let found = parts
                .iter()
                .filter(|p| p.0 == "v1")
                .any(|p| same(p.1.to_lowercase().as_bytes(), want.as_bytes()));
            if !found {
                return Err(Refusal::Wrong);
            }
            let at = t.parse::<i64>().map_err(|_| Refusal::Wrong)?.saturating_mul(SECOND);
            if now.abs_diff(at) > FRESH as u64 {
                return Err(Refusal::Old);
            }
            Ok(Some(Proof::Signature(want)))
        }
        HookCheck::BodySignature => {
            let given =
                get("x-hub-signature-256").and_then(|s| s.strip_prefix("sha256=")).ok_or(Refusal::Wrong)?;
            let want = mac(secret, &[body])?;
            same(given.to_lowercase().as_bytes(), want.as_bytes())
                .then_some(Some(Proof::Signature(want)))
                .ok_or(Refusal::Wrong)
        }
    }
}
/// Headers a workflow may see: not the ones that prove who is calling.
fn shown(h: &HeaderMap) -> Map<String, Value> {
    h.iter()
        .filter(|(n, _)| {
            let n = n.as_str();
            !matches!(n, "authorization" | "cookie" | "x-chausar-secret" | "proxy-authorization")
                && !n.contains("signature")
                && !n.contains("token")
                && !n.contains("secret")
                && !n.contains("api-key")
                && !n.contains("apikey")
                && !n.contains("cookie")
        })
        .filter_map(|(n, v)| Some((n.as_str().to_string(), json!(v.to_str().ok()?))))
        .collect()
}
fn read_body(h: &HeaderMap, body: &[u8]) -> Value {
    let kind = h.get("content-type").and_then(|v| v.to_str().ok()).unwrap_or_default().to_lowercase();
    if body.is_empty() {
        return Value::Null;
    }
    if kind.contains("x-www-form-urlencoded") {
        let pairs = reqwest::Url::parse(&format!("http://form.invalid/?{}", String::from_utf8_lossy(body)));
        return pairs.map_or(Value::Null, |u| {
            Value::Object(u.query_pairs().map(|(k, v)| (k.into_owned(), json!(v))).collect())
        });
    }
    serde_json::from_slice(body).unwrap_or_else(|_| Value::String(String::from_utf8_lossy(body).into_owned()))
}
/// What the sender calls this delivery, if it says.
fn delivery(t: &TriggerConfig, h: &HeaderMap, input: &Value) -> Option<String> {
    if let TriggerConfig::Webhook { dedupe: Some(d), .. } = t {
        let ctx = crate::expr::context(&json!({"trigger": input}));
        return crate::expr::fill(d, &ctx).ok().map(|v| crate::expr::text(&v)).filter(|s| !s.is_empty());
    }
    let named = ["x-chausar-delivery", "webhook-id", "x-github-delivery", "idempotency-key", "x-event-id"];
    named.iter().find_map(|n| h.get(*n)?.to_str().ok().map(str::to_string)).or_else(|| {
        // Stripe names the event inside.
        h.contains_key("stripe-signature").then(|| input["body"]["id"].as_str().map(str::to_string)).flatten()
    })
}

#[derive(Clone)]
struct Doorman {
    k: Kernel,
    /// Calls per hook in the current minute.
    recent: Arc<Mutex<HashMap<String, (Ms, u32)>>>,
}
impl Doorman {
    fn crowded(&self, id: &str) -> bool {
        let minute = self.k.now() / MINUTE;
        let mut r = self.recent.lock().unwrap_or_else(|p| p.into_inner());
        if r.len() > 10_000 {
            r.retain(|_, v| v.0 == minute);
            if r.len() > 10_000 && !r.contains_key(id) {
                return true;
            }
        }
        let e = r.entry(id.into()).or_insert((minute, 0));
        if e.0 != minute {
            *e = (minute, 0);
        }
        e.1 += 1;
        e.1 > PER_MINUTE
    }
}
fn say(code: StatusCode, body: Value) -> Response {
    (code, Json(body)).into_response()
}
async fn receive(
    State(d): State<Doorman>,
    Path(id): Path<String>,
    Query(query): Query<HashMap<String, String>>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    if d.crowded(&id) {
        let mut r = say(
            StatusCode::TOO_MANY_REQUESTS,
            json!({"ok": false, "error": "Too many calls. Try again in a minute."}),
        );
        r.headers_mut().insert("retry-after", axum::http::HeaderValue::from_static("60"));
        return r;
    }
    let call = Arc::new((d.k, id, query, headers, body));
    let until = tokio::time::Instant::now() + own::PATIENCE;
    let answer = loop {
        let last = tokio::time::Instant::now() >= until;
        let call = call.clone();
        let tried = tokio::task::spawn_blocking(move || {
            let (k, id, query, headers, body) = &*call;
            accept(k, id, query, headers, body, last)
        });
        match tried.await {
            Ok(Ok(Ok(Answer::Later))) if !last => tokio::time::sleep(own::LOOK).await,
            other => break other,
        }
    };
    match answer {
        Ok(Ok(Ok(Answer::Did(Delivery::Started(run))))) => {
            say(StatusCode::ACCEPTED, json!({"ok": true, "run_id": run}))
        }
        Ok(Ok(Ok(Answer::Did(Delivery::Duplicate)))) => {
            say(StatusCode::OK, json!({"ok": true, "duplicate": true}))
        }
        Ok(Ok(Ok(Answer::Did(Delivery::Filtered)))) => {
            say(StatusCode::OK, json!({"ok": true, "filtered": true}))
        }
        Ok(Ok(Ok(Answer::Own))) => say(StatusCode::OK, json!({"ok": true, "own_action": true})),
        Ok(Ok(Err(Refusal::Nobody))) => {
            say(StatusCode::NOT_FOUND, json!({"ok": false, "error": "Nothing is listening here."}))
        }
        Ok(Ok(Err(Refusal::Wrong))) => say(
            StatusCode::UNAUTHORIZED,
            json!({"ok": false, "error": "The secret or signature is not right."}),
        ),
        Ok(Ok(Err(Refusal::Old))) => {
            say(StatusCode::UNAUTHORIZED, json!({"ok": false, "error": "The signed time is too old."}))
        }
        Ok(Ok(Err(Refusal::Paused))) => {
            say(StatusCode::CONFLICT, json!({"ok": false, "paused": true, "accepted": false}))
        }
        Ok(Ok(Err(Refusal::SavedSignin))) => say(
            StatusCode::BAD_REQUEST,
            json!({"ok": false, "error": chausar_kernel::saved_signins::denied().message}),
        ),
        other => {
            // Not saved, so the sender must try again.
            tracing::error!(error = ?other, "could not accept a web call");
            say(
                StatusCode::SERVICE_UNAVAILABLE,
                json!({"ok": false, "error": "Could not save this. Try again."}),
            )
        }
    }
}
#[derive(Debug, Serialize, JsonSchema)]
#[serde(tag = "status", content = "run_id", rename_all = "snake_case")]
pub(crate) enum Delivery {
    Started(String),
    Duplicate,
    Filtered,
}
/// What becomes of a call from outside.
#[derive(Debug)]
enum Answer {
    Did(Delivery),
    /// The workflow did this itself.
    Own,
    /// The workflow may be doing this right now. Nothing was saved, so ask again in a moment.
    Later,
}
type Admitted = Result<Answer, Refusal>;

fn event_input(body: Value, headers: Map<String, Value>, query: Value, now: Ms, tz: Tz) -> Result<Value> {
    chausar_kernel::saved_signins::check_embedded(&body)?;
    chausar_kernel::saved_signins::check_embedded(&query)?;
    Ok(json!({"body": body, "headers": headers, "query": query,
        "received_at": crate::engine::data::iso(now, tz)}))
}

/// Local delivery has its own replay namespace, so an agent cannot reserve an outside sender's ID.
pub(crate) fn local(tx: &Tx, t: &Trigger, key: &str, body: Value, starters: Hands) -> Result<Delivery> {
    chausar_kernel::hold::require_running(tx, &t.workspace_id)?;
    let TriggerConfig::Webhook { only, .. } = &t.config else {
        return Err(Error::internal("local delivery needs a webhook trigger"));
    };
    if serde_json::to_vec(&body)?.len() > MAX_BODY {
        return Err(Error::invalid("The event is too large."));
    }
    let tz = crate::schedule::zone(&chausar_kernel::base::workspace(tx, &t.workspace_id)?.timezone)?;
    let input = event_input(body, Map::new(), json!({}), tx.now, tz)?;
    if !filters::matches(only, &input["body"], None) {
        return Ok(Delivery::Filtered);
    }
    // Only a signed delivery says which issue or pull request it is about.
    fire(tx, t, key, input, starters, Options::default())
}

fn fire(
    tx: &Tx,
    t: &Trigger,
    key: &str,
    input: Value,
    starters: Hands,
    options: Options,
) -> Result<Delivery> {
    let run = trigger::fire_about(tx, t, Source::Webhook, key, input, None, starters, options)?;
    Ok(run.map_or(Delivery::Duplicate, Delivery::Started))
}

/// A delivery can have waited in line while the owner recovered a lost reply.
/// Recheck immutable GitHub IDs before starting it. A later label decision
/// cannot explain an earlier queued label event.
pub(crate) fn confirmed_while_queued(tx: &Tx, run: &crate::engine::store::Run) -> Result<bool> {
    if run.cause.source != Source::Webhook || run.options.item.is_none() || run.options.retry_of.is_some() {
        return Ok(false);
    }
    let Some(change) = github::Event::read(&run.input["body"]).and_then(|e| e.change()) else {
        return Ok(false);
    };
    if !matches!(change.what, own::What::New { .. }) {
        return Ok(false);
    }
    let id: Option<String> =
        tx.query_row("SELECT min(trigger_id) FROM workflow_fires WHERE run_id=?", [&run.id], |r| r.get(0))?;
    let Some(id) = id else { return Ok(false) };
    let Some(t) = trigger::get(tx, &id)? else { return Ok(false) };
    Ok(t.workspace_id == run.workspace_id
        && Some(&t.workflow_id) == run.workflow_id.as_ref()
        && own::find(tx, &t, &change)?.is_some())
}

fn accept(
    k: &Kernel,
    id: &str,
    query: &HashMap<String, String>,
    headers: &HeaderMap,
    body: &[u8],
    last: bool,
) -> Result<Admitted> {
    let found: Option<Trigger> = k.db().read(|c| trigger::get(c, id))?.filter(|t| t.enabled);
    let Some(t) = found else { return Ok(Err(Refusal::Nobody)) };
    let TriggerConfig::Webhook { check, ref only, .. } = t.config else { return Ok(Err(Refusal::Nobody)) };
    let Some(secret) = k.vault().get(&vault_name(id))? else { return Ok(Err(Refusal::Nobody)) };
    let now = k.now();
    let proof = match admit(check, secret.expose(), headers, body, now) {
        Ok(s) => s,
        Err(r) => return Ok(Err(r)),
    };
    let tz: Tz = k
        .db()
        .read(|c| crate::schedule::zone(&chausar_kernel::base::workspace(c, &t.workspace_id)?.timezone))?;
    let mut parsed = read_body(headers, body);
    // GitHub's form deliveries wrap the JSON in a single payload field. Decode it
    // only after verification and before checking the event for saved sign-ins.
    if check == HookCheck::BodySignature
        && parsed.as_object().is_some_and(|form| form.len() == 1)
        && headers.get("content-type").and_then(|v| v.to_str().ok()).is_some_and(|v| {
            v.split(';').next().unwrap_or("").trim().eq_ignore_ascii_case("application/x-www-form-urlencoded")
        })
        && let Some(payload) = parsed["payload"].as_str()
        && let Ok(value) = serde_json::from_str(payload)
        && github::Event::read(&value).is_some()
    {
        parsed = value;
    }
    let Ok(input) = event_input(parsed, shown(headers), json!(query), now, tz) else {
        return Ok(Err(Refusal::SavedSignin));
    };
    let event = (check == HookCheck::BodySignature).then(|| github::Event::read(&input["body"])).flatten();
    let accepted = filters::matches(only, &input["body"], event.as_ref());
    let name = match (&proof, &t.config) {
        (Some(Proof::SignedId(id)), TriggerConfig::Webhook { dedupe: None, .. }) => Some(id.clone()),
        _ => delivery(&t.config, headers, &input),
    };
    let replay = proof.map(|p| match p {
        Proof::Signature(s) => format!("sig:{s}"),
        Proof::SignedId(id) => format!("signed:{id}"),
    });
    let item = event.as_ref().and_then(github::Event::item);
    let change = event.as_ref().and_then(github::Event::change);
    let attempt = event.and_then(|e| e.attempt());
    k.db().write_as("system:workflows", |tx| {
        // Parsing large bodies happens outside the writer. A pause, republish or key
        // rotation while doing that must win before reserving the delivery or starting work.
        let Some(current) = trigger::get(tx, id)?.filter(|row| row.enabled && row.config == t.config) else {
            return Ok(Err(Refusal::Nobody));
        };
        let Some(active) = k.vault().get_in(tx, &vault_name(id))? else {
            return Ok(Err(Refusal::Nobody));
        };
        if !same(active.expose().as_bytes(), secret.expose().as_bytes()) {
            return Ok(Err(Refusal::Wrong));
        }
        if chausar_kernel::hold::paused(tx, &current.workspace_id)? {
            return Ok(Err(Refusal::Paused));
        }
        if !accepted {
            return Ok(Ok(Answer::Did(Delivery::Filtered)));
        }
        let mut echo = None;
        if let Some(change) = &change {
            echo = own::find(tx, &current, change)?;
            if echo.is_none() && !last && own::leaving(tx, &current, change)? {
                return Ok(Ok(Answer::Later));
            }
        }
        for key in [replay, attempt].into_iter().flatten() {
            let new = tx.execute(
                "INSERT OR IGNORE INTO workflow_fires(trigger_id,key,note,at) VALUES(?,?,'signature',?)",
                params![t.id, key, tx.now],
            )?;
            if new == 0 {
                return Ok(Ok(Answer::Did(Delivery::Duplicate)));
            }
        }
        if let Some(echo) = echo {
            echo.settle(tx, &current)?;
            return Ok(Ok(Answer::Own));
        }
        let key = match &name {
            Some(n) => format!("call:{}", n.chars().take(300).collect::<String>()),
            None => format!("call:{}", chausar_kernel::new_id("in")),
        };
        let github_receipt = match &change {
            Some(change) if item.is_some() => own::pending(tx, &current, change, &input["body"])?,
            _ => None,
        };
        let options = Options { item, github_receipt, ..Options::default() };
        Ok(Ok(Answer::Did(fire(tx, &current, &key, input, vec![], options)?)))
    })
}

pub struct Hooks;
impl chausar_server::Routes for Hooks {
    fn routes(&self, k: &Kernel) -> axum::Router {
        axum::Router::new()
            .route("/hooks/{id}", post(receive))
            .layer(DefaultBodyLimit::max(MAX_BODY))
            .with_state(Doorman { k: k.clone(), recent: Arc::default() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const S: &str = "whsec_0123456789abcdef";
    fn h(pairs: &[(&'static str, String)]) -> HeaderMap {
        pairs.iter().map(|(n, v)| (axum::http::HeaderName::from_static(n), v.parse().unwrap())).collect()
    }
    #[test]
    fn each_check_accepts_the_right_caller_only() {
        let now = 1_767_587_400_000;
        let secret = |v: &str| admit(HookCheck::Secret, S, &h(&[("authorization", v.into())]), b"x", now);
        assert_eq!(secret(&format!("Bearer {S}")), Ok(None));
        assert_eq!(secret("Bearer nope"), Err(Refusal::Wrong));
        assert_eq!(admit(HookCheck::Secret, S, &h(&[]), b"x", now), Err(Refusal::Wrong));
        let sign = |t: i64, body: &[u8]| {
            format!("t={t},v1={}", mac(S, &[t.to_string().as_bytes(), b".", body]).unwrap())
        };
        let t = now / 1000;
        let signed = |line: String, body: &[u8]| {
            admit(HookCheck::Signature, S, &h(&[("x-chausar-signature", line)]), body, now)
        };
        assert!(signed(sign(t, b"hi"), b"hi").unwrap().is_some());
        assert_eq!(signed(sign(t, b"hi"), b"ho"), Err(Refusal::Wrong));
        assert_eq!(signed(sign(t - 600, b"hi"), b"hi"), Err(Refusal::Old));
        let hub = format!("sha256={}", mac(S, &[b"hi"]).unwrap());
        assert!(
            admit(HookCheck::BodySignature, S, &h(&[("x-hub-signature-256", hub.clone())]), b"hi", now)
                .is_ok()
        );
        assert_eq!(
            admit(HookCheck::BodySignature, S, &h(&[("x-hub-signature-256", hub)]), b"ho", now),
            Err(Refusal::Wrong)
        );
    }
    #[test]
    fn proofs_stay_out_of_the_journal() {
        let seen = shown(&h(&[
            ("authorization", "Bearer x".into()),
            ("x-hub-signature-256", "s".into()),
            ("x-gitlab-token", "t".into()),
            ("x-github-event", "push".into()),
        ]));
        assert_eq!(seen.keys().collect::<Vec<_>>(), ["x-github-event"]);
    }
    #[test]
    fn bodies_are_read_by_type() {
        let form = h(&[("content-type", "application/x-www-form-urlencoded".into())]);
        assert_eq!(read_body(&form, b"a=1&b=x%20y"), json!({"a": "1", "b": "x y"}));
        assert_eq!(read_body(&h(&[]), b"{\"a\":1}"), json!({"a": 1}));
        assert_eq!(read_body(&h(&[]), b"plain"), json!("plain"));
    }
}
