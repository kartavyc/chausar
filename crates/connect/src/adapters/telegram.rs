//! Telegram Bot API with long polling (`getUpdates`), so no public address is needed.
//! Reference: https://core.telegram.org/bots/api

use super::*;
use crate::connection;
use chausar_kernel::{Ctx, rusqlite::Connection};

pub struct Telegram(Manifest);

#[derive(Deserialize, JsonSchema)]
pub struct Send {
    /// Chat id (a number) or @channelusername.
    pub to: String,
    pub text: String,
    /// Reply to this message id.
    #[serde(default)]
    pub reply_to: Option<i64>,
    #[serde(default)]
    pub key: Option<String>,
    #[serde(default)]
    pub thread: Option<String>,
}
#[derive(Deserialize, JsonSchema)]
pub struct Empty {}

impl Telegram {
    pub fn new() -> Self {
        Telegram(Manifest {
            id: "telegram".into(),
            name: "Telegram".into(),
            enables: "Receive and answer Telegram messages through your own bot.".into(),
            category: "messaging".into(),
            sign_in: vec![key_sign_in(
                SignInKind::BotToken,
                "Bot token",
                vec![Field::secret(
                    "token",
                    "Bot token",
                    "From @BotFather in Telegram: /newbot, then copy the token.",
                )],
            )],
            scopes: vec![],
            cost: "Free.".into(),
            setup: strings(&[
                "In Telegram, open @BotFather and send /newbot.",
                "Choose a name and a username ending in bot.",
                "Copy the token BotFather gives you and paste it here.",
                "To use it in a group, add the bot to the group. By default it only answers when mentioned.",
            ]),
            capabilities: strings(&[
                "send telegram messages",
                "receive telegram messages",
                "reply in groups",
            ]),
            triggers: strings(&["message received"]),
            alternatives: strings(&["whatsapp", "slack", "discord"]),
            keywords: strings(&["telegram", "chat", "bot", "message customers"]),
            verification: Verification::Documented,
            verification_note: None,
            docs_url: "https://core.telegram.org/bots/api".into(),
            base_url: "https://api.telegram.org".into(),
            verbs: vec![
                verb::<Send>(
                    "send",
                    "Send a Telegram message",
                    Effect::Send,
                    "Send a text message to a chat the bot can reach.",
                )
                .recipient("to")
                .words("text"),
                verb::<Empty>("me", "Who the bot is", Effect::Fetch, "The bot's name and username."),
            ],
        })
    }
}

/// A repair can replace the token without changing the account or the clock.
pub(crate) fn revision(ctx: &Ctx, db: &Connection, id: &str) -> Result<Option<String>> {
    Ok(ctx.k.vault().versioned_in(db, &connection::secret_name(id, "token"))?.map(|(_, rev)| rev))
}

/// Telegram answers `{ok, result}` or `{ok:false, error_code, description, parameters}`.
async fn api(c: &Conn, method: &str, body: Value) -> Result<Value> {
    // Bind the revision to the credential used in the request. Keep the URL out of logs.
    let (url, used) = c.ctx.read(|db| {
        let (token, rev) =
            c.ctx.k.vault().versioned_in(db, &connection::secret_name(&c.row.id, "token"))?.ok_or_else(
                || {
                    Error::new(Code::AuthRequired, "The Telegram bot token is missing.")
                        .recovery("Open Connections and repair this connection.")
                        .data(json!({"connector":"telegram"}))
                },
            )?;
        Ok((format!("{}/bot{}/{method}", c.base(), token.expose()), rev))
    })?;
    let r = c
        .timed(c.http().post(url).json(&body))
        .send()
        .await
        .map_err(|e| crate::http::transport("Telegram", e.without_url()))?;
    let status = r.status().as_u16();
    let v: Value = r.json().await.map_err(|e| crate::http::transport("Telegram", e.without_url()))?;
    if v["ok"].as_bool() == Some(true) {
        return Ok(v["result"].clone());
    }
    let code = v["error_code"].as_u64().map_or(status, |c| c as u16);
    if code == 401 || code == 404 {
        let refused = Error::new(Code::AuthRequired, "Telegram no longer accepts this bot token.");
        if method == "getUpdates" {
            // A long poll can outlive a repair. Only the poller can expire the bot
            // after checking the connection and cursor in its filing transaction.
            return Err(refused.data(json!({"connector": "telegram"})));
        }
        c.ctx.write(|tx| {
            if revision(&c.ctx, tx, &c.row.id)?.as_ref() == Some(&used) {
                let current = connection::get(tx, &c.row.workspace_id, &c.row.id)?;
                if current.state == c.row.state && current.config == c.row.config {
                    connection::record_problem(tx, &current, &refused.message, true)?;
                }
            }
            Ok(())
        })?;
    }
    let retry = v.pointer("/parameters/retry_after").and_then(Value::as_u64);
    let e = crate::http::status(
        "Telegram",
        "telegram",
        code,
        &json!({ "description": v["description"] }).to_string(),
        retry,
    );
    Err(e)
}

#[async_trait::async_trait]
impl Connector for Telegram {
    fn manifest(&self) -> &Manifest {
        &self.0
    }
    async fn identify(&self, c: &Conn) -> Result<Identity> {
        let me = api(c, "getMe", json!({})).await?;
        Ok(Identity {
            id: me["id"].to_string(),
            name: me["first_name"].as_str().unwrap_or("Bot").into(),
            email: None,
            handle: me["username"].as_str().map(|u| format!("@{u}")),
        })
    }
    async fn call(&self, c: &Conn, verb: &str, input: Value) -> Result<Value> {
        match verb {
            "send" => {
                let i: Send = parse(input)?;
                let chat = i.thread.clone().unwrap_or(i.to.clone());
                let mut body = json!({ "chat_id": chat, "text": i.text });
                if let Some(r) = i.reply_to {
                    body["reply_parameters"] = json!({ "message_id": r });
                }
                let m = api(c, "sendMessage", body).await?;
                Ok(
                    json!({ "id": format!("{}:{}", m["chat"]["id"], m["message_id"]), "thread": m["chat"]["id"].to_string() }),
                )
            }
            "me" => Ok(serde_json::to_value(self.identify(c).await?)?),
            v => Err(unknown_verb(&self.0.name, v)),
        }
    }
    async fn poll(&self, c: &Conn, cursor: Option<Value>) -> Result<Option<Batch>> {
        let offset = cursor.as_ref().and_then(|v| v["offset"].as_i64()).unwrap_or(0);
        let wait = c.row.config.get("long_poll_seconds").and_then(Value::as_i64).unwrap_or(25);
        let updates = api(c, "getUpdates", json!({ "offset": offset, "timeout": wait, "allowed_updates": ["message", "edited_message", "channel_post"] })).await?;
        let me = c.row.account.as_ref().and_then(|a| a.handle.clone()).unwrap_or_default().to_lowercase();
        let mut items = Vec::new();
        let mut next = offset;
        for u in updates.as_array().cloned().unwrap_or_default() {
            next = next.max(u["update_id"].as_i64().unwrap_or(0) + 1);
            let m = u.get("message").or_else(|| u.get("channel_post")).cloned().unwrap_or(Value::Null);
            if m.is_null() {
                continue;
            }
            let chat = &m["chat"];
            let group = chat["type"].as_str().is_some_and(|t| t != "private");
            let text = m["text"].as_str().or(m["caption"].as_str()).unwrap_or_default().to_string();
            let from = &m["from"];
            let name = [from["first_name"].as_str(), from["last_name"].as_str()]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(" ");
            let mentioned = !me.is_empty() && text.to_lowercase().contains(&me)
                || m.pointer("/reply_to_message/from/is_bot").and_then(Value::as_bool) == Some(true);
            let mut attachments = Vec::new();
            if let Some(d) = m.get("document") {
                attachments.push(crate::connector::Attachment {
                    name: d["file_name"].as_str().unwrap_or("file").into(),
                    mime: d["mime_type"].as_str().unwrap_or("application/octet-stream").into(),
                    size: d["file_size"].as_u64().unwrap_or(0),
                    reference: d["file_id"].as_str().map(str::to_string),
                });
            }
            if let Some(p) = m.get("photo").and_then(Value::as_array).and_then(|a| a.last()) {
                attachments.push(crate::connector::Attachment {
                    name: "photo.jpg".into(),
                    mime: "image/jpeg".into(),
                    size: p["file_size"].as_u64().unwrap_or(0),
                    reference: p["file_id"].as_str().map(str::to_string),
                });
            }
            items.push(Inbound {
                external_id: format!("{}:{}", chat["id"], m["message_id"]),
                thread: chat["id"].to_string(),
                subject: chat["title"].as_str().map(str::to_string),
                from: if from.is_null() { chat["id"].to_string() } else { from["id"].to_string() },
                from_name: (!name.is_empty())
                    .then_some(name)
                    .or(from["username"].as_str().map(str::to_string)),
                text,
                sent_at: m["date"].as_i64().unwrap_or(0) * 1000,
                attachments,
                group,
                mentioned,
                ..Default::default()
            });
        }
        Ok(Some(Batch { more: false, items, cursor: Some(json!({ "offset": next })) }))
    }
}
