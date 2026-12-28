//! A small Chrome DevTools Protocol client over one connection, in flat-session mode.
//!
//! `Cdp` is the trait the rest of the crate drives; `Line` implements it. Every method is raw
//! JSON on purpose: the protocol moves faster than typed bindings, and we use few of its domains.

use chausar_kernel::{Code, Error, Result};
use futures::{Sink, SinkExt, Stream, StreamExt, future::BoxFuture};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::{broadcast, mpsc, oneshot};

/// One protocol event: `method`, `params` and the session it came from (none for the browser).
#[derive(Debug, Clone)]
pub struct CdpEvent {
    pub method: String,
    pub params: Value,
    pub session: Option<String>,
}

/// Commands and events of one browser. Behind a trait so the hub does not care how it is reached.
#[async_trait::async_trait]
pub trait Cdp: Send + Sync {
    /// Send `method` to the browser (`session: None`) or a page session, and wait for the answer.
    async fn call(&self, session: Option<&str>, method: &str, params: Value) -> Result<Value>;
    /// Queue a command before returning, so a caller can hold its local access
    /// guards until dispatch without holding them while Chrome answers.
    fn queue_call(
        &self,
        _session: Option<&str>,
        _method: &str,
        _params: Value,
    ) -> Result<BoxFuture<'_, Result<Value>>> {
        Err(Error::unavailable("The browser connection is unavailable."))
    }
    fn events(&self) -> broadcast::Receiver<CdpEvent>;
    fn closed(&self) -> bool;
}

type Waiters = Arc<Mutex<HashMap<u64, oneshot::Sender<std::result::Result<Value, Value>>>>>;

pub struct Line {
    next: AtomicU64,
    out: mpsc::UnboundedSender<String>,
    waiters: Waiters,
    events: broadcast::Sender<CdpEvent>,
    closed: Arc<std::sync::atomic::AtomicBool>,
}

impl Line {
    /// Over the two pipes the browser was started with. Nobody else can open them, and the browser
    /// ends by itself when this end is gone, however that came about. A zero byte ends a message.
    #[cfg(unix)]
    pub fn pipe(to: tokio::process::ChildStdin, from: tokio::process::ChildStdout) -> Arc<Line> {
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
        let read = futures::stream::unfold(BufReader::with_capacity(1 << 16, from).split(0), |mut r| async {
            Some((r.next_segment().await.ok()??, r))
        });
        let write = futures::sink::unfold(to, |mut to, m: String| async move {
            to.write_all(m.as_bytes()).await?;
            to.write_all(&[0]).await?;
            to.flush().await?;
            Ok::<_, std::io::Error>(to)
        });
        Self::begin(read, write)
    }

    /// Over the port the browser opened on this computer, where there are no such pipes.
    #[cfg(not(unix))]
    pub async fn port(ws_url: &str) -> Result<Arc<Line>> {
        use tokio_tungstenite::tungstenite::{Message, protocol::WebSocketConfig};
        let most = Some(256 << 20);
        let config = WebSocketConfig::default().max_message_size(most).max_frame_size(most);
        let (ws, _) = tokio_tungstenite::connect_async_with_config(ws_url, Some(config), false)
            .await
            .map_err(|e| Error::unavailable("Chausar could not connect to its browser.").detail(e))?;
        let (sink, stream) = ws.split();
        let read = stream
            .take_while(|m| std::future::ready(m.is_ok()))
            .filter_map(|m| std::future::ready(m.ok().map(|m| m.into_data().to_vec())));
        Ok(Self::begin(read, sink.with(|m: String| std::future::ready(Ok(Message::Text(m.into()))))))
    }

    fn begin<R, W>(read: R, write: W) -> Arc<Line>
    where
        R: Stream<Item = Vec<u8>> + Send + 'static,
        W: Sink<String> + Send + 'static,
    {
        let (out, mut rx) = mpsc::unbounded_channel::<String>();
        let waiters: Waiters = Arc::default();
        let (events, _) = broadcast::channel(4096);
        let closed = Arc::new(std::sync::atomic::AtomicBool::new(false));
        tokio::spawn(async move {
            let mut write = Box::pin(write);
            while let Some(m) = rx.recv().await {
                if write.send(m).await.is_err() {
                    break;
                }
            }
        });
        {
            let (waiters, events, closed) = (waiters.clone(), events.clone(), closed.clone());
            tokio::spawn(async move {
                let mut read = Box::pin(read);
                // A page may pass hundreds of messages a second through a web socket. That it has
                // one is all anybody here wants to know.
                let mut sockets = std::collections::HashSet::new();
                while let Some(t) = read.next().await {
                    let Ok(v) = serde_json::from_slice::<Value>(&t) else { continue };
                    if let Some(id) = v.get("id").and_then(Value::as_u64) {
                        if let Some(w) = waiters.lock().unwrap_or_else(|p| p.into_inner()).remove(&id) {
                            let _ = w.send(match v.get("error") {
                                Some(e) => Err(e.clone()),
                                None => Ok(v.get("result").cloned().unwrap_or(Value::Null)),
                            });
                        }
                    } else if let Some(m) = v.get("method").and_then(Value::as_str) {
                        if m.starts_with("Network.webSocket") {
                            // Only of one that was open before anybody listened does its first
                            // message say that it is there.
                            let first = sockets.insert(v["sessionId"].to_string());
                            let says = m == "Network.webSocketCreated"
                                || first && m.starts_with("Network.webSocketFrame");
                            if !says {
                                continue;
                            }
                        }
                        let _ = events.send(CdpEvent {
                            method: m.to_string(),
                            params: v.get("params").cloned().unwrap_or(Value::Null),
                            session: v.get("sessionId").and_then(Value::as_str).map(str::to_string),
                        });
                    }
                }
                closed.store(true, Ordering::SeqCst);
                // Wake everyone still waiting: the browser is gone.
                waiters.lock().unwrap_or_else(|p| p.into_inner()).clear();
            });
        }
        Arc::new(Line { next: AtomicU64::new(1), out, waiters, events, closed })
    }
}

#[async_trait::async_trait]
impl Cdp for Line {
    async fn call(&self, session: Option<&str>, method: &str, params: Value) -> Result<Value> {
        self.queue_call(session, method, params)?.await
    }

    fn queue_call(
        &self,
        session: Option<&str>,
        method: &str,
        params: Value,
    ) -> Result<BoxFuture<'_, Result<Value>>> {
        if self.closed() {
            return Err(Error::unavailable("The browser has closed.").recovery("Open the page again."));
        }
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let mut msg = json!({"id": id, "method": method, "params": params});
        if let Some(s) = session {
            msg["sessionId"] = json!(s);
        }
        let (tx, rx) = oneshot::channel();
        self.waiters.lock().unwrap_or_else(|p| p.into_inner()).insert(id, tx);
        let pending = Pending { waiters: &self.waiters, id };
        self.out.send(msg.to_string()).map_err(|_| Error::unavailable("The browser has closed."))?;
        let method = method.to_owned();
        Ok(Box::pin(async move {
            let _pending = pending;
            match tokio::time::timeout(Duration::from_secs(30), rx).await {
                Ok(Ok(Ok(v))) => Ok(v),
                Ok(Ok(Err(e))) => Err(Error::new(
                    Code::InvalidInput,
                    format!(
                        "The browser refused: {}",
                        e.get("message").and_then(Value::as_str).unwrap_or("unknown error")
                    ),
                )
                .detail(format!("{method}: {e}"))),
                Ok(Err(_)) => {
                    Err(Error::unavailable("The browser has closed.").recovery("Open the page again."))
                }
                Err(_) => Err(Error::new(Code::Timeout, "The page did not answer in time.")
                    .recovery("It may be showing a dialog or still loading. Take a snapshot to see.")
                    .detail(method)),
            }
        }))
    }

    fn events(&self) -> broadcast::Receiver<CdpEvent> {
        self.events.subscribe()
    }
    fn closed(&self) -> bool {
        self.closed.load(Ordering::SeqCst)
    }
}

struct Pending<'a> {
    waiters: &'a Waiters,
    id: u64,
}

impl Drop for Pending<'_> {
    fn drop(&mut self) {
        self.waiters.lock().unwrap_or_else(|p| p.into_inner()).remove(&self.id);
    }
}
