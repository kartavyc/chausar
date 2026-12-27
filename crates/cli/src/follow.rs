//! `chausar events`: follow an engine's durable events over the WebSocket protocol, reconnecting
//! with the last sequence seen, so a dropped connection loses nothing and repeats nothing.

use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use std::io::Write;
use std::time::Duration;
use tokio_tungstenite::tungstenite::Message;

pub async fn follow(
    url: &str,
    token: &str,
    from: Option<i64>,
    count: Option<usize>,
    topic: Option<&str>,
) -> anyhow::Result<()> {
    let ws_url = format!("{}/rpc", url.replacen("http", "ws", 1));
    let mut cursor = from;
    let mut seen = 0usize;
    let mut backoff = Duration::from_millis(200);
    loop {
        match session(&ws_url, token, &mut cursor, &mut seen, count, topic).await {
            Ok(true) => return Ok(()),
            Ok(false) => {}
            Err(e) => eprintln!("connection lost ({e}); reconnecting after seq {}", cursor.unwrap_or(0)),
        }
        tokio::time::sleep(backoff).await;
        backoff = (backoff * 2).min(Duration::from_secs(5));
    }
}

/// One connection. Returns true when `count` events have been printed.
async fn session(
    url: &str,
    token: &str,
    cursor: &mut Option<i64>,
    seen: &mut usize,
    count: Option<usize>,
    topic: Option<&str>,
) -> anyhow::Result<bool> {
    let (ws, _) =
        tokio::time::timeout(Duration::from_secs(5), tokio_tungstenite::connect_async(url)).await??;
    let (mut tx, mut rx) = ws.split();
    tx.send(Message::Text(json!({ "token": token }).to_string().into())).await?;
    let mut out = std::io::stdout();
    loop {
        let msg = tokio::time::timeout(Duration::from_secs(30), rx.next()).await?;
        let Some(msg) = msg else { anyhow::bail!("closed") };
        let Message::Text(text) = msg? else { continue };
        let v: Value = serde_json::from_str(&text)?;
        if let Some(h) = v.get("hello") {
            let from = cursor.unwrap_or_else(|| h["seq"].as_i64().unwrap_or(0));
            tx.send(Message::Text(
                json!({ "id": 1, "subscribe": { "from": from, "channels": [] } }).to_string().into(),
            ))
            .await?;
        } else if let Some(e) = v.get("event") {
            let seq = e["seq"].as_i64().unwrap_or(0);
            if cursor.is_some_and(|c| seq <= c) {
                continue;
            }
            *cursor = Some(seq);
            if topic.is_none_or(|t| e["topic"] == t) {
                writeln!(out, "{e}")?;
                out.flush()?;
                *seen += 1;
                if count.is_some_and(|c| *seen >= c) {
                    return Ok(true);
                }
            }
        } else if let Some(err) = v.get("error") {
            anyhow::bail!("{}", err["message"].as_str().unwrap_or("refused"));
        }
    }
}
