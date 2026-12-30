//! One running `codex app-server` and the conversations open in it.

use super::answers::{Answer, answer};
use super::items::SERVER;
use crate::fault;
use crate::process::Launch;
use crate::rpc::{CallError, Incoming, Peer};
use crate::runtime::*;
use chausar_kernel::{Error, Result};
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, oneshot, watch};

pub const QUICK: Duration = Duration::from_secs(30);
const MODELS_FRESH: Duration = Duration::from_secs(600);

/// Put consent in the same queue as completion. Even a request immediately after the
/// turn/start reply must wait for the confirmed turn id, and an ended turn cannot consent.
pub enum Note {
    Event(String, Value),
    Mcp { turn: String, reply: oneshot::Sender<bool> },
    PrivateInput { turn: String },
}

#[derive(Default)]
struct SignIn {
    pending: Option<String>,
    // A completion can reach the dispatcher before login/start wakes its caller.
    completed: Option<String>,
}

pub struct Server {
    pub peer: Arc<Peer>,
    pub(super) activity: watch::Sender<super::idle::Activity>,
    pub version: Option<String>,
    routes: Mutex<HashMap<String, mpsc::UnboundedSender<Note>>>,
    /// MCP servers from the owner's own Codex settings, which Chausar's runs must not inherit.
    theirs: Vec<String>,
    models: Mutex<Option<(Instant, Vec<ModelInfo>)>>,
    login: Mutex<SignIn>,
    auth_mode: Mutex<Option<Value>>,
    changed: watch::Sender<u64>,
}
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

impl Server {
    pub async fn start(
        launch: &Launch,
        changed: watch::Sender<u64>,
        require_file: bool,
    ) -> Result<Arc<Server>> {
        let (peer, incoming) = Peer::start(launch, false)?;
        let hello = json!({
            "clientInfo": { "name": "chausar", "title": "Chausar", "version": env!("CARGO_PKG_VERSION") },
            "capabilities": { "experimentalApi": false, "requestAttestation": false }
        });
        let who = peer.call("initialize", hello, QUICK).await.map_err(|e| match e {
            CallError::Refused(_) => fault::protocol(super::ID, super::NAME, &e),
            _ => fault::down(super::ID, super::NAME).detail(format!("{e}: {}", peer.last_words())),
        })?;
        peer.note("initialized", json!({})).await;
        // "chausar/0.178.0 (Mac OS ...)": our own name, then Codex's version.
        let version = who["userAgent"]
            .as_str()
            .and_then(|u| u.split_whitespace().next()?.split_once('/'))
            .map(|(_, v)| v.to_string());
        let config =
            peer.call("config/read", json!({ "includeLayers": false }), QUICK).await.unwrap_or_default();
        // Kept anywhere but a file in our folder, a sign-in could be the owner's own.
        if require_file && config["config"]["cli_auth_credentials_store"] != "file" {
            peer.stop();
            return Err(
                fault::down(super::ID, super::NAME).detail("Codex did not confirm isolated file storage")
            );
        }
        if let Some(store) = config["config"]["cli_auth_credentials_store"].as_str().filter(|s| *s != "file")
        {
            peer.stop();
            return Err(fault::down(super::ID, super::NAME)
                .detail(format!("it keeps its sign-in in \"{store}\", not in a file in its folder")));
        }
        let theirs = config["config"]["mcp_servers"].as_object().map(|o| o.keys().cloned().collect());
        let server = Arc::new(Server {
            peer,
            version,
            activity: watch::Sender::new(Default::default()),
            routes: Mutex::default(),
            theirs: theirs.unwrap_or_default(),
            models: Mutex::default(),
            login: Mutex::default(),
            auth_mode: Mutex::default(),
            changed,
        });
        tokio::spawn(dispatch(Arc::downgrade(&server), incoming));
        Ok(server)
    }

    pub async fn call(&self, method: &str, params: Value) -> Result<Value, CallError> {
        self.peer.call(method, params, QUICK).await
    }

    pub(super) async fn call_guarded(
        &self,
        method: &str,
        params: Value,
        guard: &DispatchGuard,
    ) -> Result<Value, CallError> {
        self.peer.call_dispatch_guarded(method, params, QUICK, Some(guard.clone())).await
    }

    /// Receive a conversation's notifications. `None` when a turn is already running in it.
    pub fn follow(&self, thread: &str) -> Option<mpsc::UnboundedReceiver<Note>> {
        let mut routes = lock(&self.routes);
        if routes.contains_key(thread) {
            return None;
        }
        let (tx, rx) = mpsc::unbounded_channel();
        routes.insert(thread.into(), tx);
        Some(rx)
    }
    pub fn unfollow(&self, thread: &str) {
        lock(&self.routes).remove(thread);
    }

    /// Settings for one conversation. The owner's own plugins, apps, hooks and MCP servers stay
    /// out: a Chausar run gets Chausar's tools and Codex's own shell and editor, nothing else.
    /// Codex ignores names it does not know here (as start-up flags they would be fatal).
    ///
    /// Without `own_tools` its shell, editor and helpers go as well. With some models a script
    /// runner and a patch tool stay whatever we say, so the caller also makes the sandbox read-only.
    /// What each setting really removes was measured: `tests/codex_own_tools.rs`.
    pub fn settings(&self, mcp: Option<&McpAddress>, network: bool, own_tools: bool) -> Value {
        let off = [
            "apps",
            "plugins",
            "hooks",
            "memories",
            "multi_agent",
            "computer_use",
            "browser_use",
            "in_app_browser",
            "tool_suggest",
        ];
        let own = ["shell_tool", "unified_exec", "view_image", "goals", "image_generation", "sleep_tool"];
        let own = own.iter().filter(|_| !own_tools);
        let features: Map<String, Value> =
            off.iter().chain(own).map(|f| (f.to_string(), false.into())).collect();
        let mut servers: Map<String, Value> =
            self.theirs.iter().map(|n| (n.clone(), json!({ "enabled": false }))).collect();
        if let Some(m) = mcp {
            servers.insert(
                SERVER.into(),
                json!({
                    "url": m.url,
                    "http_headers": { "Authorization": format!("Bearer {}", m.token) },
                    "default_tools_approval_mode": "approve",
                    "required": true,
                    "enabled": true,
                    "startup_timeout_sec": 20,
                    "tool_timeout_sec": 3600
                }),
            );
        }
        let mut all = json!({
            "features": features,
            "mcp_servers": servers,
            "web_search": if network && own_tools { "live" } else { "disabled" },
            "skills": { "include_instructions": false },
            // A project file is a draft. Only the reviewed profile is sent as instructions.
            "project_doc_max_bytes": 0,
            // Helpers would work unseen, and `multi_agent` alone does not take them away.
            "agents": { "enabled": false },
            "notify": []
        });
        if network && own_tools {
            all["features"]["network_proxy"] = true.into(); // without it nothing looks at addresses
        }
        all
    }

    pub async fn models(&self) -> Result<Vec<ModelInfo>, CallError> {
        if let Some((at, m)) = &*lock(&self.models)
            && at.elapsed() < MODELS_FRESH
        {
            return Ok(m.clone());
        }
        let revision = *self.changed.borrow();
        let mut ids = HashSet::new();
        let out = self
            .catalogue(false)
            .await?
            .iter()
            .filter(|m| m["hidden"] != true)
            .map(model)
            .filter(|m| !m.id.trim().is_empty() && ids.insert(m.id.clone()))
            .collect::<Vec<_>>();
        let mut cache = lock(&self.models);
        if *self.changed.borrow() != revision {
            return Err(CallError::Blocked(fault::stopped()));
        }
        *cache = Some((Instant::now(), out.clone()));
        Ok(out)
    }

    async fn catalogue(&self, hidden: bool) -> Result<Vec<Value>, CallError> {
        let mut seen = HashSet::new();
        let mut out = vec![];
        let mut args = json!({"cursor":null,"includeHidden":hidden});
        for _ in 0..20 {
            let mut page = self.call("model/list", args.clone()).await?;
            let Some(data) = page.get_mut("data").and_then(Value::as_array_mut) else { break };
            out.append(data);
            match &page["nextCursor"] {
                Value::Null => return Ok(out),
                Value::String(cursor) if !cursor.is_empty() && seen.insert(cursor.clone()) => {
                    args["cursor"] = cursor.clone().into();
                }
                _ => break,
            }
        }
        Err(CallError::Blocked(fault::protocol(super::ID, super::NAME, "incomplete model list")))
    }

    /// The name this model uses for an effort, or the closest one it has.
    pub async fn effort(&self, model: Option<&str>, want: Effort) -> Option<String> {
        let list = self.catalogue(true).await.ok()?;
        let m = match model {
            Some(id) => list.iter().find(|m| m["model"] == id || m["id"] == id)?,
            None => list.iter().find(|m| m["isDefault"] == true)?,
        };
        let names = m["supportedReasoningEfforts"].as_array()?;
        let names = names.iter().filter_map(|e| e["reasoningEffort"].as_str());
        closest(names, want).map(str::to_string)
    }

    /// A sign-in was started here and has not finished.
    pub fn signing_in(&self) -> bool {
        lock(&self.login).pending.is_some()
    }
    pub fn expect_login(&self, id: Option<String>) -> Option<String> {
        let mut login = lock(&self.login);
        let early = login.completed.take();
        std::mem::replace(&mut login.pending, id.filter(|id| Some(id) != early.as_ref()))
    }
}
impl Drop for Server {
    fn drop(&mut self) {
        self.peer.stop();
    }
}

const RANKS: &[(&str, i32)] =
    &[("none", 0), ("minimal", 1), ("low", 2), ("medium", 3), ("high", 4), ("xhigh", 5), ("max", 6)];
fn rank(name: &str) -> Option<i32> {
    RANKS.iter().find(|r| r.0 == name).map(|r| r.1)
}
fn wanted(e: Effort) -> i32 {
    match e {
        Effort::Minimal => 1,
        Effort::Low => 2,
        Effort::Medium => 3,
        Effort::High => 4,
        Effort::Max => 6,
    }
}
/// The nearest effort by rank, the cheaper one on a tie. Names we do not know are left alone.
pub fn closest<'a>(names: impl Iterator<Item = &'a str>, want: Effort) -> Option<&'a str> {
    let w = wanted(want);
    names.filter_map(|n| Some((n, rank(n)?))).min_by_key(|(_, r)| ((r - w).abs(), *r)).map(|(n, _)| n)
}
pub fn efforts<'a>(names: impl Iterator<Item = &'a str>) -> Vec<Effort> {
    let have: Vec<i32> = names.filter_map(rank).collect();
    [Effort::Minimal, Effort::Low, Effort::Medium, Effort::High, Effort::Max]
        .into_iter()
        .filter(|e| have.contains(&wanted(*e)) || (*e == Effort::Max && have.contains(&5)))
        .collect()
}

fn model(m: &Value) -> ModelInfo {
    let names = m["supportedReasoningEfforts"].as_array().into_iter().flatten();
    let efforts = efforts(names.filter_map(|e| e["reasoningEffort"].as_str()));
    let images = m["inputModalities"].as_array().is_none_or(|a| a.iter().any(|x| x == "image"));
    let text = |k: &str| m[k].as_str().filter(|v| !v.trim().is_empty()).map(str::to_string);
    let id = text("model").or_else(|| text("id")).unwrap_or_default();
    ModelInfo {
        name: text("displayName").unwrap_or_else(|| id.clone()),
        id,
        description: text("description").filter(|d| !d.is_empty()),
        context_window: m["contextWindow"].as_u64().filter(|v| *v > 0),
        max_output: m["maxOutputTokens"].as_u64().filter(|v| *v > 0),
        capabilities: Capabilities { images, reasoning: !efforts.is_empty(), ..super::capabilities() },
        efforts,
        hosted: None,
        is_default: m["isDefault"] == true,
    }
}

/// Answer questions at once and hand news to whoever follows the conversation it is about.
async fn dispatch(server: Weak<Server>, mut incoming: mpsc::Receiver<Incoming>) {
    while let Some(message) = incoming.recv().await {
        let Some(s) = server.upgrade() else { return };
        match message {
            Incoming::Ask { id, method, params } => {
                tracing::info!(method, "Codex asked for a decision");
                if method == "item/tool/requestUserInput"
                    && super::answers::has_private_question(&params)
                    && let (Some(thread), Some(turn)) =
                        (params["threadId"].as_str(), params["turnId"].as_str())
                    && let Some(route) = lock(&s.routes).get(thread).cloned()
                {
                    let _ = route.send(Note::PrivateInput { turn: turn.into() });
                }
                if method == "mcpServer/elicitation/request"
                    && let (Some(thread), Some(turn)) =
                        (params["threadId"].as_str(), params["turnId"].as_str())
                    && let Some(route) = lock(&s.routes).get(thread).cloned()
                {
                    let (reply, wait) = oneshot::channel();
                    let _ = route.send(Note::Mcp { turn: turn.into(), reply });
                    let peer = s.peer.clone();
                    tokio::spawn(async move {
                        let live = matches!(tokio::time::timeout(QUICK, wait).await, Ok(Ok(true)));
                        peer.reply(id, super::answers::mcp(&params, live)).await;
                    });
                    continue;
                }
                match answer(&method, &params) {
                    Answer::Give(v) => s.peer.reply(id, v).await,
                    Answer::Refuse(why) => s.peer.refuse(id, -32601, why).await,
                }
            }
            Incoming::Note { method, params } => s.note(method, params),
        }
    }
    if let Some(s) = server.upgrade() {
        // Dropping the senders tells every running turn that Codex is gone.
        lock(&s.routes).clear();
    }
}
impl Server {
    fn note(&self, method: String, params: Value) {
        match method.as_str() {
            "account/login/completed" => {
                let mine = {
                    let mut login = lock(&self.login);
                    if login.pending.is_none() {
                        login.completed = super::text(&params["loginId"]);
                    }
                    login.pending.take_if(|l| params["loginId"].is_null() || params["loginId"] == l.as_str())
                };
                if mine.is_some() || params["success"] == true {
                    self.login_ended();
                    self.changed.send_modify(|n| *n += 1);
                    lock(&self.models).take();
                }
                return;
            }
            "account/updated" => {
                let mut mode = lock(&self.auth_mode);
                // Sent on every start too, so only a real change counts.
                if mode.as_ref().is_some_and(|m| *m != params["authMode"]) {
                    self.changed.send_modify(|n| *n += 1);
                    lock(&self.models).take();
                }
                *mode = Some(params["authMode"].clone());
                return;
            }
            "warning" | "configWarning" | "deprecationNotice" | "guardianWarning" => {
                tracing::debug!(method, "{}", fault::scrub(&params.to_string()));
            }
            _ => {}
        }
        if let Some(thread) = params["threadId"].as_str() {
            let route = lock(&self.routes).get(thread).cloned();
            if let Some(r) = route {
                let _ = r.send(Note::Event(method, params));
            }
        }
    }
}

/// What an RPC failure means when it is not about a conversation.
pub fn failed(e: CallError, peer: &Peer) -> Error {
    match &e {
        CallError::Blocked(e) => e.clone(),
        CallError::Gone => fault::lost(super::ID, super::NAME).detail(peer.last_words()),
        CallError::Timeout => fault::down(super::ID, super::NAME).detail(&e),
        CallError::Refused(r)
            if r.message.contains("authentication required") || r.message.contains("401") =>
        {
            fault::auth(super::ID, super::NAME).detail(fault::scrub(&r.message))
        }
        CallError::Refused(r) => fault::protocol(super::ID, super::NAME, fault::scrub(&r.message)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn efforts_map_to_the_nearest_supported_name() {
        let all = ["low", "medium", "high", "xhigh", "max", "ultra", "persistent"];
        assert_eq!(closest(all.into_iter(), Effort::Minimal), Some("low"));
        assert_eq!(closest(all.into_iter(), Effort::Max), Some("max"));
        assert_eq!(closest(["low", "medium", "high"].into_iter(), Effort::Max), Some("high"));
        assert_eq!(closest(["brand-new"].into_iter(), Effort::Low), None);
        assert_eq!(efforts(all.into_iter()), vec![Effort::Low, Effort::Medium, Effort::High, Effort::Max]);
    }
}
