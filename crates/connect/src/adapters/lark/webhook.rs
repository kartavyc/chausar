//! Feishu/Lark v2 event callbacks, with TLS at the engine's public relay and the
//! app's verification token checked before any direct chat is filed.
use super::*;
use axum::{
    Json, Router,
    body::Bytes,
    extract::{DefaultBodyLimit, Path, State},
    http::StatusCode,
    response::IntoResponse,
    routing::post,
};
use chausar_kernel::Kernel;
use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;

fn token_matches(want: &Secret, found: &str) -> bool {
    fn tag(key: &Secret, value: &str) -> hmac::digest::CtOutput<Hmac<Sha256>> {
        let mut mac = Hmac::<Sha256>::new_from_slice(key.expose().as_bytes()).expect("HMAC accepts any key");
        mac.update(value.as_bytes());
        mac.finalize()
    }
    tag(want, want.expose()) == tag(want, found)
}

fn direct(row: &Connection, v: &Value) -> Option<Inbound> {
    let s = &v["event"]["sender"];
    let m = &v["event"]["message"];
    let from = s["sender_id"]["open_id"].as_str()?;
    if v["schema"] != "2.0"
        || v["header"]["app_id"] != app(row)
        || v["header"]["event_type"] != "im.message.receive_v1"
        || s["sender_type"] != "user"
        || m["chat_type"] != "p2p"
        || m["message_type"] != "text"
        || from != peer(row)
    {
        return None;
    }
    let chat = m["chat_id"].as_str().filter(|s| valid_id(s, "oc_"))?;
    let msg = m["message_id"].as_str().filter(|s| valid_id(s, "om_"))?;
    let at = m["create_time"].as_str()?.parse::<i64>().ok().filter(|&ms| ms > 0)?;
    let content: Value = serde_json::from_str(m["content"].as_str()?).ok()?;
    let text = content["text"].as_str().filter(|s| valid_text(s))?;
    Some(Inbound {
        external_id: msg.into(),
        thread: format!("{}:{chat}", row.id),
        from: from.into(),
        text: text.into(),
        sent_at: at,
        meta: json!({"lark_chat": chat}),
        ..Default::default()
    })
}

async fn webhook(State(k): State<Kernel>, Path(id): Path<String>, bytes: Bytes) -> impl IntoResponse {
    let Ok(v) = serde_json::from_slice::<Value>(&bytes) else {
        return (StatusCode::BAD_REQUEST, Json(json!({})));
    };
    let challenge = v["type"] == "url_verification";
    let auth = if challenge { &v["token"] } else { &v["header"]["token"] };
    let Some(token) = auth.as_str().filter(|s| s.len() <= 512) else {
        return (StatusCode::FORBIDDEN, Json(json!({})));
    };
    let result = k.db().write_as("system:lark", |tx| {
        let row = match crate::connection::get_any(tx, &id) {
            Ok(row) if active(&row) => row,
            Ok(_) => return Ok((StatusCode::NOT_FOUND, json!({}))),
            Err(e) if e.code == Code::NotFound => return Ok((StatusCode::NOT_FOUND, json!({}))),
            Err(e) => return Err(e),
        };
        if chausar_kernel::hold::is_held(tx, &row.workspace_id)? {
            return Ok((StatusCode::NOT_FOUND, json!({})));
        }
        match crate::mcp::restrictions::require_personal(tx, &row.workspace_id) {
            Err(e) if e.code == Code::Denied => return Ok((StatusCode::NOT_FOUND, json!({}))),
            other => other?,
        }
        let saved = k.vault().get_in(tx, &secret_name(&id, VERIFY))?;
        if !saved.is_some_and(|want| token_matches(&want, token)) {
            return Ok((StatusCode::FORBIDDEN, json!({})));
        }
        if challenge {
            let Some(value) = v["challenge"].as_str().filter(|s| !s.is_empty() && s.len() <= 256) else {
                return Ok((StatusCode::BAD_REQUEST, json!({})));
            };
            return Ok((StatusCode::OK, json!({"challenge": value})));
        }
        if v["header"]["app_id"] != app(&row) {
            return Ok((StatusCode::FORBIDDEN, json!({})));
        }
        if let Some(item) = direct(&row, &v).filter(|it| it.sent_at <= tx.now.saturating_add(300_000)) {
            crate::inbox::ingest::file(tx, &row, &[item])?;
        }
        // Acknowledging unsupported events keeps the provider from delivering them again.
        Ok((StatusCode::OK, json!({})))
    });
    let (status, body) = result.unwrap_or((StatusCode::SERVICE_UNAVAILABLE, json!({})));
    (status, Json(body))
}

pub(crate) fn routes(k: &Kernel) -> Router {
    Router::new()
        .route("/hooks/connect/lark/{id}", post(webhook))
        .layer(DefaultBodyLimit::max(64 * 1024))
        .with_state(k.clone())
}
