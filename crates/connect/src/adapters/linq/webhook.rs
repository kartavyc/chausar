use super::*;
use axum::{
    Router,
    body::Bytes,
    extract::{DefaultBodyLimit, Path, State},
    http::{HeaderMap, StatusCode},
    routing::post,
};
use chausar_kernel::{Ms, Secret};
use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;

fn authentic(headers: &HeaderMap, body: &[u8], now: Ms, key: &Secret) -> Option<()> {
    let one = |name: &str| {
        let mut values = headers.get_all(name).iter();
        let s = values.next()?.to_str().ok()?;
        values.next().is_none().then_some(s)
    };
    let id = one("webhook-id")?;
    let ts = one("webhook-timestamp")?;
    let signatures = one("webhook-signature")?;
    if id.is_empty()
        || id.len() > 128
        || !id.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
        || signatures.len() > 1024
        || !ts.bytes().all(|c| c.is_ascii_digit())
        || (now / 1000).abs_diff(ts.parse().ok()?) > 300
    {
        return None;
    }
    let mut mac = Hmac::<Sha256>::new_from_slice(&signing_key(key.expose())?).ok()?;
    mac.update(format!("{id}.{ts}.").as_bytes());
    mac.update(body);
    signatures
        .split_ascii_whitespace()
        .any(|s| {
            s.strip_prefix("v1,")
                .and_then(|v| STANDARD.decode(v).ok())
                .is_some_and(|tag| mac.clone().verify_slice(&tag).is_ok())
        })
        .then_some(())
}

// Reject contradictory handles, including events with an unrecognised owner.
fn number(fields: [&Value; 3]) -> Option<String> {
    let mut values = fields.into_iter().filter(|v| !v.is_null()).map(|v| v.as_str().and_then(phone));
    let first = values.next()??;
    values.all(|n| n.as_ref() == Some(&first)).then_some(first)
}

fn event(line: &str, body: &Value, now: Ms) -> Option<Inbound> {
    let d = &body["data"];
    let chat = &d["chat"];
    if number([&chat["owner_handle"]["handle"], &d["recipient_handle"]["handle"], &d["recipient_phone"]])?
        != line
    {
        return None;
    }
    let event = body["event_type"].as_str()?;
    if event != "message.received" {
        let status = match event {
            "message.delivered" => "delivered",
            "message.read" => "read",
            "message.failed" => "failed",
            // Inbox already records API acceptance separately from delivery.
            _ => return None,
        };
        let id = identifier(&d["id"])
            .or_else(|| identifier(&d["message_id"]))
            .or_else(|| identifier(&d["message"]["id"]))?;
        return Some(Inbound { external_id: id.into(), status: Some(status.into()), ..Default::default() });
    }
    let sender = &d["sender_handle"];
    let from = number([&sender["handle"], &d["from_handle"]["handle"], &d["from"]])?;
    let sent_at = rfc3339(d["sent_at"].as_str().or_else(|| d["received_at"].as_str())?)?;
    if d["direction"] != "inbound"
        || d["is_from_me"] == true
        || sender["is_me"] == true
        || d["from_handle"]["is_me"] == true
        || chat["owner_handle"]["is_me"] == false
        || chat["is_group"] != false
        || from == line
        || sent_at <= 0
        || sent_at > now.saturating_add(300_000)
        || (chat.get("handles").is_some() && !super::api::pair(chat, line, &from))
    {
        return None;
    }
    let mut words = vec![];
    for part in d["parts"].as_array()? {
        if part["type"] == "text" {
            words.push(part["value"].as_str()?);
        }
    }
    let text = words.join("\n");
    if text.trim().is_empty() || text.contains('\0') {
        return None;
    }
    let service = match d["service"].as_str() {
        Some(s @ ("SMS" | "RCS" | "iMessage")) => Some(s),
        _ => None,
    };
    Some(Inbound {
        external_id: identifier(&d["id"])?.into(),
        thread: identifier(&chat["id"])?.into(),
        from,
        text,
        sent_at,
        meta: json!({"service":service,"linq_chat":chat["id"]}),
        ..Default::default()
    })
}

async fn receive(
    State(k): State<Kernel>,
    Path(id): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> StatusCode {
    k.db()
        .write_as("system:linq", |tx| {
            let row = match connection::get_any(tx, &id) {
                Ok(row) => row,
                Err(e) if e.code == Code::NotFound => return Ok(StatusCode::NOT_FOUND),
                Err(e) => return Err(e),
            };
            let Ok(line) = line(&row) else { return Ok(StatusCode::NOT_FOUND) };
            if private(&k, tx, &row.workspace_id).is_err() || agent(tx, &row).is_err() {
                return Ok(StatusCode::NOT_FOUND);
            }
            let key = k.vault().get_in(tx, &connection::secret_name(&id, HOOK))?;
            if key.and_then(|key| authentic(&headers, &body, tx.now, &key)).is_none() {
                return Ok(StatusCode::FORBIDDEN);
            }
            let Ok(v) = serde_json::from_slice::<Value>(&body) else { return Ok(StatusCode::BAD_REQUEST) };
            if let Some(item) = event(line, &v, tx.now) {
                crate::inbox::ingest::file_signed(tx, &row, &[item])?;
            }
            Ok(StatusCode::OK)
        })
        .unwrap_or(StatusCode::SERVICE_UNAVAILABLE)
}

pub(crate) fn routes(k: &Kernel) -> Router {
    Router::new()
        .route("/hooks/connect/linq/{id}", post(receive))
        .layer(DefaultBodyLimit::max(64 * 1024))
        .with_state(k.clone())
}
