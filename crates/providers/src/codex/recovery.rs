//! Local, read-only evidence for one accepted turn. No discovery, login, model
//! request, thread resume or fallback. Never return the history or an RPC error.
//! Also the rules for going on once after Codex's connection to its model dropped.
use super::{Server, health, ours, split};
use crate::ProviderHub;
use crate::manage::{ProviderKind, ProviderState, store};
use crate::runtime::{DispatchGuard, Input, TurnEvent, TurnRequest};
use chausar_kernel::{Code, Error, HOUR, Kernel, Ms, Tx};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::sync::{Arc, Weak};
use std::time::Duration;
use tokio::sync::{Mutex, mpsc, watch};
use tokio::time::{Instant, timeout_at};

pub fn reopen_timeout(error: &chausar_kernel::Error) -> bool {
    error.code == chausar_kernel::Code::Unavailable
        && crate::fault::why(error) == Some(crate::fault::reason::REOPEN_TIMEOUT)
}

pub fn lost(error: &chausar_kernel::Error) -> bool {
    crate::fault::why(error) == Some(crate::fault::reason::LOST)
}

/// Sent in place of the request, which the conversation already holds.
pub(super) const CONTINUE: &str = "[From Chausar] The connection to your model dropped before you finished. \
     This is an automatic note, not a message from the owner, and it approves nothing. Carry on with the \
     request above from where it stopped. Do not repeat a finished step, a tool call that already has a \
     result, or a message you already completed. If you cannot tell whether something happened, say so and \
     do not do it again.";

/// Whether Codex itself reports that the connection to its model broke, after its own attempts to
/// restore it. The same error kind also carries limits and refusals in its words, so only words
/// known to mean a broken connection count.
pub(super) fn dropped(error: &Value) -> bool {
    let Some(info) = error["codexErrorInfo"].as_object().filter(|o| o.len() == 1) else { return false };
    let Some(info) = info.get("responseStreamDisconnected") else { return false };
    if !info["httpStatusCode"].is_null() {
        return false;
    }
    let said = [&error["message"], &error["additionalDetails"]].map(|v| v.as_str().unwrap_or_default());
    let said = said.join("\n").to_lowercase().replace("stream disconnected before completion", "");
    let any = |words: &[&str]| words.iter().any(|w| said.contains(w));
    any(&[
        "stream closed before",
        "connection",
        "websocket",
        "network error",
        "idle timeout waiting for",
        "error decoding response body",
        "broken pipe",
        "unexpected eof",
    ]) && !any(&[
        "limit",
        "quota",
        "billing",
        "credit",
        "capacity",
        "overload",
        "auth",
        "forbidden",
        "denied",
        "policy",
        "401",
        "402",
        "403",
        "429",
    ])
}

/// Wait until everything reported so far has been read. Whoever reads it stops the turn there when
/// a budget is used up, so the caller looks at `cancel` afterwards.
pub(super) async fn heard(events: &mpsc::Sender<TurnEvent>) -> bool {
    let all = events.reserve_many(events.max_capacity());
    matches!(tokio::time::timeout(Duration::from_secs(5), all).await, Ok(Ok(_)))
}

/// A continuation was sent, so a transport error no longer says that nothing happened. Without this
/// the harness would try again later with the original request.
pub(super) fn unsure(e: Error) -> Error {
    if !matches!(e.code, Code::Unavailable | Code::Timeout | Code::Internal) {
        return e;
    }
    Error { code: Code::Uncertain, ..e }.recovery(
        "Check what was already done before you try again. Chausar continued this once and stopped.",
    )
}

fn digest(bytes: impl AsRef<[u8]>) -> String {
    hex::encode(Sha256::digest(bytes))
}

// The local protocol identifies a personal ChatGPT login by its email.
// Never infer one from an API key, a plan label, or an organisation seat
// (several workspaces can share that same email and plan).
pub(super) fn identity(response: &Value) -> Option<(String, String)> {
    let a = &response["account"];
    let email = a["email"].as_str()?;
    let (user, domain) = email.split_once('@')?;
    let plan = a["planType"].as_str()?;
    if a["type"] != "chatgpt"
        || response["requiresOpenaiAuth"] != true
        || user.is_empty()
        || domain.is_empty()
        || domain.contains('@')
        || email.contains([',', ' '])
        || email.chars().any(char::is_control)
        || !matches!(plan, "free" | "go" | "plus" | "pro" | "prolite" | "promax")
        || !a["organization"].is_null()
        || !a["workspaceName"].is_null()
    {
        return None;
    }
    Some((digest(a.to_string()), digest(format!("{email}, {}", health::plan(plan)))))
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Accepted {
    account: String,
    label: String,
    pub session: String,
    turn: String,
    input: String,
    cwd: String,
    pub model: Option<String>,
    pub fresh: bool,
}

pub(super) fn accepted(
    account: &Value,
    req: &TurnRequest,
    session: &str,
    turn: &str,
    fresh: bool,
    model: Option<String>,
) -> Option<Accepted> {
    let (account, label) = identity(account)?;
    let [Input::Text { text }] = req.input.as_slice() else { return None };
    if req.output_schema.is_some() || !valid_id(turn) || !valid_id(split(session).0) {
        return None;
    }
    Some(Accepted {
        account,
        label,
        session: session.into(),
        turn: turn.into(),
        input: digest(text),
        cwd: digest(req.cwd.to_str()?),
        model: model.or_else(|| req.model.clone()),
        fresh,
    })
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 256 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
}

impl Accepted {
    pub fn thread(&self) -> &str {
        split(&self.session).0
    }
    pub fn continues(&self, previous: &Self) -> bool {
        self.thread() == previous.thread() && self.account == previous.account && self.turn != previous.turn
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Access {
    provider: String,
    workspace: String,
    label: String,
    connected: Ms,
    grant: Option<Ms>,
    #[serde(default)]
    revision: Option<i64>,
    home: String,
}

/// Local to a single dispatch. Only an identifiable personal login can
/// confirm the same account before another attempt to open the thread.
pub struct Reopen {
    pub access: Access,
    pub retry: bool,
    /// The run or its access may have been withdrawn while the RPC was pending.
    pub allowed: Box<dyn Fn(&Access) -> bool + Send + Sync>,
}

impl Reopen {
    pub(super) fn verified(&self, account: &Value) -> Option<bool> {
        if !(self.allowed)(&self.access) {
            return Some(false);
        }
        identity(account).map(|(_, label)| label == self.access.label)
    }
}

impl ProviderHub {
    pub fn is_codex(&self, id: &str) -> bool {
        self.entry(id).and_then(|e| e.backend).is_some_and(|b| b.codex().is_some())
    }

    /// Check the exact roster entry, including the generation of the owner's
    /// grant. A default or another entry with the same label cannot substitute.
    pub fn codex_access(&self, k: &Kernel, tx: &Tx, workspace: &str, id: &str) -> Option<Access> {
        let e = self.entry(id)?;
        let backend = e.backend?;
        let codex = backend.codex()?;
        if e.signing_in.lock().ok()?.is_some()
            || !valid_id(id)
            || codex
                .program
                .as_ref()
                .is_some_and(|p| p.env.iter().any(|(key, _)| key.eq_ignore_ascii_case("CODEX_HOME")))
        {
            return None;
        }
        let home = codex.home().canonicalize().ok()?;
        let root = k.home().root().canonicalize().ok()?;
        if home != root.join("programs").join(id).join("home") {
            return None;
        }
        let p = store::get(tx, id).ok()?;
        let label = p.account.as_deref()?;
        if p.reach.client_id != e.client_id
            || p.reach.codex_owner.as_ref().is_some_and(|owner| *owner != super::owner_key(label))
            || p.kind != ProviderKind::Program
            || p.disabled
            || !p.connected
            || p.state != ProviderState::Ready
            || p.answered_at.is_none()
            || p.known_as.as_ref()? != &store::mark(label)
            || !(0..=HOUR).contains(&tx.now.checked_sub(p.checked_at?)?)
        {
            return None;
        }
        let (connected, grant): (Ms, Option<Ms>) = tx
            .query_row(
                "SELECT p.connected_at,g.allowed_at FROM providers p JOIN workspaces w ON w.id=?1
             LEFT JOIN provider_allowed g ON g.workspace_id=w.id AND g.provider_id=p.id
             WHERE p.id=?2 AND w.state='active' AND (p.workspace_id IS NULL OR p.workspace_id=w.id)",
                [workspace, id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .ok()?;
        if grant.is_none() && (p.reach.scoped || store::allowed(tx, id, workspace).ok()? == Some(false)) {
            return None;
        }
        let revision = crate::manage::selection::last_account_edit(tx, id, workspace).ok()?;
        Some(Access {
            revision,
            provider: id.into(),
            workspace: workspace.into(),
            label: digest(label),
            connected,
            grant,
            home: digest(home.to_str()?),
        })
    }

    /// Pin the roster entry and its login generation without starting a program.
    /// Unclaimed jobs (for example in a held workspace) must not keep one alive.
    pub fn codex_history(&self, provider: &str) -> Option<History> {
        let entry = self.entry(provider)?;
        let backend = entry.backend?;
        let changed = backend.codex()?.changed.subscribe();
        Some(History {
            provider: provider.into(),
            backend: Arc::downgrade(&backend),
            changed,
            // The initial health check uses this same process. A failed
            // history RPC must not break that check for all following chats.
            reading: entry.looking,
        })
    }
}

/// One queue per owning account. Share its ordinary idle-limited app server,
/// never a workspace grant, cursor, prompt or result. Each chat gets its own
/// time budget after reaching the front of the queue.
pub struct History {
    provider: String,
    backend: Weak<dyn crate::backend::Backend>,
    changed: watch::Receiver<u64>,
    reading: Arc<Mutex<()>>,
}

impl History {
    pub async fn completed_reply(
        &self,
        access: &Access,
        accepted: &Accepted,
        allowed: DispatchGuard,
    ) -> Option<Reply> {
        if self.provider != access.provider
            || accepted.label != access.label
            || !ours(&accepted.session)
            || !valid_id(accepted.thread())
            || !valid_id(&accepted.turn)
        {
            return None;
        }
        let _reading = self.reading.lock().await;
        let backend = self.backend.upgrade()?;
        let codex = backend.codex()?;
        if self.changed.has_changed().ok()? {
            return None;
        }
        allowed(&mut || {}).ok()?;
        let until = Instant::now() + Duration::from_secs(15);
        let server = timeout_at(until, codex.server()).await.ok()?.ok()?;
        let read = self.read_reply(&server, accepted, allowed);
        if let Ok(reply) = timeout_at(until, read).await {
            return reply;
        }
        // A hung helper must not consume the next chat's budget. Never
        // interrupt a live turn, login or unrelated call to reclaim it.
        if let Ok(live) = codex.live.try_lock()
            && live.as_ref().is_some_and(|s| Arc::ptr_eq(s, &server))
            && server.sole_caller()
            && !server.signing_in()
        {
            // Keep the slot until the child has exited, as for an idle shutdown.
            server.retire_when_free();
            server.peer.stop();
        }
        None
    }
}

pub struct Reply {
    pub item: String,
    pub text: String,
    /// IDs only, so a progress message already shown by the live stream
    /// cannot be mistaken for an incomplete final answer.
    pub commentary: HashSet<String>,
}

/// Automatic continuation needs a personal login as well as the live turn's
/// account check. An opaque key or organisation seat is never enough.
pub(super) fn can_continue(account: &Value) -> bool {
    identity(account).is_some()
}

impl History {
    async fn read_reply(
        &self,
        server: &Arc<Server>,
        accepted: &Accepted,
        allowed: DispatchGuard,
    ) -> Option<Reply> {
        let changed = self.changed.clone();
        let peer = Arc::downgrade(server);
        let guard: DispatchGuard = Arc::new(move |write| {
            if changed.has_changed().unwrap_or(true) || peer.upgrade().is_none_or(|s| s.signing_in()) {
                return Err(crate::fault::stopped());
            }
            allowed(write)
        });
        let call = async |method: &str, params| {
            let result = server.call_guarded(method, params, &guard).await;
            // EOF can reach the RPC reader just before the child is reaped.
            if matches!(result, Err(crate::rpc::CallError::Gone)) {
                server.peer.ended().await;
            }
            result
        };
        let same_login = || async {
            let r = call("account/read", json!({"refreshToken":false})).await.ok()?;
            (identity(&r)?.0 == accepted.account).then_some(())
        };
        same_login().await?;
        let thread = accepted.thread();
        // A persisted, unloaded thread is readable by exact ID. Never resume
        // it, enumerate the account or rely on a list of active sessions.
        let meta = call("thread/read", json!({"threadId":thread,"includeTurns":false})).await.ok()?;
        let info = &meta["thread"];
        if !belongs(&meta, thread)
            || !belongs(info, thread)
            || info["id"] != thread
            || digest(info["cwd"].as_str()?) != accepted.cwd
            || info.get("status").is_some_and(|s| !matches!(s["type"].as_str(), Some("idle" | "notLoaded")))
        {
            return None;
        }
        // Only read the accepted turn, never hunt through earlier turns for a match.
        // A long run can span many pages. Retain no tool output or reasoning between them.
        let latest = || async {
            same_login().await?;
            let latest = call(
                "thread/turns/list",
                json!({
                    "threadId":thread,"limit":1,"sortDirection":"desc","itemsView":"notLoaded"
                }),
            )
            .await
            .ok()?;
            let [turn] = latest["data"].as_array()?.as_slice() else { return None };
            (turn["id"] == accepted.turn
                && turn["status"] == "completed"
                && turn["error"].is_null()
                && belongs(&latest, thread)
                && belongs(turn, thread))
            .then_some(())
        };
        latest().await?;
        let mut evidence = Evidence::default();
        let mut cursors = HashSet::new();
        let mut params = json!({
            "threadId":thread,"turnId":accepted.turn,"limit":100,"sortDirection":"asc"
        });
        for _ in 0..32 {
            same_login().await?;
            let page = call("thread/items/list", params.clone()).await.ok()?;
            evidence.read(&page, accepted)?;
            let next = page.get("nextCursor")?;
            if next.is_null() {
                let answer = evidence.answer?;
                // A new turn or login during the read invalidates the whole result.
                latest().await?;
                same_login().await?;
                guard(&mut || {}).ok()?;
                return Some(Reply { item: answer.0, text: answer.1, commentary: evidence.commentary });
            }
            let cursor = next.as_str()?;
            if cursor.is_empty() || cursor.len() > 4096 || !cursors.insert(cursor.to_owned()) {
                return None;
            }
            params["cursor"] = next.clone();
        }
        None
    }
}

fn belongs(value: &Value, thread: &str) -> bool {
    value.get("threadId").is_none_or(|id| id == thread)
}

#[derive(Default)]
struct Evidence {
    commentary: HashSet<String>,
    asked: bool,
    answer: Option<(String, String)>,
    ids: HashSet<String>,
}

impl Evidence {
    fn read(&mut self, page: &Value, accepted: &Accepted) -> Option<()> {
        let items = page["data"].as_array()?;
        if items.is_empty()
            || items.len() > 100
            || !belongs(page, accepted.thread())
            || page.get("turnId").is_some_and(|id| id != &accepted.turn)
        {
            return None;
        }
        for entry in items {
            let item = &entry["item"];
            if entry["turnId"] != accepted.turn
                || !belongs(entry, accepted.thread())
                || !belongs(item, accepted.thread())
                || item.get("turnId").is_some_and(|id| id != &accepted.turn)
                || item["status"] == "inProgress"
                || self.answer.is_some()
            {
                return None;
            }
            if let Some(id) = item["id"].as_str()
                && (id.len() > 256 || !self.ids.insert(id.to_owned()))
            {
                return None;
            }
            match item["type"].as_str()? {
                "userMessage" => {
                    let [part] = item["content"].as_array()?.as_slice() else { return None };
                    if self.asked
                        || part["type"] != "text"
                        || digest(part["text"].as_str()?) != accepted.input
                    {
                        return None;
                    }
                    self.asked = true;
                }
                "agentMessage" if self.asked && item["phase"] == "commentary" => {
                    let id = item["id"].as_str().filter(|id| valid_id(id))?;
                    self.commentary.insert(id.to_owned());
                }
                "agentMessage" if self.asked && item["phase"] == "final_answer" => {
                    let id = item["id"].as_str().filter(|id| valid_id(id))?;
                    let text = item["text"].as_str()?;
                    if text.trim().is_empty() || text.len() > 1_000_000 {
                        return None;
                    }
                    self.answer = Some((id.into(), text.into()));
                }
                "agentMessage" => return None,
                _ => {}
            }
        }
        Some(())
    }
}
