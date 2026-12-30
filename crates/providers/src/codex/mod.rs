//! Codex through `codex app-server`: one long-lived process per sign-in, JSON-RPC over stdio.
//!
//! Protocol facts this relies on, seen with 0.178.0-alpha.5 (`docs/verification/providers.md`):
//! - Resuming a conversation that is still loaded keeps its old settings, including the MCP token.
//!   So every turn ends with `thread/unsubscribe`, which unloads it, and starts with a fresh
//!   `thread/resume` that carries this run's token.
//! - New `developerInstructions` on resume do not reach the model. Changed instructions are added
//!   with `thread/inject_items`, and our session id remembers which instructions it last saw.
//! - Steering an idle conversation is refused, so late steering is handed back.
//! - A turn that fails with `responseStreamDisconnected` is over and stays in the conversation, which
//!   is still loaded. It goes on once, in a new turn there, if nothing is in doubt (`recovery`).

mod account;
pub(crate) use account::owner_key;
mod answers;
mod health;
mod items;
mod login;
pub(crate) mod managed;
mod reach;
pub mod recovery;
mod server;

use crate::private::Private;
use crate::process::Launch;
use crate::rpc::CallError;
use crate::runtime::*;
use crate::{fault, paths, schema};
use async_trait::async_trait;
use chausar_kernel::{Error, Ms, Result};
use health::limits;
use items::{Finish, Mapper};
use login::Login;
use serde_json::{Value, json};
use server::{Note, Server, failed};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{Mutex, mpsc, watch};

pub const ID: &str = "codex";
/// Codex keeps a sign-in in the keychain when it may. There one could be mixed up with the owner's
/// own, so ours is always a file in our folder.
pub const IN_A_FILE: &str = "cli_auth_credentials_store=\"file\"";

pub const NAME: &str = "Codex";
/// After a conversation shortened itself, what it still knows of changed instructions is unsure.
const STALE: &str = "0";

pub(crate) fn capabilities() -> Capabilities {
    Capabilities {
        tools: true,
        images: true,
        files: true,
        audio: false,
        reasoning: true,
        steer: true,
        sessions: true,
        compact: true,
        structured: true,
        executes: true,
    }
}

fn system() -> Option<PathBuf> {
    paths::find("codex").or_else(|| paths::find("/Applications/Codex.app/Contents/Resources/codex"))
}

pub struct Codex {
    named: Option<account::Named>,
    pub(crate) clock: chausar_kernel::Clock,
    pub(crate) copies: Option<managed::Copies>,
    /// A fixed program, for tests and odd installs. Otherwise it is looked for.
    program: Option<Launch>,
    /// Codex's own folder for Chausar: its sign-in, settings and conversations. Never the owner's
    /// `~/.codex`, whose conversations their Codex app lists.
    home: Home,
    live: Arc<Mutex<Option<Arc<Server>>>>,
    changed: watch::Sender<u64>,
    /// How long the app server stays without work before it is ended. The next need starts it again
    /// and its conversations are where they were, in its folder.
    idle: Duration,
}
/// Ends the app server once nobody has used it for `idle`: no turn holds it and no sign-in waits.
/// Whoever needs it next starts a new one.
async fn end_when_idle(
    live: std::sync::Weak<Mutex<Option<Arc<Server>>>>,
    server: std::sync::Weak<Server>,
    idle: Duration,
) {
    let look = (idle / 4).clamp(Duration::from_millis(20), Duration::from_secs(30));
    let mut quiet_since = tokio::time::Instant::now();
    loop {
        tokio::time::sleep(look).await;
        let (Some(live), Some(s)) = (live.upgrade(), server.upgrade()) else { return };
        if s.peer.is_gone() {
            return;
        }
        // Ours and the one in `live`: anything more is a turn or a call in progress.
        if Arc::strong_count(&s) > 2 || s.signing_in() {
            quiet_since = tokio::time::Instant::now();
            continue;
        }
        if quiet_since.elapsed() < idle {
            continue;
        }
        let mut held = live.lock().await;
        if held.as_ref().is_some_and(|h| Arc::ptr_eq(h, &s)) && Arc::strong_count(&s) == 2 {
            held.take();
            drop(held);
            tracing::debug!("Codex had nothing to do, so it was ended");
            s.peer.stop();
            return;
        }
    }
}

/// Long enough for a conversation's next message, short enough that nothing runs all day for nothing.
const IDLE: Duration = Duration::from_secs(10 * 60);
enum Home {
    /// Inside Chausar's own home.
    Kept(PathBuf),
    /// Gone with this value: tests, and anything built without a place.
    Passing(Private),
}

impl Default for Codex {
    fn default() -> Self {
        Self::new(None)
    }
}
impl Codex {
    /// With an empty folder of its own that goes when this does.
    pub fn new(program: Option<Launch>) -> Self {
        let home = match Private::new() {
            Ok(p) => Home::Passing(p),
            Err(_) => Home::Kept(std::env::temp_dir().join(chausar_kernel::new_id("codex"))),
        };
        Self {
            named: None,
            clock: Default::default(),
            copies: None,
            program,
            home,
            live: Arc::default(),
            changed: watch::Sender::new(0),
            idle: IDLE,
        }
    }
    /// With its folder at `home`, made if missing and closed to other users of this computer.
    pub fn at(program: Option<Launch>, home: PathBuf) -> Self {
        Self {
            named: None,
            clock: Default::default(),
            copies: None,
            program,
            home: Home::Kept(home),
            live: Arc::default(),
            changed: watch::Sender::new(0),
            idle: IDLE,
        }
    }
    /// Another time without work before the app server is ended, for tests.
    pub fn with_idle(mut self, idle: Duration) -> Self {
        self.idle = idle;
        self
    }
    /// Its folder.
    pub fn home(&self) -> &Path {
        match &self.home {
            Home::Kept(p) => p,
            Home::Passing(p) => p.path(),
        }
    }
    async fn launch(&self) -> Result<Option<Launch>> {
        let mut l = match &self.program {
            Some(l) => l.clone(),
            None => {
                let selected = match &self.copies {
                    Some(copies) => copies.selected().await?,
                    None => None,
                };
                let Some(program) = selected.or_else(system) else {
                    return Ok(None);
                };
                Launch::new(program, &["app-server", "-c", IN_A_FILE])
            }
        };
        // Our folder on every start, whatever the environment says. One a test names is its own.
        if !l.env.iter().any(|(k, _)| k == "CODEX_HOME") {
            l.env.push(("CODEX_HOME".into(), self.home().display().to_string()));
        }
        Ok(Some(l))
    }
    async fn server(&self) -> Result<Arc<Server>> {
        let mut live = self.live.lock().await;
        self.check_registered()?;
        self.check_folder()?;
        if let Some(s) = live.as_ref().filter(|s| !s.peer.is_gone()) {
            return Ok(s.clone());
        }
        paths::load().await;
        let launch = self.launch().await?.ok_or_else(|| fault::not_installed(ID, NAME))?;
        crate::private::only_ours(self.home())?;
        let s = Server::start(&launch, self.changed.clone(), self.named.is_some()).await?;
        *live = Some(s.clone());
        tokio::spawn(end_when_idle(Arc::downgrade(&self.live), Arc::downgrade(&s), self.idle));
        Ok(s)
    }

    /// Load the conversation for this turn, or start one. Returns its id, whether it is new, and
    /// the model in use.
    async fn open(
        &self,
        login: &Login,
        req: &TurnRequest,
        private: &Path,
        context: &DispatchGuard,
        reopen: Option<&recovery::Reopen>,
    ) -> Result<(String, bool, Option<String>)> {
        let s = &login.server;
        let mut config = s.settings(req.mcp.as_ref(), req.network, req.own_tools);
        if let (Some(all), Value::Object(rules)) = (config.as_object_mut(), reach::rules(req, private)) {
            all.extend(rules);
        }
        // Naming a `sandbox` here or with a turn would bring back the old one and drop the rules.
        let mut p = json!({ "cwd": req.cwd, "approvalPolicy": "never", "config": config });
        if let Some(m) = &req.model {
            p["model"] = m.as_str().into();
        }
        if let Some(old) = req.session.as_deref().filter(|s| !ours(s)) {
            tracing::info!(
                session = old,
                "a Codex conversation from the owner's own folder; starting anew from our messages"
            );
        }
        if let Some((thread, _)) = req.session.as_deref().filter(|s| ours(s)).map(split) {
            let mut again = p.clone();
            again["threadId"] = thread.into();
            again["excludeTurns"] = true.into();
            match s.call_guarded("thread/resume", again, context).await {
                Ok(r) if !reach::took(&r, req) => return Err(fault::no_rules(ID, NAME)),
                Ok(r) if r["thread"]["id"] != thread => return Err(fault::stopped()),
                Ok(r) => return Ok((thread.into(), false, text(&r["model"]))),
                // No turn/start has been sent. Unload the old tool token before
                // allowing a new attempt. An unconfirmed unload is ambiguous.
                Err(CallError::Timeout) if reopen.is_some() => {
                    let released = s
                        .call("thread/unsubscribe", json!({"threadId":thread}))
                        .await
                        .map_err(|_| fault::down(ID, NAME))?;
                    if released["status"] != "unsubscribed" {
                        return Err(fault::down(ID, NAME));
                    }
                    return Err(fault::down(ID, NAME).data(json!({
                        "provider": ID, "reason": fault::reason::REOPEN_TIMEOUT
                    })));
                }
                Err(e) if reopen.is_some_and(|r| r.retry) => return Err(failed(e, &s.peer)),
                // Deleted, archived or from another computer: carry on in a new one.
                Err(CallError::Refused(e)) => {
                    tracing::info!(error = %e.message, "Codex session could not be resumed");
                    login.verify(&req.cancel).await?;
                }
                Err(e) => return Err(failed(e, &s.peer)),
            }
        }
        p["serviceName"] = "chausar".into();
        if !req.system.is_empty() {
            p["developerInstructions"] = req.system.as_str().into();
        }
        let r = s.call_guarded("thread/start", p, context).await.map_err(|e| match &e {
            CallError::Refused(r) if r.message.contains(items::SERVER) => {
                Error::unavailable("Codex could not reach Chausar's tools.")
                    .recovery("Try again. If it keeps happening, restart Chausar.")
                    .detail(fault::scrub(&r.message))
            }
            _ => failed(e, &s.peer),
        })?;
        if !reach::took(&r, req) {
            return Err(fault::no_rules(ID, NAME));
        }
        let id = text(&r["thread"]["id"]).ok_or_else(|| fault::protocol(ID, NAME, "thread without an id"))?;
        Ok((id, true, text(&r["model"])))
    }

    /// When the plan's limit that stopped us resets.
    async fn resets_at(&self, s: &Server) -> Option<Ms> {
        let r = s.call("account/rateLimits/read", json!({})).await.ok()?;
        limits(&r).into_iter().filter(|l| l.used_percent >= 99.5).filter_map(|l| l.resets_at).max()
    }
    async fn explain(&self, s: &Server, e: &Value, model: Option<&str>) -> Error {
        let info = match &e["codexErrorInfo"] {
            Value::String(k) => k.clone(),
            Value::Object(o) => o.keys().next().cloned().unwrap_or_default(),
            _ => String::new(),
        };
        let error = match info.as_str() {
            "usageLimitExceeded" | "rateLimitExceeded" => fault::limited(ID, NAME, self.resets_at(s).await),
            "contextWindowExceeded" => fault::too_long(ID),
            "modelNotFound" => fault::no_model(ID, NAME, model),
            "cyberPolicy" | "bioPolicy" | "misalignmentPolicyViolation" => fault::refused(ID, NAME),
            k if k.contains("SpendLimit") || k == "sessionBudgetExceeded" => fault::spent(ID, NAME),
            _ if matches!(items::status(e), Some(401 | 403)) => fault::auth(ID, NAME),
            _ if items::status(e) == Some(429) => fault::limited(ID, NAME, None),
            "badRequest" => fault::rejected(ID, NAME, ""),
            _ => fault::down(ID, NAME),
        };
        error.detail(format!("{info}: {}", fault::scrub(e["message"].as_str().unwrap_or_default())))
    }
}

/// Our session id is Codex's thread id plus a mark for the instructions it was last given.
/// Marks a conversation as one in our own folder. One without it was kept in the owner's `~/.codex`
/// before Chausar had a folder of its own: it cannot be continued or deleted from here.
const OURS: &str = "@chausar";
fn split(session: &str) -> (&str, &str) {
    let (thread, mark) = session.split_once('#').unwrap_or((session, STALE));
    (thread.strip_suffix(OURS).unwrap_or(thread), mark)
}
fn ours(session: &str) -> bool {
    session.split_once('#').map_or(session, |(t, _)| t).ends_with(OURS)
}
fn session_of(thread: &str, mark: &str) -> String {
    format!("{thread}{OURS}#{mark}")
}
fn mark(system: &str) -> String {
    let mut h = DefaultHasher::new();
    system.hash(&mut h);
    format!("{:08x}", h.finish() as u32)
}
fn text(v: &Value) -> Option<String> {
    v.as_str().filter(|s| !s.is_empty()).map(str::to_string)
}
fn input(parts: &[Input]) -> Vec<Value> {
    parts
        .iter()
        .map(|p| match p {
            Input::Text { text } => json!({ "type": "text", "text": text, "text_elements": [] }),
            Input::Image { path, .. } => json!({ "type": "localImage", "path": path }),
            Input::File { path, name, mime } => json!({
                "type": "text", "text_elements": [],
                "text": format!("Attached file \"{name}\" ({mime}) is at {}", path.display())
            }),
        })
        .collect()
}
fn message(role: &str, text: &str) -> Value {
    let kind = if role == "assistant" { "output_text" } else { "input_text" };
    json!({ "type": "message", "role": role, "content": [{ "type": kind, "text": text }] })
}

fn dispatch_guard(
    req: &TurnRequest,
    reopen: Option<Arc<recovery::Reopen>>,
    login: Arc<Login>,
    turn_input: bool,
) -> Result<DispatchGuard> {
    // Setup and injection carry private context but cannot start native work.
    let native = req.tools.native_prompt_guard(turn_input && req.own_tools)?;
    let private = req.prompt_guard.clone();
    let cancel = req.cancel.clone();
    Ok(Arc::new(move |write| {
        if cancel.is_cancelled() || reopen.as_ref().is_some_and(|r| !(r.allowed)(&r.access)) {
            return Err(fault::stopped());
        }
        if let Some(check) = &private {
            check()?;
        }
        login.current()?;
        if let Some(check) = &native {
            return check(write);
        }
        write();
        Ok(())
    }))
}

/// Whatever happens to the turn, even if its future is dropped: stop it and unload the thread.
struct Leave {
    server: Arc<Server>,
    thread: String,
    turn: Option<String>,
}
impl Leave {
    async fn now(mut self) {
        self.turn = None;
        let thread = std::mem::take(&mut self.thread);
        leave(&self.server, &thread, None).await;
    }
}
async fn leave(s: &Server, thread: &str, turn: Option<String>) {
    if let Some(t) = turn {
        let _ = s.call("turn/interrupt", json!({ "threadId": thread, "turnId": t })).await;
    }
    let _ = s.call("thread/unsubscribe", json!({ "threadId": thread })).await;
    s.unfollow(thread);
}
impl Drop for Leave {
    fn drop(&mut self) {
        if !self.thread.is_empty()
            && let Ok(rt) = tokio::runtime::Handle::try_current()
        {
            let (s, thread, turn) = (self.server.clone(), std::mem::take(&mut self.thread), self.turn.take());
            rt.spawn(async move { leave(&s, &thread, turn).await });
        }
    }
}

#[async_trait]
impl Runtime for Codex {
    fn prompt_tool(&self, operation: &str) -> String {
        operation.replace('.', "_")
    }

    fn capabilities(&self) -> Capabilities {
        capabilities()
    }
    fn tracks_native_prompt_dispatch(&self) -> bool {
        true
    }
    async fn models(&self) -> Result<Vec<ModelInfo>> {
        let s = self.server().await?;
        s.models().await.map_err(|e| failed(e, &s.peer))
    }

    async fn turn(&self, req: TurnRequest, events: mpsc::Sender<TurnEvent>) -> Result<Ended> {
        self.turn_tracked(req, events, &mut None).await
    }
    async fn turn_tracked(
        &self,
        req: TurnRequest,
        events: mpsc::Sender<TurnEvent>,
        receipts: &mut Option<Steering>,
    ) -> Result<Ended> {
        self.run_turn(req, events, receipts).await.map_err(|e| self.account_error(e))
    }

    async fn compact(&self, session: &str) -> Result<Option<String>> {
        if !ours(session) {
            return Ok(None); // not here to shorten: the next turn starts anew from our messages
        }
        let s = self.server().await?;
        let (thread, _) = split(session);
        let p = json!({ "threadId": thread, "excludeTurns": true, "approvalPolicy": "never", "sandbox": "read-only", "config": s.settings(None, false, true) });
        s.call("thread/resume", p).await.map_err(|e| failed(e, &s.peer))?;
        let Some(mut news) = s.follow(thread) else {
            return Err(Error::conflict("Codex is already working in this conversation."));
        };
        let guard = Leave { server: s.clone(), thread: thread.into(), turn: None };
        s.call("thread/compact/start", json!({ "threadId": thread }))
            .await
            .map_err(|e| failed(e, &s.peer))?;
        let mut map = Mapper::default();
        let wait = async {
            while let Some(note) = news.recv().await {
                let Note::Event(method, params) = note else { continue };
                if let (_, Some(f)) = map.on(&method, &params) {
                    return Some(f);
                }
            }
            None
        };
        let finish = tokio::time::timeout(Duration::from_secs(300), wait).await;
        let out = match finish {
            Ok(Some(Finish::Completed)) => Ok(Some(session_of(thread, STALE))),
            Ok(Some(Finish::Failed(e))) => Err(self.explain(&s, &e, None).await),
            Ok(_) => Err(fault::lost(ID, NAME)),
            Err(_) => Err(fault::down(ID, NAME).detail("compaction took over five minutes")),
        };
        guard.now().await;
        out
    }

    async fn forget(&self, session: &str) -> Result<bool> {
        Ok(self.remove_session(session).await? == SessionRemoval::Deleted)
    }

    async fn remove_session(&self, session: &str) -> Result<SessionRemoval> {
        // Kept in the owner's own Codex folder, which Chausar no longer opens: say it is still there.
        if !ours(session) {
            return Ok(SessionRemoval::Retained);
        }
        let s = self.server().await?;
        if self.named.is_some() {
            let login = Login::read(s.clone(), self.changed.subscribe()).await?;
            self.check_login(&login.account, false)?;
        }
        let thread = json!({ "threadId": split(session).0 });
        match s.call("thread/delete", thread.clone()).await {
            Ok(_) => Ok(SessionRemoval::Deleted),
            Err(CallError::Refused(e)) if e.code == -32601 => match s.call("thread/archive", thread).await {
                Ok(_) => Ok(SessionRemoval::Archived),
                Err(CallError::Refused(e)) if e.message.contains("already archived") => {
                    Ok(SessionRemoval::Archived)
                }
                Err(CallError::Refused(e)) if e.code == -32601 => Ok(SessionRemoval::Retained),
                Err(e) => Err(failed(e, &s.peer)),
            },
            Err(CallError::Refused(e))
                if e.message.contains("not found") || e.message.contains("no rollout") =>
            {
                // This may also be a thread already archived on disk.
                Ok(SessionRemoval::Retained)
            }
            Err(e) => Err(failed(e, &s.peer)),
        }
    }
}

impl Codex {
    async fn run_turn(
        &self,
        mut req: TurnRequest,
        events: mpsc::Sender<TurnEvent>,
        receipts: &mut Option<Steering>,
    ) -> Result<Ended> {
        let receipts = Steering::begin(receipts);
        std::fs::create_dir_all(&req.cwd)?;
        // Its sandbox compares real paths.
        req.cwd = req.cwd.canonicalize()?;
        crate::jail::extra_folders(&mut req, &events).await;
        if !req.own_tools && req.mcp.is_some() {
            // Include this in the instruction mark so transitions on resume inject the new rule.
            req.system.push_str(
                "\nYour own tools are read-only. If the task and your allowed Chausar tools permit it, \
                 request a file change through files.write with its workspace path and exact text, or a \
                 confined command through terminals.run with its exact command and workspace folder. \
                 Use tools_search and tools_call if needed. Never request extra folders or network access. \
                 If waiting_for_owner is returned, end the turn and wait for the result. Do not repeat the call.",
            );
        }
        let s = self.server().await?;
        let login = Login::read(s.clone(), self.changed.subscribe()).await?;
        let account = &login.account;
        self.check_login(account, false)?;
        req.tools.check_codex_login(recovery::identity(account).as_ref().map(|(_, label)| label.as_str()))?;
        let reopen = match req.reopen.take() {
            Some(check) => match check.verified(account) {
                Some(true) if req.session.as_deref().is_some_and(ours) => Some(Arc::new(check)),
                Some(false) => return Err(fault::stopped()),
                _ if check.retry => return Err(fault::stopped()),
                // An ordinary first attempt can still use a login the protocol
                // cannot identify. It cannot authorize a later retry.
                _ => None,
            },
            None => None,
        };
        let context = dispatch_guard(&req, reopen.clone(), login.clone(), false)?;
        let private = Private::new()?;
        let (thread, fresh, model) = tokio::select! {
            r = self.open(&login, &req, private.path(), &context, reopen.as_deref()) => r?,
            _ = req.cancel.cancelled() => return Err(fault::stopped()),
        };
        let Some(mut news) = s.follow(&thread) else {
            return Err(Error::conflict("Codex is already working in this conversation."));
        };
        let mut guard = Leave { server: s.clone(), thread: thread.clone(), turn: None };

        let known = req.session.as_deref().map(split).filter(|_| !fresh).map(|(_, m)| m.to_string());
        let now = mark(&req.system);
        let mut add = vec![];
        if fresh {
            add.extend(
                req.history.iter().map(|p| message(if p.from_agent { "assistant" } else { "user" }, &p.text)),
            );
        } else if known.as_deref() != Some(&now) && !req.system.is_empty() {
            add.push(message(
                "developer",
                &format!("These instructions replace all earlier ones:\n\n{}", req.system),
            ));
        }
        if !add.is_empty() {
            login.verify(&req.cancel).await?;
            s.call_guarded("thread/inject_items", json!({ "threadId": thread, "items": add }), &context)
                .await
                .map_err(|e| failed(e, &s.peer))?;
        }
        let session = session_of(&thread, &now);
        let _ =
            events.send(TurnEvent::Started { session: Some(session.clone()), model: model.clone() }).await;

        let mut p = json!({
            "threadId": thread,
            "input": input(&req.input),
            "summary": "auto",
        });
        if !req.own_tools {
            let text = "Codex cannot put all of its own tools away, so it was kept read-only: no commands, no changes to files, no web.";
            let _ = events.send(TurnEvent::Notice { text: text.into() }).await;
        }
        if let Some(e) = req.effort
            && let Some(name) = s.effort(model.as_deref(), e).await
        {
            p["effort"] = name.into();
        }
        let strict = req.output_schema.as_ref().and_then(schema::strict);
        match (&strict, &req.output_schema) {
            (Some(st), _) => p["outputSchema"] = st.clone(),
            (None, Some(sc)) => {
                let ask = Input::Text { text: schema::instruct(sc) };
                p["input"]
                    .as_array_mut()
                    .into_iter()
                    .for_each(|a| a.extend(input(std::slice::from_ref(&ask))));
            }
            _ => {}
        }
        let dispatch = dispatch_guard(&req, reopen, login.clone(), true)?;
        let mut next = p.clone();
        login.verify(&req.cancel).await?;
        let started = s.call_guarded("turn/start", p, &dispatch).await.map_err(|e| failed(e, &s.peer))?;
        let turn =
            text(&started["turn"]["id"]).ok_or_else(|| fault::protocol(ID, NAME, "turn without an id"))?;
        guard.turn = Some(turn.clone());
        if let Some(receipt) = recovery::accepted(account, &req, &session, &turn, fresh, model.clone()) {
            let _ = events.send(TurnEvent::CodexAccepted(receipt)).await;
        }
        let mut map = Mapper::of(&turn);

        let mut late = vec![];
        let mut end = self
            .follow(
                &login, &mut req, &events, &mut news, &mut map, &mut guard, &turn, &mut late, receipts,
                &dispatch,
            )
            .await;
        let mut continued = false;
        if matches!(&end, Ok(Finish::Failed(e)) if recovery::dropped(e)) && map.resumable() && late.is_empty()
        {
            let heard = tokio::select! {
                biased;
                _ = req.cancel.cancelled() => return Err(fault::stopped()),
                r = recovery::heard(&events) => r,
            };
            if heard && recovery::can_continue(account) {
                login.verify(&req.cancel).await?;
                tracing::info!(
                    "the connection to Codex's model dropped; continuing once in the same conversation"
                );
                continued = true;
                // What follows the request itself, such as the shape of the answer, still holds.
                let mut again = input(&[Input::Text { text: recovery::CONTINUE.into() }]);
                again.extend(next["input"].as_array().into_iter().flatten().skip(req.input.len()).cloned());
                next["input"] = again.into();
                guard.turn = None; // it has ended
                let started = s
                    .call_guarded("turn/start", next, &dispatch)
                    .await
                    .map_err(|e| recovery::unsure(failed(e, &s.peer)))?;
                let turn = text(&started["turn"]["id"]).filter(|t| *t != turn).ok_or_else(|| {
                    recovery::unsure(fault::protocol(ID, NAME, "continued turn without an id of its own"))
                })?;
                guard.turn = Some(turn.clone());
                map.resume(&turn);
                end = self
                    .follow(
                        &login, &mut req, &events, &mut news, &mut map, &mut guard, &turn, &mut late,
                        receipts, &dispatch,
                    )
                    .await;
            }
        }
        let settle = |e: Error| if continued { recovery::unsure(e) } else { e };
        drop(news); // Decline any queued consent before waiting for unsubscribe.
        let finish = match end {
            Ok(f) => f,
            Err(e) if fault::why(&e) == Some(fault::reason::LOST) => {
                if s.peer.ended().await {
                    guard.thread.clear(); // nobody left to tell
                }
                return Err(settle(e.detail(s.peer.last_words())));
            }
            Err(e) => return Err(settle(e)),
        };
        let out = match finish {
            Finish::Completed => {
                late.extend(leftover(&mut req.steer));
                let data = req.output_schema.as_ref().and_then(|sc| {
                    schema::answer(&map.answer, sc)
                        .inspect_err(|e| tracing::warn!(e, "Codex answer does not match"))
                        .ok()
                });
                let session = if map.compacted { session_of(&thread, STALE) } else { session };
                Ok(Ended {
                    session: Some(session),
                    model,
                    text: map.answer,
                    data,
                    usage: map.usage,
                    leftover: late,
                })
            }
            Finish::Interrupted if req.cancel.is_cancelled() => Err(fault::stopped()),
            Finish::Interrupted if map.locked_out => Err(fault::auth(ID, NAME)),
            Finish::Interrupted => Err(fault::lost(ID, NAME).detail("interrupted by Codex")),
            Finish::Failed(e) => Err(self.explain(&s, &e, model.as_deref()).await),
        };
        guard.now().await;
        out.map_err(settle)
    }
}

impl Codex {
    /// Pass news on until the turn ends, steering and stopping on the way.
    #[allow(clippy::too_many_arguments)]
    async fn follow(
        &self,
        login: &Login,
        req: &mut TurnRequest,
        events: &mpsc::Sender<TurnEvent>,
        news: &mut mpsc::UnboundedReceiver<Note>,
        map: &mut Mapper,
        guard: &mut Leave,
        turn: &str,
        late: &mut Vec<Input>,
        receipts: &mut Steering,
        dispatch: &DispatchGuard,
    ) -> Result<Finish> {
        let s = &login.server;
        let (mut steering, mut stopping) = (true, None::<tokio::time::Instant>);
        let thread = &guard.thread;
        let interrupt = s.call("turn/interrupt", json!({ "threadId": thread, "turnId": turn }));
        tokio::pin!(interrupt);
        let mut acknowledged = false;
        loop {
            if stopping.is_some() {
                // The pinned call below now owns the interruption, even if
                // this future is dropped while waiting for its response.
                guard.turn = None;
            }
            let give_up =
                stopping.unwrap_or_else(|| tokio::time::Instant::now() + Duration::from_secs(86_400));
            tokio::select! {
                biased;
                _ = req.cancel.cancelled(), if stopping.is_none() => {
                    stopping = Some(tokio::time::Instant::now() + Duration::from_secs(8));
                }
                // Some servers send turn/completed before acknowledging interrupt.
                // Keep reading while it is outstanding, and never send it twice.
                _ = &mut interrupt, if stopping.is_some() && !acknowledged => {
                    acknowledged = true;
                }
                _ = tokio::time::sleep_until(give_up), if stopping.is_some() => {
                    return if req.cancel.is_cancelled() { Err(fault::stopped()) } else { Err(fault::auth(ID, NAME)) };
                }
                n = news.recv() => {
                    let (method, params) = match n {
                        Some(Note::Event(method, params)) => (method, params),
                        Some(Note::Mcp { turn: asked, reply }) => {
                            let live = req.mcp.is_some() && asked == turn
                                && stopping.is_none() && !req.cancel.is_cancelled();
                            if live {
                                map.consented();
                            }
                            let _ = reply.send(live);
                            continue;
                        }
                        Some(Note::PrivateInput { turn: asked }) => {
                            if asked == turn && stopping.is_none() && !req.cancel.is_cancelled() {
                                let _ = events.send(TurnEvent::PrivateInput).await;
                            }
                            continue;
                        }
                        None if req.cancel.is_cancelled() => return Err(fault::stopped()),
                        None => return Err(fault::lost(ID, NAME)),
                    };
                    let (out, finish) = map.on(&method, &params);
                    for e in out {
                        // Account for work already done, but do not publish a
                        // late answer or restart progress after the owner stops.
                        if req.cancel.is_cancelled() && matches!(e, TurnEvent::Text { .. }
                            | TurnEvent::TextDelta { .. } | TurnEvent::Thinking { .. } | TurnEvent::Plan { .. }) {
                            continue;
                        }
                        let _ = events.send(e).await;
                    }
                    if let Some(f) = finish {
                        guard.turn = None;
                        return Ok(if req.cancel.is_cancelled() { Finish::Interrupted } else { f });
                    }
                    if map.locked_out && stopping.is_none() {
                        // Codex would keep retrying for half a minute with credentials that cannot work.
                        stopping = Some(tokio::time::Instant::now() + Duration::from_secs(8));
                    }
                }
                more = req.steer.recv(), if steering && stopping.is_none() => match more {
                    Some(parts) => {
                        let ticket = receipts.received();
                        let p = json!({ "threadId": thread, "expectedTurnId": turn, "input": input(&parts) });
                        login.verify(&req.cancel).await?;
                        let reply = tokio::select! {
                            biased;
                            _ = req.cancel.cancelled() => continue,
                            r = s.call_guarded("turn/steer", p, dispatch) => r,
                        };
                        if let Err(CallError::Blocked(error)) = reply {
                            return Err(error);
                        }
                        if reply.is_ok_and(|r| r["turnId"] == turn) {
                            receipts.confirm(ticket);
                            map.steered();
                        } else {
                            late.extend(parts);
                        }
                    }
                    None => steering = false,
                },
            }
        }
    }
}
