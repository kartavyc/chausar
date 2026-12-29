//! Socket Mode uses an app token. Its deliveries can be for a different
//! installation than the bot token that will actually answer.
use super::*;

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

pub(super) fn incoming(account: &Identity, env: &Value) -> Option<Inbound> {
    let (team, bot) = account.id.split_once(':')?;
    let payload = &env["payload"];
    let ev = &payload["event"];
    if env["type"] != "events_api"
        || payload["team_id"] != team
        || !payload["authorizations"]
            .as_array()?
            .iter()
            .any(|a| a["is_bot"] == true && a["user_id"] == bot && a["team_id"] == team)
        || !matches!(ev["type"].as_str(), Some("message" | "app_mention"))
        || !ev["bot_id"].is_null()
        || !ev["subtype"].is_null()
    {
        return None;
    }
    let channel = id(&ev["channel"])?;
    let from = id(&ev["user"])?;
    let direct = ev["channel_type"] == "im";
    if from == bot || direct != channel.starts_with('D') || (!direct && !channel.starts_with(['C', 'G'])) {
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
    Some(Inbound {
        attachments,
        meta,
        // message and app_mention for the same post share this key.
        external_id: format!("{channel}:{ts}"),
        thread,
        from: from.into(),
        mentioned: ev["type"] == "app_mention" || text.contains(&format!("<@{bot}>")),
        group: !direct,
        text,
        sent_at,
        ..Default::default()
    })
}
