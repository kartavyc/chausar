use super::*;
use axum::{
    Router,
    body::Bytes,
    extract::{DefaultBodyLimit, Path, State},
    http::{HeaderMap, StatusCode},
    routing::post,
};
use chausar_kernel::{Kernel, Ms, Secret};
use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;

// Sendblue supplies a static secret over HTTPS, not a signature of the body.
fn authentic(want: &Secret, header: &[u8]) -> bool {
    let tag = |v: &[u8]| {
        let mut mac = Hmac::<Sha256>::new_from_slice(want.expose().as_bytes()).expect("HMAC key");
        mac.update(v);
        mac.finalize()
    };
    !header.is_empty() && tag(header) == tag(want.expose().as_bytes())
}

fn direct(line: &str, v: &Value, now: Ms) -> Option<Inbound> {
    let from = v["from_number"].as_str().filter(|s| number(s))?;
    let handle = v["message_handle"].as_str().filter(|s| !s.trim().is_empty() && s.len() <= 512)?;
    let sent_at = rfc3339(v["date_sent"].as_str()?)?;
    let participants = v["participants"].as_array()?;
    if from == line
        || v["number"] != from
        || v["sendblue_number"] != line
        || v["to_number"] != line
        || v["is_outbound"] != false
        || v["status"] != "RECEIVED"
        || !matches!(v["service"].as_str(), Some("iMessage" | "SMS" | "RCS"))
        || !(v["group_id"].is_null() || v["group_id"] == "")
        || participants.len() != 2
        || !participants.iter().any(|p| p == line)
        || !participants.iter().any(|p| p == from)
        || sent_at <= 0
        || sent_at > now
    {
        return None;
    }
    // A content-free reaction is still a reply. Do not fetch media URLs.
    Some(Inbound {
        external_id: handle.into(),
        thread: from.into(),
        from: from.into(),
        text: v["content"].as_str()?.into(),
        sent_at,
        meta: json!({"service":v["service"]}),
        ..Default::default()
    })
}

async fn receive(
    State(k): State<Kernel>,
    Path(id): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> StatusCode {
    let mut values = headers.get_all("sb-signing-secret").iter();
    let Some(found) = values.next() else { return StatusCode::FORBIDDEN };
    if values.next().is_some() {
        return StatusCode::FORBIDDEN;
    }
    k.db()
        .write_as("system:sendblue", |tx| {
            let row = match connection::get_any(tx, &id) {
                Ok(row) => row,
                Err(e) if e.code == Code::NotFound => return Ok(StatusCode::NOT_FOUND),
                Err(e) => return Err(e),
            };
            let Ok(line) = line(&row) else { return Ok(StatusCode::NOT_FOUND) };
            if chausar_kernel::hold::is_held(tx, &row.workspace_id)? {
                return Ok(StatusCode::NOT_FOUND);
            }
            let saved = k.vault().get_in(tx, &secret_name(&id, HOOK))?;
            if !saved.is_some_and(|s| authentic(&s, found.as_bytes())) {
                return Ok(StatusCode::FORBIDDEN);
            }
            let Ok(v) = serde_json::from_slice::<Value>(&body) else { return Ok(StatusCode::BAD_REQUEST) };
            if let Some(item) = direct(line, &v, tx.now) {
                crate::inbox::ingest::file_signed(tx, &row, &[item])?;
            }
            Ok(StatusCode::OK)
        })
        .unwrap_or(StatusCode::SERVICE_UNAVAILABLE)
}

pub(crate) fn routes(k: &Kernel) -> Router {
    Router::new()
        .route("/hooks/connect/sendblue/{id}", post(receive))
        .layer(DefaultBodyLimit::max(64 * 1024))
        .with_state(k.clone())
}
