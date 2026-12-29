use crate::connector::{Conn, Inbound};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// A grant covers one provider-authenticated person in one place on one bot connection.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize, schemars::JsonSchema)]
#[schemars(rename = "DiscordScope")]
pub(crate) struct Scope {
    pub guild_id: Option<String>,
    pub channel_id: String,
    pub sender_id: String,
}

impl Scope {
    pub(crate) fn read(item: &Inbound) -> Option<Self> {
        let scope: Scope = serde_json::from_value(item.meta["discord_scope"].clone()).ok()?;
        (scope.valid()
            && scope.channel_id == item.thread
            && scope.sender_id == item.from
            && scope.guild_id.is_some() == item.group
            && (!item.group || item.mentioned))
            .then_some(scope)
    }

    pub(crate) fn valid(&self) -> bool {
        valid_id(&self.channel_id)
            && valid_id(&self.sender_id)
            && self.guild_id.as_deref().is_none_or(valid_id)
    }

    pub(crate) fn allowed(&self, config: &Value) -> bool {
        self.guild_id.is_none()
            || (config["group_mode"] != "off"
                && config["channels"]
                    .as_str()
                    .filter(|s| !s.trim().is_empty())
                    .is_none_or(|s| s.split(',').any(|id| id.trim() == self.channel_id)))
    }
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Departure {
    Guild(String),
    Channel(String),
    MissingGuilds(Vec<String>),
}

impl Departure {
    fn control(self) -> Inbound {
        Inbound { meta: json!({"discord_departure":self}), ..Default::default() }
    }
}

pub(crate) fn valid_id(id: &str) -> bool {
    id.len() <= 20 && id.bytes().all(|b| b.is_ascii_digit()) && id.parse::<u64>().is_ok_and(|n| n > 0)
}

pub(super) fn ready(data: &Value) -> Option<Inbound> {
    let guilds = data["guilds"]
        .as_array()?
        .iter()
        .map(|g| g["id"].as_str().filter(|id| valid_id(id)).map(str::to_owned))
        .collect::<Option<Vec<_>>>()?;
    Some(Departure::MissingGuilds(guilds).control())
}

pub(super) fn decode(c: &Conn, me: &str, event: &str, data: &Value) -> Option<Inbound> {
    match event {
        "GUILD_DELETE" if data["unavailable"] != true => {
            let id = data["id"].as_str().filter(|id| valid_id(id))?;
            Some(Departure::Guild(id.into()).control())
        }
        "CHANNEL_DELETE" | "THREAD_DELETE" => {
            let id = data["id"].as_str().filter(|id| valid_id(id))?;
            Some(Departure::Channel(id.into()).control())
        }
        "MESSAGE_CREATE" => message(&c.row.config, me, data),
        _ => None,
    }
}

fn message(config: &Value, me: &str, data: &Value) -> Option<Inbound> {
    let author = &data["author"];
    let sender = author["id"].as_str()?;
    if sender == me
        || author["bot"] == true
        || author["system"] == true
        || !data["webhook_id"].is_null()
        || !matches!(data["type"].as_u64(), Some(0 | 19))
    {
        return None;
    }
    let scope = Scope {
        guild_id: if data["guild_id"].is_null() { None } else { Some(data["guild_id"].as_str()?.into()) },
        channel_id: data["channel_id"].as_str()?.into(),
        sender_id: sender.into(),
    };
    let group = scope.guild_id.is_some();
    let mentioned = data["mentions"].as_array().is_some_and(|xs| xs.iter().any(|u| u["id"] == me));
    if !scope.valid() || !scope.allowed(config) || (group && !mentioned) {
        return None;
    }
    let content = data["content"].as_str().unwrap_or_default();
    let words = if group {
        let content = content.trim_start();
        content
            .strip_prefix(&format!("<@{me}>"))
            .or_else(|| content.strip_prefix(&format!("<@!{me}>")))
            .map(str::trim_start)
            .unwrap_or(content)
    } else {
        content
    };
    Some(Inbound {
        external_id: data["id"].as_str().filter(|id| valid_id(id))?.into(),
        thread: scope.channel_id.clone(),
        from: scope.sender_id.clone(),
        group,
        mentioned,
        text: words.chars().take(4000).collect(),
        sent_at: super::super::rfc3339(data["timestamp"].as_str()?)?,
        attachments: super::super::files::files(&data["attachments"], false).0,
        // Ignore embeds, author names, reply bodies, ping roles and raw attachment URLs.
        meta: json!({"discord_scope":scope}),
        ..Default::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_provider_addressed_human_messages_expose_the_current_payload() {
        let mut event = json!({"id":"100", "channel_id":"201", "guild_id":"301", "type":19,
            "timestamp":"2026-01-05T04:31:00+00:00", "author":{"id":"401","global_name":"unused"},
            "content":"<@900> quote", "mentions":[], "referenced_message":{"content":"private history"},
            "attachments":[{"filename":"quote.txt","url":"https://example.invalid/signed-file","size":20}]});
        assert!(message(&Value::Null, "900", &event).is_none(), "text cannot attest to a mention");
        event["mentions"] = json!([{"id":"900"}]);
        assert!(message(&json!({"channels":"202"}), "900", &event).is_none());
        let item = message(&Value::Null, "900", &event).unwrap();
        assert!(item.group && item.mentioned);
        assert_eq!(item.text, "quote");
        assert_eq!(Scope::read(&item).unwrap().guild_id.as_deref(), Some("301"));
        let filed = serde_json::to_string(&item).unwrap();
        for excluded in ["private history", "signed-file", "unused"] {
            assert!(!filed.contains(excluded));
        }
        assert_eq!(item.attachments[0].name, "quote.txt");
        event["webhook_id"] = json!("402");
        assert!(message(&Value::Null, "900", &event).is_none());
        event["webhook_id"] = Value::Null;
        event["author"]["bot"] = json!(true);
        assert!(message(&Value::Null, "900", &event).is_none());
        event["author"]["bot"] = Value::Null;
        event["guild_id"] = Value::Null;
        event["mentions"] = json!([]);
        assert!(!message(&Value::Null, "900", &event).unwrap().group);
    }
}
