//! Socket Mode uses an app token. Its deliveries can be for a different
//! installation than the bot token that will actually answer.
use super::*;
use futures::{SinkExt, StreamExt};

fn id(value: &Value) -> Option<&str> {
    value.as_str().filter(|s| !s.is_empty() && s.bytes().all(|c| c.is_ascii_alphanumeric()))
}

pub(super) fn identity(v: &Value) -> Result<Identity> {
    let (Some(team), Some(user)) = (id(&v["team_id"]), id(&v["user_id"])) else {
        return Err(Error::new(Code::AuthRequired, "Repair the Slack connection with a new token."));
    };
    Ok(Identity {
        id: format!("{team}:{user}"),
        name: v["team"].as_str().unwrap_or("Slack").into(),
        email: None,
        handle: Some(format!("<@{user}>")),
    })
}

fn timestamp(value: &Value) -> Option<(&str, i64)> {
    let text = value.as_str()?;
    let (seconds, fraction) = text.split_once('.')?;
    if seconds.is_empty()
        || fraction.is_empty()
        || !seconds.bytes().chain(fraction.bytes()).all(|n| n.is_ascii_digit())
    {
        return None;
    }
    Some((text, seconds.parse::<i64>().ok()?.checked_mul(1000)?))
}

pub(super) fn posted(v: &Value, channel: &str, root: Option<&str>) -> Result<Value> {
    let ch = id(&v["channel"]).ok_or_else(uncertain_send)?;
    let (ts, _) = timestamp(&v["ts"]).ok_or_else(uncertain_send)?;
    // Posting to a user can open a DM. A channel or thread already has an exact destination.
    let opened_dm = root.is_none() && channel.starts_with(['U', 'W']) && ch.starts_with('D');
    if (ch != channel && !opened_dm)
        || root == Some(ts)
        || v["message"]["thread_ts"] != json!(root)
        || v["message"].get("ts").is_some_and(|echoed| echoed != ts)
    {
        return Err(uncertain_send());
    }
    Ok(json!({"id":format!("{ch}:{ts}"),"thread":root.map_or_else(||ch.to_owned(),|t|format!("{ch}:{t}"))}))
}

pub(super) fn incoming(account: &Identity, env: &Value) -> Option<Inbound> {
    let (team, bot) = account.id.split_once(':')?;
    let payload = &env["payload"];
    let ev = &payload["event"];
    let share = ev["subtype"] == "file_share";
    if env["type"] != "events_api"
        || env["envelope_id"].as_str().is_none_or(str::is_empty)
        || (!payload["type"].is_null() && payload["type"] != "event_callback")
        || payload["team_id"] != team
        || !payload["authorizations"]
            .as_array()?
            .iter()
            .any(|a| a["is_bot"] == true && a["user_id"] == bot && a["team_id"] == team)
        || !matches!(ev["type"].as_str(), Some("message" | "app_mention"))
        || !ev["bot_id"].is_null()
        || !ev["bot_profile"].is_null()
        || !ev["app_id"].is_null()
        || ev["hidden"] == true
        || !ev["edited"].is_null()
        || (!ev["subtype"].is_null() && !share)
    {
        return None;
    }
    let channel = id(&ev["channel"])?;
    let from = id(&ev["user"])?;
    let direct = ev["channel_type"] == "im";
    if from == bot
        || from == "USLACKBOT"
        || !from.starts_with(['U', 'W'])
        || direct != channel.starts_with('D')
        || (!direct && !channel.starts_with(['C', 'G']))
    {
        return None;
    }
    let (ts, sent_at) = timestamp(&ev["ts"])?;
    let thread = if !ev["thread_ts"].is_null() {
        format!("{channel}:{}", timestamp(&ev["thread_ts"])?.0)
    } else if direct {
        channel.to_owned()
    } else {
        format!("{channel}:{ts}")
    };
    let text = ev["text"].as_str().unwrap_or_default().to_owned();
    let (attachments, meta) = files::files(&ev["files"], true);
    // An inaccessible or malformed share must not turn into a text-only
    // delivery and accidentally match a workflow for messages without files.
    if share && attachments.is_empty() {
        return None;
    }
    Some(Inbound {
        attachments,
        meta,
        // message and app_mention for the same post share this key.
        external_id: format!("{channel}:{ts}"),
        thread,
        from: from.into(),
        mentioned: ev["type"] == "app_mention"
            || text.split("<@").skip(1).any(|part| {
                part.split_once('>').is_some_and(|(mention, _)| {
                    mention == bot || mention.split_once('|').is_some_and(|(user, _)| user == bot)
                })
            }),
        group: !direct,
        text,
        sent_at,
        ..Default::default()
    })
}

// The socket authenticates the app, independently of the bot installation.
// Check that the bot still belongs to this account before opening a window.
// Let the poll transaction record failures only after checking for a repair.
async fn request(c: &Conn, method: &str, token: &chausar_kernel::Secret) -> Result<(Value, Option<String>)> {
    let req = c.http().post(format!("{}/{method}", c.base())).bearer_auth(token.expose()).json(&json!({}));
    let response = c.timed(req).send().await.map_err(|e| crate::http::transport("Slack", e.without_url()))?;
    let scopes = response.headers().get("x-oauth-scopes").map(|v| v.to_str().unwrap_or_default().to_owned());
    Ok((slack_result(crate::http::read("Slack", "slack", response).await?)?, scopes))
}

pub(super) async fn poll(c: &Conn) -> Result<Option<Batch>> {
    let revisions = || {
        c.ctx.read(|db| {
            let revision =
                |field| c.ctx.k.vault().revision_in(db, &crate::connection::secret_name(&c.row.id, field));
            Ok((revision("token")?, revision("app_token")?))
        })
    };
    let before = revisions()?;
    let batch = window(c).await;
    // The same installation can be repaired in the same millisecond. Never
    // file its predecessor's events or expire a replacement on a late error.
    if before != revisions()? {
        return Ok(Some(Batch::default()));
    }
    batch
}

async fn window(c: &Conn) -> Result<Option<Batch>> {
    let Some(account) = c.row.account.as_ref() else { return Ok(None) };
    // Keep both credentials from this poll. A repair while auth.test is
    // pending must not send a replacement app token to the previous address.
    let bot = c.secret("token")?;
    let app = c.secret("app_token")?;
    let (auth, scopes) = request(c, "auth.test", &bot).await?;
    if identity(&auth)?.id != account.id {
        return Err(Error::new(Code::AuthRequired, "Repair the Slack connection with a new token."));
    }
    let can_read = id(&auth["bot_id"]).is_some()
        && scopes.as_deref().is_some_and(|s| s.split(',').any(|scope| scope.trim() == "files:read"));
    let (open, _) = request(c, "apps.connections.open", &app).await?;
    let url = open["url"].as_str().ok_or_else(|| Error::unavailable("Slack gave no socket address."))?;
    let (mut ws, _) = tokio_tungstenite::connect_async(url)
        .await
        .map_err(|_| Error::unavailable("Could not open Slack's socket."))?;
    let window = std::time::Duration::from_secs(
        c.row.config.get("long_poll_seconds").and_then(Value::as_u64).unwrap_or(25),
    );
    let deadline = tokio::time::Instant::now() + window;
    let mut items = vec![];
    loop {
        let next = tokio::time::timeout_at(deadline, ws.next()).await;
        let Ok(Some(Ok(msg))) = next else { break };
        let tokio_tungstenite::tungstenite::Message::Text(text) = msg else { continue };
        let Ok(env) = serde_json::from_str::<Value>(&text) else { continue };
        if let Some(id) = env["envelope_id"].as_str() {
            ws.send(tokio_tungstenite::tungstenite::Message::Text(
                json!({ "envelope_id": id }).to_string().into(),
            ))
            .await
            .ok();
        }
        if env["type"] == "disconnect" {
            break;
        }
        if let Some(item) = incoming(account, &env)
            && (can_read || item.attachments.is_empty())
        {
            items.push(item);
        }
    }
    ws.close(None).await.ok();
    Ok(Some(Batch { items, cursor: None, more: false }))
}
