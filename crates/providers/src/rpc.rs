//! JSON-RPC over a child program's standard streams, in both directions. Codex and every ACP agent
//! use it; they differ only in whether messages carry `"jsonrpc": "2.0"`.

use crate::process::{Launch, Process};
use crate::runtime::{DispatchGuard, PromptGuard};
use chausar_kernel::approval::native::Reply;
use chausar_kernel::{Error, Result};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use tokio::sync::{mpsc, oneshot};

#[derive(Debug, Clone)]
pub struct RpcError {
    pub code: i64,
    pub message: String,
    pub data: Value,
}
#[derive(Debug, Clone)]
pub enum CallError {
    /// The program ended before it answered.
    Gone,
    Timeout,
    Blocked(Error),
    Refused(RpcError),
}
impl std::fmt::Display for CallError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CallError::Gone => f.write_str("the program ended"),
            CallError::Timeout => f.write_str("no answer in time"),
            CallError::Blocked(e) => f.write_str(&e.message),
            CallError::Refused(e) if e.data.is_null() => write!(f, "{} ({})", e.message, e.code),
            CallError::Refused(e) => write!(f, "{} ({}): {}", e.message, e.code, e.data),
        }
    }
}

/// What the program sends on its own account.
#[derive(Debug, Clone)]
pub enum Incoming {
    Note {
        method: String,
        params: Value,
    },
    /// Must be answered with `reply` or `refuse`, or the program may wait for ever.
    Ask {
        id: Value,
        method: String,
        params: Value,
    },
}

type Waiting = Arc<Mutex<HashMap<u64, oneshot::Sender<std::result::Result<Value, RpcError>>>>>;
pub struct Peer {
    process: Process,
    waiting: Waiting,
    next: AtomicU64,
    versioned: bool,
}
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

impl Peer {
    pub fn start(launch: &Launch, versioned: bool) -> Result<(Arc<Peer>, mpsc::Receiver<Incoming>)> {
        let (process, mut values) = Process::start(launch)?;
        let waiting: Waiting = Arc::default();
        let (tx, rx) = mpsc::channel(1024);
        let w = waiting.clone();
        tokio::spawn(async move {
            while let Some(mut v) = values.recv().await {
                let id = v.get("id").cloned().filter(|i| !i.is_null());
                let method = v.get("method").and_then(Value::as_str).map(str::to_string);
                let params = v.get_mut("params").map(Value::take).unwrap_or_default();
                let message = match (method, id) {
                    (Some(method), Some(id)) => Incoming::Ask { id, method, params },
                    (Some(method), None) => Incoming::Note { method, params },
                    (None, Some(id)) => {
                        // Some programs send our number back as text.
                        let n = id.as_u64().or_else(|| id.as_str().and_then(|s| s.parse().ok()));
                        if let Some(reply) = n.and_then(|n| lock(&w).remove(&n)) {
                            let _ = reply.send(match v.get("error").filter(|e| !e.is_null()) {
                                Some(e) => Err(RpcError {
                                    code: e["code"].as_i64().unwrap_or_default(),
                                    message: e["message"].as_str().unwrap_or("unknown error").into(),
                                    data: e["data"].clone(),
                                }),
                                None => Ok(v.get_mut("result").map(Value::take).unwrap_or_default()),
                            });
                        }
                        continue;
                    }
                    (None, None) => continue,
                };
                if tx.send(message).await.is_err() {
                    break;
                }
            }
            lock(&w).clear();
        });
        Ok((Arc::new(Peer { process, waiting, next: AtomicU64::new(1), versioned }), rx))
    }
    fn frame(&self, mut v: Value) -> Value {
        if self.versioned {
            v["jsonrpc"] = "2.0".into();
        }
        v
    }
    pub async fn call(
        &self,
        method: &str,
        params: Value,
        limit: Duration,
    ) -> std::result::Result<Value, CallError> {
        self.call_guarded(method, params, limit, None).await
    }

    pub(crate) async fn call_guarded(
        &self,
        method: &str,
        params: Value,
        limit: Duration,
        guard: Option<&PromptGuard>,
    ) -> std::result::Result<Value, CallError> {
        let guard = guard.map(|guard| {
            let guard = guard.clone();
            let dispatch: DispatchGuard = std::sync::Arc::new(move |write| {
                guard()?;
                write();
                Ok(())
            });
            dispatch
        });
        self.call_dispatch_guarded(method, params, limit, guard).await
    }

    pub(crate) async fn call_dispatch_guarded(
        &self,
        method: &str,
        params: Value,
        limit: Duration,
        guard: Option<DispatchGuard>,
    ) -> std::result::Result<Value, CallError> {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        lock(&self.waiting).insert(id, tx);
        let frame = self.frame(json!({ "id": id, "method": method, "params": params }));
        let sent = if let Some(guard) = guard {
            tokio::time::timeout(limit, self.process.send_dispatch_guarded(&frame, guard, None))
                .await
                .map_err(|_| CallError::Timeout)
                .and_then(|sent| sent.map_err(CallError::Blocked))
        } else {
            Ok(self.process.send(&frame).await)
        };
        if !matches!(sent, Ok(true)) {
            lock(&self.waiting).remove(&id);
            return Err(sent.err().unwrap_or(CallError::Gone));
        }
        let gone = self.process.gone();
        tokio::select! {
            r = rx => match r {
                Ok(Ok(v)) => Ok(v),
                Ok(Err(e)) => Err(CallError::Refused(e)),
                Err(_) => Err(CallError::Gone),
            },
            _ = async { gone.cancelled().await; tokio::time::sleep(Duration::from_millis(250)).await } => {
                lock(&self.waiting).remove(&id);
                Err(CallError::Gone)
            }
            _ = tokio::time::sleep(limit) => {
                lock(&self.waiting).remove(&id);
                Err(CallError::Timeout)
            }
        }
    }
    pub async fn note(&self, method: &str, params: Value) {
        self.process.send(&self.frame(json!({ "method": method, "params": params }))).await;
    }
    pub async fn reply(&self, id: Value, result: Value) {
        self.process.send(&self.frame(json!({ "id": id, "result": result }))).await;
    }
    pub(crate) async fn reply_guarded(
        &self,
        id: Value,
        result: Value,
        guard: DispatchGuard,
        permission: Option<Reply>,
    ) -> Result<bool> {
        self.process
            .send_dispatch_guarded(&self.frame(json!({ "id": id, "result": result })), guard, permission)
            .await
    }
    pub async fn refuse(&self, id: Value, code: i64, message: &str) {
        self.process
            .send(&self.frame(json!({ "id": id, "error": { "code": code, "message": message } })))
            .await;
    }
    /// After its output ended: give the program a moment to be really gone and its last words to
    /// arrive. `false` if it is still alive.
    pub async fn ended(&self) -> bool {
        self.process.ended().await
    }
    /// Say nothing more and let it end by itself, within `limit`.
    pub async fn finish(&self, limit: Duration) {
        self.process.finish(limit).await;
    }
    pub fn is_gone(&self) -> bool {
        self.process.is_gone()
    }
    pub fn stop(&self) {
        self.process.stop();
    }
    pub(crate) async fn stop_and_wait(&self) {
        self.process.stop_and_wait().await;
    }
    pub fn last_words(&self) -> String {
        self.process.last_words()
    }
}
