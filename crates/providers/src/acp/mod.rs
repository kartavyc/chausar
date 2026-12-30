//! Any program that speaks the Agent Client Protocol, version 1: one process per turn, its sessions
//! resumed by id.
//!
//! Protocol facts this relies on, from agentclientprotocol.com on 2026-12-16
//! (`docs/verification/providers.md`):
//! - There is no place for instructions, so they go in front of the first message, and again when
//!   they change. Our session id carries a mark of the ones it was told.
//! - `session/load` repeats the whole conversation before it answers; `session/resume` does not.
//! - A prompt cannot be added to while it runs, so steering waits for the next turn.
//! - Every program must take a tool server it starts itself, and may take one by address. Ours is at
//!   an address; `bridge.rs` stands in for the others.
//! - Nothing tells whether a reported cost is paid or covered by a plan, so it stays unknown.
//! - Only a session shows a program's models. Opening one can have effects, so discovery normally
//!   waits for a real turn. An approved OpenCode, Hermes or Antigravity connection can open an empty session.

pub(crate) mod antigravity;
pub mod catalog;
mod cell;
mod cursor;
mod grok;
mod health;
pub mod hermes;
mod opencode;
mod options;
mod private_tools;
mod shorten;
mod story;
mod turn;

use crate::bridge;
use crate::gate::Seen;
use crate::process::Launch;
use crate::rpc::{CallError, Incoming, Peer, RpcError};
use crate::runtime::*;
use crate::{fault, paths};
use async_trait::async_trait;
use catalog::Program;
use cell::{Cell, Errand};
use chausar_kernel::{Code, Error, Result};
use options::{can, deletes};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::mpsc;

const QUICK: Duration = Duration::from_secs(60);
/// Restoring a long conversation can take a while.
const RESTORE: Duration = Duration::from_secs(180);
/// The owner is asked on their phone too, but a program cannot wait for ever.
const ASK_FOR: Duration = Duration::from_secs(30 * 60);
const TURN: Duration = Duration::from_secs(24 * 60 * 60);

/// What a program said about itself, kept between turns.
#[derive(Default, Clone)]
struct Known {
    hello: Option<Value>,
    models: Vec<ModelInfo>,
}
pub struct Acp {
    about: Program,
    pub(crate) copies: Option<crate::codex::managed::Copies>,
    pub(crate) registry_digest: Option<String>,
    /// A fixed start, for tests. Otherwise the program is looked for.
    fixed: Option<Launch>,
    /// What it starts to reach Chausar's tools when it takes no address.
    bridge: Option<Launch>,
    /// Its own folder in Chausar's home, with the home it lives in when it is shut in.
    place: PathBuf,
    known: Mutex<Known>,
    /// How long the program may wait for the owner to answer one of its requests.
    ask_for: Duration,
    shortening: Mutex<shorten::Shortening>,
    sessions: crate::sessions::Sessions,
}

struct Live {
    peer: Arc<Peer>,
    news: mpsc::Receiver<Incoming>,
    hello: Value,
    /// Chausar's tools, at the address it can reach.
    tools: Option<McpAddress>,
    goal_review: bool,
    watch: shorten::Watch,
    /// Goes with the program.
    cell: Option<Cell>,
}
/// Request shutdown even if the future driving the program is dropped.
impl Drop for Live {
    fn drop(&mut self) {
        self.peer.stop();
    }
}

/// FNV-1a: only says whether the instructions changed.
fn mark(text: &str) -> String {
    let h =
        text.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3));
    format!("{:08x}", h as u32)
}
/// Marks a session that must never be resumed or shortened, because its
/// own tools were held back or it received a one-turn recording.
const HELD: &str = "!held";
fn split(session: &str) -> (&str, &str) {
    session.rsplit_once('#').unwrap_or((session, ""))
}

fn missing_session(error: &RpcError) -> bool {
    error.code == -32002 || (error.code == -32602 && error.message.eq_ignore_ascii_case("session not found"))
}

impl Acp {
    /// `place` is where it may keep things between turns.
    pub fn new(about: Program, fixed: Option<Launch>, place: PathBuf) -> Self {
        Self {
            about,
            registry_digest: None,
            copies: None,
            fixed,
            bridge: bridge::ours(),
            place,
            known: Mutex::default(),
            ask_for: ASK_FOR,
            shortening: Mutex::default(),
            sessions: Default::default(),
        }
    }
    fn claim(&self, id: Option<&str>) -> Result<crate::sessions::Claim> {
        self.sessions.claim(id, || Error::conflict("Wait for the other requests to finish, then try again."))
    }
    /// Another wait for the owner's answer, for tests.
    pub fn with_ask_for(mut self, wait: Duration) -> Self {
        self.ask_for = wait;
        self
    }
    /// Another start of the bridge, for tests.
    pub fn with_bridge(mut self, l: Launch) -> Self {
        self.bridge = Some(l);
        self
    }
    /// Whether it runs shut in on this computer.
    fn shut_in(&self) -> bool {
        !self.about.elsewhere && cell::can()
    }
    fn home(&self) -> PathBuf {
        self.place.join("home")
    }
    fn able(&self, hello: &Value) -> Capabilities {
        let mut c = can(hello);
        c.tools |= self.bridge.is_some();
        c.compact = c.sessions && self.can_shorten();
        c
    }
    pub fn about(&self) -> &Program {
        &self.about
    }
    fn known(&self) -> Known {
        self.known.lock().unwrap_or_else(|p| p.into_inner()).clone()
    }
    async fn launch(&self) -> Option<Launch> {
        if self.fixed.is_none() && !self.is_antigravity() {
            paths::load().await;
        }
        self.program()
    }
    fn program(&self) -> Option<Launch> {
        if let Some(l) = &self.fixed {
            return Some(l.clone());
        }
        let program = self.about.binaries.iter().find_map(|b| paths::find(b))?;
        let mut l = Launch::new(program, &[]);
        l.args.clone_from(&self.about.args);
        Some(l)
    }
    fn missing(&self) -> Error {
        let error = fault::not_installed(&self.about.id, &self.about.name);
        if self.is_antigravity() { error.recovery(antigravity::SETUP) } else { error }
    }

    fn review_isolation_error(&self) -> Error {
        let name = &self.about.name;
        let error = if self.about.elsewhere {
            Error::new(
                Code::NotAllowedNow,
                format!("Use a different AI to check this goal because {name} works through a background service."),
            )
            .data(json!({"provider": self.about.id, "need": "review_isolation", "reason_code": "background_service"}))
        } else {
            Error::new(
                Code::NotAllowedNow,
                format!("Use a different AI to check this goal because this computer cannot isolate {name}."),
            )
            .data(json!({"provider": self.about.id, "need": "review_isolation", "reason_code": "confinement_unavailable"}))
        };
        error.recovery("Choose a different AI for this agent, then start the task again.")
    }

    fn confinement(&self, goal_review: bool, available: bool) -> Result<bool> {
        let confined = !self.about.elsewhere && available;
        if goal_review && !confined {
            return Err(self.review_isolation_error());
        }
        Ok(confined)
    }

    async fn start(&self, mut errand: Errand) -> Result<Live> {
        let goal_review = errand.goal_review;
        let confined = self.confinement(goal_review, cell::can())?;
        let mut l = if let Some(copies) = &self.copies
            && let Some(path) = copies.selected().await.map_err(crate::codex::managed::opencode::explain)?
        {
            crate::codex::managed::opencode::managed_launch(path, &self.place)?
        } else {
            self.launch().await.ok_or_else(|| self.missing())?
        };
        if self.is_antigravity() {
            self.prepare_antigravity(&mut l).await?;
        }
        if let Some(digest) = &self.registry_digest {
            crate::manage::registry::verify(&l.program, digest).await?;
        }
        l.cwd = errand.cwd.clone().or(l.cwd);
        let (mut tools, mut cell) = (errand.tools.clone(), None);
        let confinement_error = |err: Error| {
            if goal_review {
                let detail = err.detail.as_deref().unwrap_or(&err.message);
                return self.review_isolation_error().detail(fault::scrub(detail));
            }
            err
        };
        if confined {
            errand.bridge = self.bridge.as_ref().map(|b| b.program.clone());
            let (inside, c) =
                cell::shut_in(l, &self.home(), &self.about.hosts, errand).await.map_err(confinement_error)?;
            (l, tools, cell) = (inside, c.gate.tools(), Some(c));
        }
        let (peer, news) = Peer::start(&l, true).map_err(|e| match e.code {
            Code::Missing if !goal_review => self.missing(),
            _ => confinement_error(e),
        })?;
        Ok(Live { peer, news, hello: Value::Null, tools, goal_review, watch: Default::default(), cell })
    }

    /// Start it and introduce ourselves. No session, no account, no effects.
    async fn open(&self, errand: Errand) -> Result<Live> {
        let mut live = self.start(errand).await?;
        if let Err(e) = self.initialize(&mut live).await {
            live.peer.stop_and_wait().await;
            return Err(e);
        }
        Ok(live)
    }

    async fn initialize(&self, live: &mut Live) -> Result<()> {
        let mut hello = json!({
            "protocolVersion": 1,
            // It reads, writes and runs things itself, so we offer no files and no terminal.
            "clientCapabilities": { "fs": { "readTextFile": false, "writeTextFile": false }, "terminal": false },
            "clientInfo": { "name": "chausar", "title": "Chausar", "version": env!("CARGO_PKG_VERSION") },
        });
        if self.is_opencode() {
            // Version 1 sends these notices only to a client that asks for them.
            hello["clientCapabilities"]["session"] = json!({ "compaction": {} });
        }
        live.hello = self.ask(live, "initialize", hello, QUICK).await?;
        if live.hello["protocolVersion"] != 1 {
            let said = format!("protocol version {}", live.hello["protocolVersion"]);
            return Err(fault::protocol(&self.about.id, &self.about.name, said));
        }
        self.known.lock().unwrap_or_else(|p| p.into_inner()).hello = Some(live.hello.clone());
        Ok(())
    }

    /// Call while nothing else is expected. What it sends meanwhile is the past being repeated.
    async fn call(
        live: &mut Live,
        method: &str,
        params: Value,
        limit: Duration,
    ) -> std::result::Result<Value, CallError> {
        let Live { peer, news, watch, .. } = live;
        let answer = {
            let mut call = std::pin::pin!(peer.call(method, params, limit));
            loop {
                tokio::select! {
                    r = &mut call => break r,
                    Some(m) = news.recv() => {
                        watch.hear(&m);
                        Self::decline(peer, m).await;
                    }
                }
            }
        };
        while let Ok(m) = news.try_recv() {
            watch.hear(&m);
            Self::decline(peer, m).await;
        }
        answer
    }
    async fn decline(peer: &Peer, m: Incoming) {
        if let Incoming::Ask { id, .. } = m {
            peer.refuse(id, -32601, "not supported").await;
        }
    }
    async fn ask(&self, live: &mut Live, method: &str, params: Value, limit: Duration) -> Result<Value> {
        match Self::call(live, method, params, limit).await {
            Ok(v) => Ok(v),
            Err(e) => Err(self.explain(live, e).await),
        }
    }

    async fn explain(&self, live: &Live, e: CallError) -> Error {
        let (id, name) = (&*self.about.id, &*self.about.name);
        match e {
            CallError::Blocked(e) => e,
            CallError::Refused(e) => self.sort(&e),
            CallError::Timeout => fault::down(id, name).detail("no answer in time"),
            CallError::Gone => {
                live.peer.ended().await;
                let words = live.peer.last_words();
                if live.goal_review && words.lines().any(|line| line.starts_with("sandbox-exec:")) {
                    return self.review_isolation_error().detail(fault::scrub(&words));
                }
                let low = words.to_lowercase();
                let e = if low.contains("not logged in")
                    || low.contains("please log in")
                    || low.contains("login required")
                    || (self.is_antigravity() && low.contains("please sign in"))
                {
                    self.auth_required()
                } else {
                    fault::lost(id, name)
                };
                if self.is_antigravity() { e } else { e.detail(fault::scrub(&words)) }
            }
        }
    }
    /// A program that could not reach its service rarely says so.
    fn or_shut_out(&self, e: Error, seen: &Seen) -> Error {
        let hosts = seen.refused();
        let puzzling = matches!(e.code, Code::Unavailable | Code::Timeout | Code::InvalidInput)
            && fault::why(&e) != Some(fault::reason::CONTEXT_FULL);
        if hosts.is_empty() || !puzzling {
            return e;
        }
        let other = fault::shut_out(&self.about.id, &self.about.name, &hosts);
        other.detail(format!("{} {}", e.message, e.detail.unwrap_or_default()))
    }
    /// The protocol names only a missing sign-in. The rest is in each program's own words.
    fn sort(&self, e: &RpcError) -> Error {
        let (id, name) = (&*self.about.id, &*self.about.name);
        if id == cursor::ID
            && e.code != -32000
            && let Some(billing) = [Some(e.message.as_str()), e.data.as_str(), e.data["message"].as_str()]
                .into_iter()
                .flatten()
                .find_map(cursor::Billing::from_notice)
        {
            return billing.error();
        }
        let all = format!("{} {}", e.message, e.data).to_lowercase();
        let has = |w: &[&str]| w.iter().any(|w| all.contains(w));
        if self.is_antigravity() && e.code == -32602 && e.message.starts_with("Unknown model ID:") {
            return fault::no_model(id, name, None);
        }
        let detail = if self.is_antigravity() {
            format!("ACP error {}", e.code)
        } else {
            fault::scrub(&CallError::Refused(e.clone()).to_string())
        };
        if e.code == -32000
            || (self.is_antigravity() && has(&["please sign in", "authentication required"]))
            || has(&[
                "unauthorized",
                "unauthenticated",
                "invalid api key",
                "api key not",
                "not logged in",
                "\"401\"",
                "401 ",
            ])
        {
            self.auth_required()
        } else if has(&["insufficient_quota", "insufficient credit", "credit balance", "billing"]) {
            fault::spent(id, name)
        } else if has(&[
            "rate limit",
            "rate_limit",
            "resource_exhausted",
            "quota",
            "too many requests",
            "usage limit",
        ]) {
            fault::limited(id, name, None)
        } else if has(&[
            "context length",
            "context window",
            "prompt is too long",
            "maximum context",
            "context_length",
        ]) {
            fault::too_long(id)
        } else if has(&["overloaded", "unavailable", "timed out", "econnre", "enotfound", "bad gateway"]) {
            fault::down(id, name)
        } else {
            return fault::rejected(id, name, detail);
        }
        .detail(detail)
    }
}

#[async_trait]
impl Runtime for Acp {
    fn prompt_tool(&self, operation: &str) -> String {
        operation.replace('.', "_")
    }

    fn capabilities(&self) -> Capabilities {
        // Before it was ever started, promise little.
        self.able(&self.known().hello.unwrap_or_default())
    }
    fn accepts_saved_session(&self) -> bool {
        // An empty cache after restart says nothing about this saved session.
        // The live handshake still decides whether to load it or replay history.
        self.known().hello.as_ref().is_none_or(|hello| can(hello).sessions)
    }
    fn unattributed_tool_steps(&self) -> bool {
        true
    }
    async fn models(&self) -> Result<Vec<ModelInfo>> {
        Ok(self.known().models)
    }

    async fn turn(&self, mut req: TurnRequest, events: mpsc::Sender<TurnEvent>) -> Result<Ended> {
        crate::jail::extra_folders(&mut req, &events).await;
        let seen = Seen::default();
        self.work(req, events, &seen, false, None).await.map_err(|e| self.or_shut_out(e, &seen))
    }

    async fn turn_with_voice(
        &self,
        mut req: TurnRequest,
        events: mpsc::Sender<TurnEvent>,
        receipts: &mut Option<Steering>,
        voice: crate::VoiceAttachment,
    ) -> Result<Ended> {
        *receipts = None;
        crate::jail::extra_folders(&mut req, &events).await;
        let seen = Seen::default();
        self.work(req, events, &seen, false, Some(voice)).await.map_err(|e| {
            // RPC errors and program stderr can include the rejected prompt.
            let mut error = self.or_shut_out(e, &seen);
            error.detail = None;
            error
        })
    }

    async fn goal_review_turn(&self, mut req: TurnRequest, events: mpsc::Sender<TurnEvent>) -> Result<Ended> {
        req.own_tools = false;
        req.network = false;
        req.extra_dirs.clear();
        req.session = None;
        let seen = Seen::default();
        self.work(req, events, &seen, true, None).await.map_err(|e| self.or_shut_out(e, &seen))
    }

    async fn compact(&self, session: &str) -> Result<Option<String>> {
        self.shorten(session).await
    }

    async fn forget(&self, session: &str) -> Result<bool> {
        if self.known().hello.is_some_and(|h| !deletes(&h)) {
            return Ok(false); // It has no way to be told.
        }
        let id = split(session).0;
        let mut busy = self.claim(Some(id))?;
        let mut live = self.open(Errand::default()).await?;
        if !deletes(&live.hello) {
            return Ok(false);
        }
        busy.until_exit(live.peer.gone());
        let result = match Self::call(&mut live, "session/delete", json!({ "sessionId": id }), QUICK).await {
            Ok(_) => Ok(true),
            Err(CallError::Refused(e)) if e.code == -32002 => Ok(true),
            Err(e) => Err(self.explain(&live, e).await),
        };
        if result.is_ok() {
            live.peer.finish(Duration::from_secs(5)).await;
        } else {
            live.peer.stop_and_wait().await;
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_goal_review_requires_available_local_confinement() {
        for elsewhere in [false, true] {
            let program = Program { elsewhere, ..Program::custom("fixture", "Fixture", "fixture", &[]) };
            let acp = Acp::new(program, None, PathBuf::new());
            for available in [false, true] {
                let confined = available && !elsewhere;
                assert_eq!(acp.confinement(false, available).unwrap(), confined);
                if confined {
                    assert!(acp.confinement(true, available).unwrap());
                } else {
                    let error = acp.confinement(true, available).unwrap_err();
                    let reason = if elsewhere { "background_service" } else { "confinement_unavailable" };
                    assert_eq!(error.code, Code::NotAllowedNow);
                    assert_eq!(error.data.unwrap()["reason_code"], reason);
                    assert!(error.recovery.is_some());
                }
            }
        }
    }
}
