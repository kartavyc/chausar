//! Requests, server-sent events, and what each kind of failure means.

use super::wire::Complaint;
use crate::fault;
use crate::runtime::PromptGuard;
use chausar_kernel::{Error, Ms, Result};
use futures::{Stream, StreamExt};
use reqwest::header::{CONTENT_LENGTH, CONTENT_TYPE, HeaderMap};
use reqwest::{Body, RequestBuilder, Response, StatusCode};
use serde_json::Value;
use std::io;
use std::sync::OnceLock;
use std::task::Poll;
use std::time::Duration;
use tokio::sync::oneshot;

#[cfg(test)]
mod prompt_tests;

/// Never follows redirects: the key belongs to one address.
pub fn client(direct: bool) -> &'static reqwest::Client {
    static C: OnceLock<reqwest::Client> = OnceLock::new();
    static DIRECT: OnceLock<reqwest::Client> = OnceLock::new();
    if direct { &DIRECT } else { &C }
        .get_or_init(|| builder(direct).build().expect("the model HTTP client can be configured"))
}

pub fn one_request_client(direct: bool) -> &'static reqwest::Client {
    static C: OnceLock<reqwest::Client> = OnceLock::new();
    static DIRECT: OnceLock<reqwest::Client> = OnceLock::new();
    if direct { &DIRECT } else { &C }.get_or_init(|| {
        builder(direct)
            .retry(reqwest::retry::never())
            .build()
            .expect("the one-request HTTP client can be configured")
    })
}

fn builder(direct: bool) -> reqwest::ClientBuilder {
    let builder = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .redirect(reqwest::redirect::Policy::none())
        .user_agent(concat!("Chausar/", env!("CARGO_PKG_VERSION")));
    if direct { builder.no_proxy() } else { builder }
}

/// What went wrong, and whether the same request may work in a moment.
pub struct Trouble {
    pub error: Error,
    pub again: Option<Duration>,
    /// Their own words, to find out which optional field they did not like.
    pub said: Option<String>,
}
impl Trouble {
    pub fn last(error: Error) -> Self {
        Self { error, again: None, said: None }
    }
    pub fn passing(error: Error) -> Self {
        Self { error, again: Some(Duration::ZERO), said: None }
    }
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Place {
    /// A service on the internet.
    Online,
    /// A program that runs here or on the owner's network.
    Here,
    /// A service on the internet, but the owner gave an address near them for it.
    Moved,
}
/// Who we are talking to, for errors.
#[derive(Clone, Copy)]
pub struct Peer<'a> {
    pub id: &'a str,
    pub name: &'a str,
    pub place: Place,
    pub model: Option<&'a str>,
    pub private: bool,
    pub native_openrouter: bool,
}
impl Peer<'_> {
    pub fn detail<'a>(self, text: &'a str) -> &'a str {
        if self.private { "custom server response omitted" } else { text }
    }
}

/// Longest wait worth sitting through inside a turn. Beyond this the harness decides.
const PATIENCE: Duration = Duration::from_secs(30);

pub(super) async fn send(
    request: RequestBuilder,
    json: &Value,
    guard: Option<&PromptGuard>,
    idle: Duration,
    peer: Peer<'_>,
) -> Result<Response, Trouble> {
    let (request, handoff) = if let Some(guard) = guard {
        let bytes = serde_json::to_vec(json).map_err(|e| Trouble::last(e.into()))?;
        guard().map_err(Trouble::last)?;
        let length = bytes.len();
        let (stream, checked) = guarded_body(bytes, guard.clone());
        // Keep the usual JSON framing. The declared length lets the receiver detect a short upload.
        let request = request
            .header(CONTENT_TYPE, "application/json")
            .header(CONTENT_LENGTH, length)
            .body(Body::wrap_stream(stream));
        (request, Some(checked))
    } else {
        (request.json(json), None)
    };

    let sent = tokio::time::timeout(idle, request.send()).await;
    if let Some(mut checked) = handoff {
        match checked.try_recv() {
            Ok(Err(error)) => return Err(Trouble::last(error)),
            Ok(Ok(())) => {}
            Err(_) if matches!(&sent, Ok(Ok(response)) if response.status().is_success()) => {
                return Err(Trouble::last(
                    fault::lost(peer.id, peer.name).detail("the server answered before the prompt was sent"),
                ));
            }
            Err(_) => {}
        }
        // An early response or timeout also closes the receiver so the body stops if polled again.
    }
    sent.map_err(|_| Trouble::passing(fault::down(peer.id, peer.name).detail("no answer in time")))?
        .map_err(|error| failed(&error, peer))
}

const BODY_CHUNK: usize = 16 * 1024;

fn guarded_body(
    bytes: Vec<u8>,
    guard: PromptGuard,
) -> (impl Stream<Item = io::Result<Vec<u8>>>, oneshot::Receiver<Result<()>>) {
    let (sent, checked) = oneshot::channel();
    let (mut offset, mut sent) = (0, Some(sent));
    let stream = futures::stream::poll_fn(move |_| {
        let Some(done) = sent.take() else { return Poll::Ready(None) };
        let ended = || Poll::Ready(Some(Err(io::Error::other("prompt upload stopped"))));
        if done.is_closed() {
            return ended();
        }
        let end = (offset + BODY_CHUNK).min(bytes.len());
        let chunk = bytes[offset..end].to_vec();
        // The client polls the body after connecting and as it can take more data. Bytes already
        // handed to the HTTP stack may be buffered or delivered by the time a later check fails.
        if let Err(error) = guard() {
            let _ = done.send(Err(error));
            return ended();
        }
        offset = end;
        if offset == bytes.len() {
            if done.send(Ok(())).is_err() {
                return ended();
            }
        } else if done.is_closed() {
            return ended();
        } else {
            sent = Some(done);
        }
        Poll::Ready(Some(Ok(chunk)))
    });
    (stream, checked)
}

pub async fn check(r: Response, p: Peer<'_>, now: Ms) -> Result<Response, Trouble> {
    let status = r.status();
    if status.is_success() {
        return Ok(r);
    }
    if p.private && status.is_redirection() {
        return Err(sort(Some(status), &Complaint::default(), None, p, now));
    }
    let wait = retry_after(r.headers(), now);
    let body = if p.private {
        limited_body(r).await.map(|v| String::from_utf8_lossy(&v).into_owned()).unwrap_or_default()
    } else {
        r.text().await.unwrap_or_default()
    };
    let v: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
    // Google wraps errors of the streaming endpoint in a list.
    let mut c = super::wire::complaint(v.get(0).unwrap_or(&v));
    if c.message.is_empty() {
        c.message = body.chars().take(300).collect();
    }
    Err(sort(Some(status), &c, wait, p, now))
}

/// The one place that decides what a provider's complaint means.
pub fn sort(
    status: Option<StatusCode>,
    c: &Complaint,
    wait: Option<Duration>,
    p: Peer<'_>,
    now: Ms,
) -> Trouble {
    let n = match status {
        Some(status) => status.as_u16(),
        // Compatible gateways can put an HTTP-style status in an otherwise successful response.
        None if p.private => c.code.parse::<u16>().unwrap_or_default(),
        None => 0,
    };
    if p.native_openrouter
        && let Some(error) = super::openrouter::spend_error(p.id, n, c)
    {
        // A declined charge is terminal, including errors delivered inside a successful HTTP stream.
        return Trouble::last(error);
    }
    let (code, text) = (c.code.to_lowercase(), c.message.to_lowercase());
    let said = |words: &[&str]| words.iter().any(|w| code.contains(w) || text.contains(w));
    if p.native_openrouter
        && (matches!(n, 400 | 404 | 422) || n == 0 && matches!(code.as_str(), "400" | "404" | "422"))
        && said(&["service_tier", "service tier"])
    {
        return Trouble::last(super::openrouter::tier_unavailable());
    }
    let detail = if p.private {
        format!("{n} {}", p.detail(""))
    } else {
        format!("{n} {}: {}", fault::scrub(&c.code), fault::scrub(&c.message))
    };
    let last = |e: Error| Trouble { error: e.detail(&detail), again: None, said: Some(c.message.clone()) };

    if said(&[
        "context_length",
        "prompt is too long",
        "maximum context",
        "context window",
        "context size",
        "too many tokens",
        "input token count",
    ]) || n == 413
    {
        return last(fault::too_long(p.id));
    }
    let broke = [
        "insufficient_quota",
        "credit_balance",
        "credit balance",
        "spend_limit",
        "billing_error",
        "payment_required",
        "usage_limit_exceeded",
        "insufficient credits",
        "budget",
    ];
    if n == 402
        || said(&broke)
        || p.private && said(&["doesn't have any credits", "out of credits", "exceeded your current quota"])
    {
        return last(fault::spent(p.id, p.name));
    }
    if n == 401
        || said(&["authentication", "invalid_api_key", "api key not valid", "api_key_invalid"])
        || p.private && said(&["invalid api key", "incorrect api key"])
    {
        return last(fault::bad_key(p.id, p.name));
    }
    if n == 404 && said(&["model"])
        || said(&["model_not_found", "not a valid model"])
        || p.private
            && said(&["unsupported model", "unknown model", "model not found", "model does not exist"])
    {
        return last(fault::no_model(p.id, p.name, p.model.filter(|_| !p.private)));
    }
    if said(&[
        "content_policy",
        "content_filter",
        "policy_violation",
        "safety",
        "prohibited_content",
        "recitation",
        "blocklist",
        "content_blocked",
        "spii",
    ]) {
        return last(fault::refused(p.id, p.name));
    }
    if n == 429 || said(&["rate_limit", "quota_exceeded", "too_many_requests", "slow_down"]) {
        let daily = said(&["quota_exceeded", "per day"]);
        let error = fault::limited(p.id, p.name, wait.map(|w| now + w.as_millis() as Ms)).detail(&detail);
        let again = wait.or(Some(Duration::ZERO)).filter(|w| *w <= PATIENCE && !daily);
        return Trouble { error, again, said: None };
    }
    if n == 403 {
        return last(fault::bad_key(p.id, p.name));
    }
    let timed_out =
        p.private && (matches!(n, 408 | 504) || said(&["timeout", "timed out", "deadline_exceeded"]));
    let passing = matches!(n, 408 | 409 | 425) || n >= 500;
    if passing
        || timed_out
        || said(&[
            "overloaded",
            "server_error",
            "api_error",
            "unavailable",
            "timeout",
            "deadline",
            "server_is_overloaded",
            "internal",
        ])
    {
        let again = (n != 501).then_some(wait.unwrap_or_default()).filter(|w| *w <= PATIENCE);
        let error = if timed_out { fault::answer_timeout() } else { fault::down(p.id, p.name) };
        return Trouble { error: error.detail(&detail), again, said: None };
    }
    if status.is_none() {
        // A complaint in the middle of a stream that we cannot place.
        return Trouble::passing(fault::down(p.id, p.name).detail(&detail));
    }
    last(fault::rejected(p.id, p.name, &detail))
}

pub fn failed(e: &reqwest::Error, p: Peer<'_>) -> Trouble {
    let detail =
        if p.private { p.detail("").to_owned() } else { fault::scrub(&format!("{:?}", e.without_url_ref())) };
    if p.private && e.is_timeout() {
        let error = fault::answer_timeout().detail(detail);
        return if e.is_connect() && p.place != Place::Online {
            Trouble::last(error)
        } else {
            Trouble::passing(error)
        };
    }
    if !e.is_connect() {
        return Trouble::passing(fault::down(p.id, p.name).detail(detail));
    }
    match p.place {
        Place::Here => Trouble::last(fault::not_running(p.id, p.name).detail(detail)),
        Place::Moved => Trouble::last(fault::wrong_address(p.id, p.name).detail(detail)),
        Place::Online => Trouble::passing(fault::unreached(p.id, p.name, no_way_out()).detail(detail)),
    }
}

/// A model list or error from an arbitrary compatible server must fit in memory.
pub(super) async fn limited_body(r: Response) -> Option<Vec<u8>> {
    body_up_to(r, 1024 * 1024).await
}

pub(super) async fn body_up_to(mut r: Response, limit: usize) -> Option<Vec<u8>> {
    if r.content_length().is_some_and(|n| n > limit as u64) {
        return None;
    }
    let mut body = Vec::new();
    while let Some(chunk) = r.chunk().await.ok()? {
        if chunk.len() > limit - body.len() {
            return None;
        }
        body.extend_from_slice(&chunk);
    }
    Some(body)
}
/// Whether this computer has no way to the internet. Asks only the computer itself: connecting a
/// datagram socket looks up the way there and sends nothing. A network that is there but leads
/// nowhere is not noticed.
fn no_way_out() -> bool {
    let way = |own: &str, there: &str| std::net::UdpSocket::bind(own).and_then(|s| s.connect(there)).is_ok();
    !way("0.0.0.0:0", "1.1.1.1:443") && !way("[::]:0", "[2606:4700:4700::1111]:443")
}
trait WithoutUrl {
    fn without_url_ref(&self) -> String;
}
impl WithoutUrl for reqwest::Error {
    /// The chain of causes without the address, which can hold a key on some servers.
    fn without_url_ref(&self) -> String {
        let mut out = String::new();
        let mut at: Option<&dyn std::error::Error> = std::error::Error::source(self);
        while let Some(e) = at {
            out += &format!("{e}; ");
            at = e.source();
        }
        if out.is_empty() { "request failed".into() } else { out }
    }
}

fn retry_after(h: &HeaderMap, now: Ms) -> Option<Duration> {
    let text = |k: &str| h.get(k).and_then(|v| v.to_str().ok());
    if let Some(ms) = text("retry-after-ms").and_then(|v| v.parse::<u64>().ok()) {
        return Some(Duration::from_millis(ms));
    }
    if let Some(s) =
        text("retry-after").and_then(|v| v.parse::<f64>().ok()).filter(|s| (0.0..1e7).contains(s))
    {
        return Some(Duration::from_secs_f64(s));
    }
    // OpenRouter says when the limit resets, in Unix milliseconds.
    let at = text("x-ratelimit-reset")?.parse::<Ms>().ok().filter(|at| *at > 1_600_000_000_000)?;
    Some(Duration::from_millis((at - now).max(0) as u64))
}

/// Server-sent events, whatever way the network cut them into pieces.
pub struct Events {
    body: std::pin::Pin<Box<dyn futures::Stream<Item = reqwest::Result<Vec<u8>>> + Send>>,
    buffer: Vec<u8>,
    data: String,
    idle: Duration,
    over: bool,
}
pub enum Gap {
    /// The connection broke or went quiet.
    Broken(String),
}
/// More than any provider sends in one event; stops a broken server from filling memory.
const BIGGEST: usize = 32 * 1024 * 1024;

impl Events {
    pub fn new(r: Response, idle: Duration) -> Self {
        let body = r.bytes_stream().map(|b| b.map(|b| b.to_vec()));
        Self { body: Box::pin(body), buffer: vec![], data: String::new(), idle, over: false }
    }
    /// The next event's JSON, or `None` at the end.
    pub async fn next(&mut self) -> Result<Option<Value>, Gap> {
        loop {
            while let Some(end) = self.buffer.iter().position(|b| *b == b'\n') {
                let line: Vec<u8> = self.buffer.drain(..=end).collect();
                let line = String::from_utf8_lossy(&line);
                let line = line.trim_end_matches(['\n', '\r']);
                if let Some(d) = line.strip_prefix("data:") {
                    if !self.data.is_empty() {
                        self.data.push('\n');
                    }
                    self.data += d.strip_prefix(' ').unwrap_or(d);
                } else if line.is_empty()
                    && let Some(v) = self.take()
                {
                    return Ok(Some(v));
                }
            }
            if self.over {
                // Some servers leave out the last blank line.
                return Ok(self.take());
            }
            match tokio::time::timeout(self.idle, self.body.next()).await {
                Err(_) => return Err(Gap::Broken("no data for too long".into())),
                Ok(Some(Err(e))) => return Err(Gap::Broken(e.without_url_ref())),
                Ok(Some(Ok(b))) => {
                    self.buffer.extend(b);
                    if self.buffer.len() + self.data.len() > BIGGEST {
                        return Err(Gap::Broken("an event was too large".into()));
                    }
                }
                Ok(None) => {
                    self.over = true;
                    self.buffer.push(b'\n');
                }
            }
        }
    }
    fn take(&mut self) -> Option<Value> {
        let d = std::mem::take(&mut self.data);
        // "[DONE]" and anything else that is not JSON is not for us.
        serde_json::from_str(&d).ok()
    }
}
