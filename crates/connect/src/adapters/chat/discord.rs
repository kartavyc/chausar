//! Discord Gateway v10, with the non-privileged guild, guild message and direct message intents.
mod events;

use crate::connection;
use crate::connector::{Batch, Conn, Inbound};
use chausar_kernel::{Code, Ctx, Error, Result, rusqlite::Connection as Db};
use futures::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use tokio::net::TcpStream;
use tokio::time::{Duration, Instant, timeout, timeout_at};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, tungstenite};
use tungstenite::{Message, protocol::WebSocketConfig};

pub(crate) use events::{Departure, Scope, valid_id};
pub(crate) const MODE: &str = "discord_inbound";
const API: &str = "https://discord.com/api/v10";
const GATEWAY: &str = "wss://gateway.discord.gg/";
const INTENTS: u32 = (1 << 0) | (1 << 9) | (1 << 12);
const WINDOW: Duration = Duration::from_secs(5);
const MAX_ITEMS: usize = 32;

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;
#[derive(Default)]
struct Slot {
    live: tokio::sync::Mutex<Option<Live>>,
    stop: tokio_util::sync::CancellationToken,
}

#[derive(Default)]
pub(crate) struct Gateway(Mutex<HashMap<String, Arc<Slot>>>);

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
struct Session {
    id: String,
    gateway: String,
    seq: u64,
}

struct Live {
    socket: Socket,
    binding: String,
    session: Option<Session>,
    heartbeat: Duration,
    next_heartbeat: Instant,
    awaiting_ack: bool,
    reconnect: bool,
    last_poll: Instant,
}

pub(crate) fn revision(ctx: &Ctx, db: &Db, id: &str) -> Result<Option<String>> {
    ctx.k.vault().revision_in(db, &connection::secret_name(id, "token"))
}

pub(super) fn channels(config: &Value) -> impl Iterator<Item = String> + '_ {
    config["channels"]
        .as_str()
        .unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

pub(crate) fn listening(config: &Value) -> bool {
    match config[MODE].as_str() {
        Some("scoped") => true,
        Some("off") => false,
        _ => channels(config).next().is_some(),
    }
}

fn socket_error() -> Error {
    Error::unavailable("Could not listen for Discord messages.")
}

fn rejected() -> Error {
    Error::new(Code::AuthRequired, "Discord no longer accepts this bot token.")
        .recovery("Repair the Discord connection with a new token.")
}

/// The Gateway address comes from this adapter, or the Discord session's assigned region.
/// A local synthetic REST service gets only the socket on that same loopback origin.
fn gateway_url(base: &str, resume: Option<&str>) -> Result<url::Url> {
    let mut url = if base == API {
        let address = url::Url::parse(resume.unwrap_or(GATEWAY)).map_err(|_| socket_error())?;
        let host = address.host_str().unwrap_or_default();
        let region = host.strip_prefix("gateway-").and_then(|s| s.strip_suffix(".discord.gg"));
        if address.scheme() != "wss"
            || !(host == "gateway.discord.gg"
                || region.is_some_and(|s| {
                    !s.is_empty()
                        && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
                }))
            || address.port().is_some()
            || !address.username().is_empty()
            || address.password().is_some()
            || address.path() != "/"
            || address.query().is_some()
            || address.fragment().is_some()
        {
            return Err(socket_error());
        }
        address
    } else {
        let mut address = url::Url::parse(base).map_err(|_| socket_error())?;
        if !matches!(address.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"))
            || address.scheme() != "http"
            || !address.username().is_empty()
            || address.password().is_some()
        {
            return Err(socket_error());
        }
        address.set_scheme("ws").map_err(|_| socket_error())?;
        address.set_path(&format!("{}/gateway", address.path().trim_end_matches('/')));
        address.set_query(None);
        address.set_fragment(None);
        address
    };
    url.set_query(Some("v=10&encoding=json"));
    Ok(url)
}

fn close_error(frame: Option<tungstenite::protocol::CloseFrame>) -> Option<Error> {
    match frame.map(|f| u16::from(f.code)) {
        Some(4004) => Some(rejected()),
        Some(4010..=4014) => Some(socket_error()),
        _ => None,
    }
}

async fn send(socket: &mut Socket, packet: Value) -> Result<()> {
    timeout(Duration::from_secs(5), socket.send(Message::Text(packet.to_string().into())))
        .await
        .map_err(|_| socket_error())?
        .map_err(|_| socket_error())
}

impl Gateway {
    pub(crate) fn forget(&self, id: &str) {
        if let Some(slot) = self.0.lock().unwrap_or_else(|p| p.into_inner()).remove(id) {
            slot.stop.cancel();
        }
    }

    pub(super) async fn poll(&self, c: &Conn, cursor: Option<Value>) -> Result<Batch> {
        let slot = {
            let mut sockets = self.0.lock().unwrap_or_else(|p| p.into_inner());
            sockets.retain(|_, slot| {
                Arc::strong_count(slot) > 1
                    || slot.live.try_lock().map_or(true, |live| {
                        live.as_ref().is_some_and(|s| s.last_poll.elapsed() < Duration::from_secs(60))
                    })
            });
            sockets.entry(c.row.id.clone()).or_default().clone()
        };
        tokio::select! {
            biased;
            _ = slot.stop.cancelled() => Err(socket_error()),
            batch = slot.poll(c, cursor) => batch,
        }
    }
}

impl Slot {
    async fn poll(&self, c: &Conn, cursor: Option<Value>) -> Result<Batch> {
        let mut saved = self.live.lock().await;
        let name = connection::secret_name(&c.row.id, "token");
        let (token, revision) = c
            .ctx
            .read(|db| {
                // A mode change may have removed the old slot before we took this one.
                let current = connection::get(db, &c.row.workspace_id, &c.row.id)?;
                if current.updated_at != c.row.updated_at || current.config != c.row.config {
                    return Err(socket_error());
                }
                c.ctx.k.vault().versioned_in(db, &name)
            })?
            .ok_or_else(rejected)?;
        let me =
            c.row.account.as_ref().map(|u| u.id.as_str()).filter(|id| valid_id(id)).ok_or_else(rejected)?;
        let binding = crate::content_hash(&json!([c.row.id, me, c.row.config, revision]));
        let mut session: Option<Session> = cursor
            .filter(|v| v["discord_binding"] == binding)
            .and_then(|v| serde_json::from_value(v["session"].clone()).ok());
        let mut live = match saved.take() {
            Some(live) if live.binding == binding && live.session == session => live,
            _ => {
                // A failed write hands us the previous cursor, so dropping the socket lets Discord replay it.
                let base = c.base();
                if session.as_ref().is_some_and(|s| gateway_url(&base, Some(&s.gateway)).is_err()) {
                    session = None;
                }
                Live::open(&base, token.expose(), binding.clone(), session).await?
            }
        };
        let items = live.read(c, me).await?;
        let cursor = json!({"discord_binding":binding,"session":live.session});
        let more = !live.reconnect;
        if more {
            live.last_poll = Instant::now();
            *saved = Some(live);
        }
        Ok(Batch { items, cursor: Some(cursor), more })
    }
}

impl Live {
    async fn open(base: &str, token: &str, binding: String, session: Option<Session>) -> Result<Self> {
        let url = gateway_url(base, session.as_ref().map(|s| s.gateway.as_str()))?;
        let config = WebSocketConfig::default().max_message_size(Some(2 * 1024 * 1024));
        let (mut socket, _) = timeout(
            Duration::from_secs(10),
            tokio_tungstenite::connect_async_with_config(url.as_str(), Some(config), false),
        )
        .await
        .map_err(|_| socket_error())?
        .map_err(|_| socket_error())?;
        let hello = timeout(Duration::from_secs(10), socket.next()).await.map_err(|_| socket_error())?;
        let Some(Ok(Message::Text(hello))) = hello else { return Err(socket_error()) };
        let hello: Value = serde_json::from_str(&hello).map_err(|_| socket_error())?;
        let heartbeat = hello["d"]["heartbeat_interval"]
            .as_u64()
            .filter(|ms| hello["op"] == 10 && (500..=120_000).contains(ms))
            .map(Duration::from_millis)
            .ok_or_else(socket_error)?;
        let auth = match &session {
            Some(s) => json!({"op":6,"d":{"token":token,"session_id":s.id,"seq":s.seq}}),
            None => json!({"op":2,"d":{"token":token,"intents":INTENTS,
                "properties":{"os":std::env::consts::OS,"browser":"Chausar","device":"Chausar"}}}),
        };
        send(&mut socket, auth).await?;
        let now = Instant::now();
        let next_heartbeat = now + heartbeat.mul_f64(rand::random::<f64>());
        Ok(Self {
            socket,
            binding,
            session,
            heartbeat,
            next_heartbeat,
            awaiting_ack: false,
            reconnect: false,
            last_poll: now,
        })
    }

    async fn beat(&mut self) -> Result<()> {
        send(&mut self.socket, json!({"op":1,"d":self.session.as_ref().map(|s| s.seq)})).await?;
        self.awaiting_ack = true;
        Ok(())
    }

    async fn read(&mut self, c: &Conn, me: &str) -> Result<Vec<Inbound>> {
        let deadline = Instant::now() + WINDOW;
        let mut items = Vec::new();
        while Instant::now() < deadline && items.len() < MAX_ITEMS {
            let next = timeout_at(deadline.min(self.next_heartbeat), self.socket.next()).await;
            let frame = match next {
                Err(_) if Instant::now() >= self.next_heartbeat => {
                    if self.awaiting_ack {
                        self.reconnect = true;
                        break;
                    }
                    self.beat().await?;
                    self.next_heartbeat = Instant::now() + self.heartbeat;
                    continue;
                }
                Err(_) => break,
                Ok(Some(Ok(frame))) => frame,
                Ok(_) => {
                    self.reconnect = true;
                    break;
                }
            };
            let packet: Value = match frame {
                Message::Text(text) => match serde_json::from_str(&text) {
                    Ok(v) => v,
                    Err(_) => continue,
                },
                Message::Close(frame) => {
                    if frame.as_ref().is_some_and(|f| matches!(u16::from(f.code), 4007 | 4009)) {
                        self.session = None;
                    }
                    if let Some(error) = close_error(frame) {
                        return Err(error);
                    }
                    self.reconnect = true;
                    break;
                }
                _ => continue,
            };
            match packet["op"].as_u64() {
                Some(1) => self.beat().await?,
                Some(7 | 9) => {
                    if packet["op"] == 9 && packet["d"] != true {
                        self.session = None;
                    }
                    self.reconnect = true;
                    break;
                }
                Some(11) => self.awaiting_ack = false,
                Some(0) => self.dispatch(c, me, &packet, &mut items)?,
                _ => {}
            }
        }
        if self.session.is_none() && !self.reconnect {
            return Err(socket_error());
        }
        Ok(items)
    }

    fn dispatch(&mut self, c: &Conn, me: &str, packet: &Value, items: &mut Vec<Inbound>) -> Result<()> {
        let Some(seq) = packet["s"].as_u64() else { return Ok(()) };
        let body = &packet["d"];
        let event = packet["t"].as_str().unwrap_or_default();
        if event == "READY" {
            if body["user"]["id"] != me {
                return Err(rejected());
            }
            let id = body["session_id"]
                .as_str()
                .filter(|s| !s.is_empty() && s.len() <= 128)
                .ok_or_else(socket_error)?;
            let gateway =
                body["resume_gateway_url"].as_str().filter(|s| s.len() <= 256).ok_or_else(socket_error)?;
            gateway_url(&c.base(), Some(gateway))?;
            self.session = Some(Session { id: id.into(), gateway: gateway.into(), seq });
            if let Some(item) = events::ready(body) {
                items.push(item);
            }
        } else if let Some(s) = &mut self.session
            && seq > s.seq
        {
            // Advance past chatter without ever giving it to the inbox.
            s.seq = seq;
            if let Some(item) = events::decode(c, me, event, body) {
                items.push(item);
            }
        }
        Ok(())
    }
}
