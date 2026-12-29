//! Authenticate Recall's original bytes before projecting any part of the event.
use super::{PATH, Streaming, active, buffer::Caption, join_receipt, scope_for};
use axum::Router;
use axum::body::to_bytes;
use axum::extract::{Path, Request, State};
use axum::http::{HeaderMap, StatusCode};
use base64::{Engine, engine::general_purpose::STANDARD};
use chausar_kernel::{Kernel, Ms};
use hmac::Mac;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::time::{Duration, Instant};
use uuid::Uuid;

pub(super) const CLOCK_SKEW: u64 = 300;
pub(super) const MAX_BODY: usize = 64 * 1024;

struct Signed<'a> {
    id: &'a str,
    timestamp: &'a str,
    signatures: &'a str,
}

impl<'a> Signed<'a> {
    fn headers(headers: &'a HeaderMap, now: Ms) -> Option<Self> {
        const WEBHOOK: [&str; 3] = ["webhook-id", "webhook-timestamp", "webhook-signature"];
        const SVIX: [&str; 3] = ["svix-id", "svix-timestamp", "svix-signature"];
        let family = match (
            WEBHOOK.iter().any(|k| headers.contains_key(*k)),
            SVIX.iter().any(|k| headers.contains_key(*k)),
        ) {
            (true, false) => WEBHOOK,
            (false, true) => SVIX,
            _ => return None,
        };
        let one = |name| {
            let values = headers.get_all(name);
            let mut values = values.iter();
            let value = values.next()?.to_str().ok()?;
            values.next().is_none().then_some(value)
        };
        let id = one(family[0])?;
        let timestamp = one(family[1])?;
        let signatures = one(family[2])?;
        let time = timestamp.parse::<u64>().ok()?;
        let now = u64::try_from(now / 1000).ok()?;
        if id.is_empty()
            || id.len() > 128
            || !id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
            || !timestamp.bytes().all(|b| b.is_ascii_digit())
            || time.abs_diff(now) > CLOCK_SKEW
            || signatures.is_empty()
            || signatures.len() > 1024
        {
            return None;
        }
        Some(Self { id, timestamp, signatures })
    }

    fn verifies(&self, stream: &Streaming, body: &[u8]) -> bool {
        let mut mac = stream.signing.clone();
        mac.update(self.id.as_bytes());
        mac.update(b".");
        mac.update(self.timestamp.as_bytes());
        mac.update(b".");
        mac.update(body);
        self.signatures.split_ascii_whitespace().any(|signature| {
            signature
                .strip_prefix("v1,")
                .and_then(|encoded| STANDARD.decode(encoded).ok())
                .is_some_and(|decoded| mac.clone().verify_slice(&decoded).is_ok())
        })
    }
}

#[derive(Deserialize)]
#[serde(tag = "event", content = "data")]
enum Event {
    #[serde(rename = "transcript.data")]
    Transcript(Delivery),
    #[serde(rename = "participant_events.chat_message")]
    Chat(ChatDelivery),
}

#[derive(Deserialize)]
struct Delivery {
    bot: Bot,
    recording: Entity,
    transcript: Entity,
    realtime_endpoint: Entity,
    data: Words,
}

#[derive(Deserialize)]
struct Bot {
    id: Uuid,
}

#[derive(Deserialize)]
struct Entity {
    id: String,
}

#[derive(Deserialize)]
struct Words {
    words: Vec<Word>,
    language_code: String,
    participant: Speaker,
}

#[derive(Deserialize)]
struct Speaker {
    id: i64,
    name: Option<String>,
}

#[derive(Deserialize)]
struct Word {
    text: String,
    start_timestamp: Timestamp,
    end_timestamp: Option<Timestamp>,
}

#[derive(Deserialize)]
struct Timestamp {
    relative: f64,
    absolute: Option<String>,
}

impl Delivery {
    fn caption(self) -> Option<(Caption, Ms)> {
        let valid = |id: &str| !id.trim().is_empty() && id.len() <= 128;
        let relative = |time: &Timestamp| (0.0..86_400.0).contains(&time.relative);
        let data = self.data;
        if self.bot.id.is_nil()
            || !valid(&self.recording.id)
            || !valid(&self.transcript.id)
            || !valid(&self.realtime_endpoint.id)
            || !valid(&data.language_code)
            || data.words.len() > 256
            || data.participant.name.as_ref().is_some_and(|name| name.len() > 512)
        {
            return None;
        }
        let milliseconds = (data.words.first()?.start_timestamp.relative * 1000.0) as u64;
        let mut oldest = Ms::MAX;
        for word in &data.words {
            if !relative(&word.start_timestamp)
                || word
                    .end_timestamp
                    .as_ref()
                    .is_some_and(|end| !relative(end) || end.relative < word.start_timestamp.relative)
            {
                return None;
            }
            let spoken = chrono::DateTime::parse_from_rfc3339(word.start_timestamp.absolute.as_deref()?)
                .ok()?
                .timestamp_millis();
            oldest = oldest.min(spoken);
        }
        let text = data
            .words
            .iter()
            .map(|word| word.text.trim())
            .filter(|text| !text.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        if text.is_empty() || text.len() > 8 * 1024 {
            return None;
        }
        Some((
            Caption {
                chat: false,
                recording: self.recording.id,
                transcript: self.transcript.id,
                speaker: data.participant.id,
                name: data
                    .participant
                    .name
                    .map(|name| name.trim().to_owned())
                    .filter(|name| !name.is_empty()),
                milliseconds,
                text,
            },
            oldest,
        ))
    }
}

#[derive(Deserialize)]
struct ChatDelivery {
    bot: ChatBot,
    recording: Entity,
    participant_events: Entity,
    realtime_endpoint: Entity,
    data: ChatEvent,
}

#[derive(Deserialize)]
struct ChatBot {
    id: Uuid,
    metadata: serde_json::Value,
}

#[derive(Deserialize)]
struct ChatEvent {
    participant: Speaker,
    timestamp: Timestamp,
    data: Message,
}

#[derive(Deserialize)]
struct Message {
    text: String,
    to: String,
}

// Match a standalone handle, never a display name, an email or a longer handle.
fn mentioned(text: &str) -> bool {
    text.split_whitespace().any(|word| {
        let handle = word.trim_end_matches([',', ':', '.', '?', '!', '।', '，']);
        handle.eq_ignore_ascii_case("@chausar") || handle == "@चौसर"
    })
}

impl ChatDelivery {
    fn mention(self, visit: Uuid) -> Option<(Caption, Ms)> {
        let event = self.data;
        let text = event.data.text.trim();
        let name = event.participant.name.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty());
        if self.bot.id.is_nil()
            || self.bot.metadata["chausar_visit"] != visit.to_string()
            || event.data.to != "everyone"
            || !mentioned(text)
            || text.chars().count() > 2000
            || text.contains(['<', '>'])
            || name
                .as_ref()
                .is_some_and(|n| n.len() > 512 || n.starts_with("Chausar (") || n.contains(char::is_control))
            || [&self.recording.id, &self.participant_events.id, &self.realtime_endpoint.id]
                .iter()
                .any(|id| id.trim().is_empty() || id.len() > 128)
            || !(0.0..86_400.0).contains(&event.timestamp.relative)
        {
            return None;
        }
        let at = chrono::DateTime::parse_from_rfc3339(event.timestamp.absolute.as_deref()?)
            .ok()?
            .timestamp_millis();
        Some((
            Caption {
                chat: true,
                recording: self.recording.id,
                transcript: self.participant_events.id,
                speaker: event.participant.id,
                name,
                milliseconds: (event.timestamp.relative * 1000.0) as u64,
                text: text.to_owned(),
            },
            at,
        ))
    }
}

pub(super) async fn receive(
    State(k): State<Kernel>,
    Path((id, visit)): Path<(String, Uuid)>,
    request: Request,
) -> StatusCode {
    let Some(stream) = k.ext::<Streaming>() else { return StatusCode::NOT_FOUND };
    if visit.is_nil()
        || !id.strip_prefix("rct_").is_some_and(|s| s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        return StatusCode::NOT_FOUND;
    }
    let (parts, body) = request.into_parts();
    let Some(signed) = Signed::headers(&parts.headers, k.now()) else { return StatusCode::UNAUTHORIZED };
    let body = match tokio::time::timeout(Duration::from_secs(5), to_bytes(body, MAX_BODY)).await {
        Ok(Ok(body)) => body,
        Ok(Err(_)) => return StatusCode::PAYLOAD_TOO_LARGE,
        Err(_) => return StatusCode::REQUEST_TIMEOUT,
    };
    // A slow sender cannot keep a previously fresh signature usable indefinitely.
    if Signed::headers(&parts.headers, k.now()).is_none() || !signed.verifies(&stream, &body) {
        return StatusCode::UNAUTHORIZED;
    }
    let (bot, (caption, spoken_at)) = match serde_json::from_slice(&body) {
        Ok(Event::Transcript(event)) => {
            let bot = event.bot.id;
            let Some(line) = event.caption() else { return StatusCode::BAD_REQUEST };
            (bot, line)
        }
        Ok(Event::Chat(event)) => {
            let bot = event.bot.id;
            let Some(line) = event.mention(visit) else { return StatusCode::NO_CONTENT };
            (bot, line)
        }
        Err(_) => return StatusCode::BAD_REQUEST,
    };
    let mut buffer = stream.buffer();
    match k.db().read(|db| {
        let Some(r) = join_receipt(db, &id)? else { return Ok(true) };
        let Some(scope) = scope_for(&r, visit, bot) else { return Ok(true) };
        if caption.chat && (!super::chat_enabled(&r) || spoken_at < r.created_at) {
            return Ok(true);
        }
        if active(&k, db, &stream, &r, &scope)? {
            let replay = Sha256::digest(signed.id.as_bytes()).into();
            // The delivery signature can be refreshed on a provider retry. The
            // authenticated word time travels with the event, even across restarts.
            Ok(buffer.insert(scope, replay, caption, spoken_at, k.now(), Instant::now()))
        } else {
            buffer.remove(&scope);
            Ok(true)
        }
    }) {
        Ok(true) => StatusCode::NO_CONTENT,
        Ok(false) | Err(_) => StatusCode::SERVICE_UNAVAILABLE,
    }
}

pub(crate) fn routes(k: &Kernel) -> Router {
    if k.ext::<Streaming>().is_none() {
        return Router::new();
    }
    Router::new()
        .route(&format!("{PATH}/{{receipt}}/{{visit}}"), axum::routing::post(receive))
        .with_state(k.clone())
}
