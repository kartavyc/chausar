//! Slack (Web API to send, Socket Mode to receive, so no public address is needed) and Discord
//! (REST to send, with opt-in Gateway access for incoming messages).

pub(crate) mod discord;
mod files;
mod slack;

use super::*;

#[derive(Deserialize, JsonSchema)]
pub struct Send {
    /// Channel id (C..., D...), or a user id for a direct message.
    pub to: String,
    pub text: String,
    /// Reply in this thread.
    #[serde(default)]
    pub thread: Option<String>,
    #[serde(default)]
    pub key: Option<String>,
}

pub(super) fn uncertain_send() -> Error {
    Error::new(Code::Uncertain, "We can't tell whether this message was sent.")
}

// Discord and Telegram use the chat itself as the thread. The optional
// Inbox field must never override the recipient shown at approval.
pub(super) fn check_chat(to: &str, thread: Option<&str>) -> Result<()> {
    if thread.is_some_and(|id| id != to) {
        return Err(Error::invalid(
            "The recipient or sending account changed. Check this conversation before sending.",
        ));
    }
    Ok(())
}

// ---------- Slack ----------

pub struct Slack(Manifest);

impl Slack {
    pub fn new() -> Self {
        Slack(Manifest {
            id: "slack".into(),
            name: "Slack".into(),
            enables: "Answer messages and mentions in your Slack workspace, and post updates.".into(),
            category: "messaging".into(),
            sign_in: vec![key_sign_in(
                SignInKind::BotToken,
                "Slack app tokens",
                vec![
                    Field::secret(
                        "token",
                        "Bot token",
                        "OAuth and Permissions page of your Slack app, starting xoxb-.",
                    ),
                    Field::secret(
                        "app_token",
                        "App-level token",
                        "Basic Information, App-level tokens, with connections:write, starting xapp-.",
                    ),
                ],
            )],
            scopes: vec![
                scope("chat:write", "Post messages and replies."),
                scope("app_mentions:read", "See when someone mentions the app."),
                scope("files:read", "Read the submitted files"),
                scope("im:history", "Read direct messages sent to the app."),
                scope("channels:history", "Read messages in channels the app was added to."),
                scope("users:read", "Show people's names."),
            ],
            cost: "Free on every Slack plan.".into(),
            setup: strings(&[
                "Open api.slack.com/apps and create an app from scratch in your workspace.",
                "Under Socket Mode, turn it on and create an app-level token with connections:write.",
                "Under OAuth and Permissions, add the bot scopes listed below and install the app.",
                "Under Event Subscriptions, turn events on and subscribe to app_mention, message.im and message.channels.",
                "Paste the bot token and the app-level token here. Invite the app to channels with /invite.",
            ]),
            capabilities: strings(&["post to slack", "answer slack messages", "team notifications"]),
            triggers: strings(&["message received", "mention"]),
            alternatives: strings(&["discord", "telegram"]),
            keywords: strings(&["slack", "team chat", "channel", "notify team", "workspace chat"]),
            verification: Verification::Documented,
            verification_note: None,
            docs_url: "https://docs.slack.dev/apis/events-api/using-socket-mode".into(),
            base_url: "https://slack.com/api".into(),
            verbs: vec![
                verb::<Send>(
                    "send",
                    "Post in Slack",
                    Effect::Send,
                    "Post a message in a channel or direct message, or reply in a thread.",
                )
                .recipient("to")
                .words("text"),
            ],
        })
    }
}

async fn slack(c: &Conn, method: &str, token: &str, body: Value) -> Result<Value> {
    let v = c.send(c.http().post(format!("{}/{method}", c.base())).bearer_auth(token).json(&body)).await?;
    // A malformed acknowledgement or an internal failure can follow a write.
    if method == "chat.postMessage"
        && v["ok"] != true
        && (v["ok"] != false
            || matches!(v["error"].as_str(), None | Some("" | "internal_error" | "fatal_error")))
    {
        return Err(uncertain_send());
    }
    slack_result(v).inspect_err(|e| {
        if e.code == Code::AuthRequired {
            crate::connection::mark_problem(&c.ctx, &c.row.id, &e.message, true);
        }
    })
}

fn slack_result(v: Value) -> Result<Value> {
    if v["ok"].as_bool() == Some(true) {
        return Ok(v);
    }
    let err = v["error"].as_str().unwrap_or("unknown_error");
    Err(match err {
        "invalid_auth" | "not_authed" | "token_revoked" | "token_expired" | "account_inactive" => {
            Error::new(Code::AuthRequired, "Slack no longer accepts this token.")
                .recovery("Repair the Slack connection with a new token.")
                .data(json!({ "connector": "slack" }))
        }
        "ratelimited" => {
            Error::new(Code::RateLimited, "Slack asked us to slow down.").data(json!({ "retry_after": 30 }))
        }
        "channel_not_found" | "not_in_channel" => {
            Error::new(Code::NotFound, "The Slack app is not in that channel.")
                .recovery("Invite it with /invite @yourapp.")
        }
        other => Error::new(Code::InvalidInput, format!("Slack refused: {other}.")),
    })
}

#[async_trait::async_trait]
impl Connector for Slack {
    fn manifest(&self) -> &Manifest {
        &self.0
    }
    async fn identify(&self, c: &Conn) -> Result<Identity> {
        let t = c.secret("token")?;
        let v = slack(c, "auth.test", t.expose(), json!({})).await?;
        slack::identity(&v)
    }
    async fn call(&self, c: &Conn, verb: &str, input: Value) -> Result<Value> {
        if verb != "send" {
            return Err(unknown_verb(&self.0.name, verb));
        }
        let s: Send = parse(input)?;
        let t = c.secret("token")?;
        // Threads are "channel:ts"; a bare id is a channel or user.
        let (channel, ts) = match s.thread.as_deref().and_then(|t| t.split_once(':')) {
            Some((ch, ts)) => (ch.to_string(), Some(ts.to_string())),
            None => (s.thread.clone().unwrap_or(s.to.clone()), None),
        };
        // The thread may narrow the reviewed destination, never replace it.
        // Inbox group replies already carry the full channel:ts as "to".
        if s.to != channel && s.thread.as_ref() != Some(&s.to) {
            return Err(Error::invalid(
                "The recipient or sending account changed. Check this conversation before sending.",
            ));
        }
        let v = slack(
            c,
            "chat.postMessage",
            t.expose(),
            json!({ "channel": channel, "text": s.text, "thread_ts": ts }),
        )
        .await?;
        slack::posted(&v, &channel, ts.as_deref())
    }
    /// Open a Socket Mode connection, collect events for a while, acknowledge each, close.
    async fn poll(&self, c: &Conn, _: Option<Value>) -> Result<Option<Batch>> {
        slack::poll(c).await
    }
}

// ---------- Discord ----------

pub struct Discord(Manifest);

impl Discord {
    pub fn new() -> Self {
        Discord(Manifest {
            id: "discord".into(),
            name: "Discord".into(),
            enables: "Review approved Discord mentions and direct messages, and post updates.".into(),
            category: "messaging".into(),
            sign_in: vec![key_sign_in(
                SignInKind::BotToken,
                "Bot token",
                vec![
                    Field::secret(
                        "token",
                        "Bot token",
                        "Discord Developer Portal, your application, Bot, Reset token.",
                    ),
                    Field::text(
                        "channels",
                        "Channels to watch",
                        "Channel ids separated by commas. Turn on Developer Mode in Discord to copy them.",
                    )
                    .optional(),
                ],
            )],
            scopes: vec![
                scope("bot", "Join your server as a bot."),
                scope("Send Messages, Read Message History", "Post and read in the channels you allow."),
            ],
            cost: "Free.".into(),
            setup: strings(&[
                "Open discord.com/developers/applications and create an application.",
                "Under Bot, reset the token and copy it.",
                "Under OAuth2, URL Generator, choose bot with Send Messages and Read Message History, open the link and add the bot to your server.",
                "Paste the token here, then open Discord access in the inbox to enable scoped listening.",
            ]),
            capabilities: strings(&["post to discord", "answer discord messages", "community chat"]),
            triggers: strings(&["message received"]),
            alternatives: strings(&["slack", "telegram"]),
            keywords: strings(&["discord", "community", "server", "channel", "chat"]),
            verification: Verification::Documented,
            verification_note: Some(
                "Scoped listening uses Discord's Gateway and does not need Message Content Intent.".into(),
            ),
            docs_url: "https://discord.com/developers/docs/resources/message".into(),
            base_url: "https://discord.com/api/v10".into(),
            verbs: vec![
                verb::<Send>(
                    "send",
                    "Post in Discord",
                    Effect::Send,
                    "Post a message in a channel, or reply to a message.",
                )
                .recipient("to")
                .words("text"),
            ],
        })
    }
}

fn bot(c: &Conn, r: reqwest::RequestBuilder) -> Result<reqwest::RequestBuilder> {
    Ok(r.header("authorization", format!("Bot {}", c.secret("token")?.expose())))
}

// A delayed 401 must reach the poller or sign-in check before it can expire a bot.
// Conn::send marks it immediately, before the caller checks the credential revision.
async fn discord_get(c: &Conn, request: reqwest::RequestBuilder) -> Result<Value> {
    let response = c
        .timed(bot(c, request)?)
        .send()
        .await
        .map_err(|e| crate::http::transport(c.service(), e.without_url()))?;
    crate::http::read(c.service(), &c.row.connector, response).await
}

#[async_trait::async_trait]
impl Connector for Discord {
    fn manifest(&self) -> &Manifest {
        &self.0
    }
    async fn identify(&self, c: &Conn) -> Result<Identity> {
        let v = discord_get(c, c.http().get(format!("{}/users/@me", c.base()))).await?;
        Ok(Identity {
            id: v["id"].as_str().unwrap_or_default().into(),
            name: v["username"].as_str().unwrap_or("Bot").into(),
            email: None,
            handle: v["id"].as_str().map(|i| format!("<@{i}>")),
        })
    }
    async fn call(&self, c: &Conn, verb: &str, input: Value) -> Result<Value> {
        if verb != "send" {
            return Err(unknown_verb(&self.0.name, verb));
        }
        let s: Send = parse(input)?;
        check_chat(&s.to, s.thread.as_deref())?;
        let channel = s.to;
        let mut body = json!({ "content": s.text, "allowed_mentions": { "parse": [] } });
        if let Some(k) = &s.key {
            // Discord drops a repeated nonce within a few minutes.
            use sha2::Digest;
            body["nonce"] = json!(hex::encode(&sha2::Sha256::digest(k.as_bytes())[..12]));
            body["enforce_nonce"] = json!(true);
        }
        let v = c
            .send(bot(c, c.http().post(format!("{}/channels/{channel}/messages", c.base())))?.json(&body))
            .await?;
        if v["channel_id"] != channel || !v["id"].as_str().is_some_and(discord::valid_id) {
            return Err(uncertain_send());
        }
        Ok(json!({ "id": v["id"], "thread": v["channel_id"] }))
    }
    async fn poll(&self, c: &Conn, cursor: Option<Value>) -> Result<Option<Batch>> {
        match c.row.config[discord::MODE].as_str() {
            Some("scoped") => return c.hub.discord.poll(c, cursor).await.map(Some),
            Some("off") => return Ok(None),
            _ => {}
        }
        let channels: Vec<_> = discord::channels(&c.row.config).collect();
        if channels.is_empty() {
            return Ok(None);
        }
        let me = c.row.account.as_ref().map(|a| a.id.clone()).unwrap_or_default();
        let mut cur = cursor.unwrap_or(json!({}));
        let mut items = vec![];
        for ch in channels {
            let after = cur[&ch].as_str().map(str::to_string);
            let mut q = vec![("limit", "100".to_string())];
            if let Some(a) = &after {
                q.push(("after", a.clone()));
            }
            let request = c.http().get(format!("{}/channels/{ch}/messages", c.base())).query(&q);
            let v = discord_get(c, request).await?;
            let Some(mut msgs) = v.as_array().cloned() else { continue };
            // An empty initial history is still a completed baseline. Otherwise
            // the first real post becomes the baseline and is never filed.
            if after.is_none() && msgs.is_empty() {
                cur[&ch] = json!("0");
                continue;
            }
            // Stale pages and messages from another channel cannot alter the cursor.
            let floor = after.as_deref().and_then(|id| id.parse::<u64>().ok()).unwrap_or(0);
            msgs.retain(|m| {
                m["channel_id"] == ch
                    && m["id"]
                        .as_str()
                        .filter(|id| discord::valid_id(id))
                        .and_then(|id| id.parse::<u64>().ok())
                        .is_some_and(|id| id > floor)
            });
            msgs.sort_by_key(|m| m["id"].as_str().and_then(|s| s.parse::<u64>().ok()).unwrap_or(0));
            if let Some(last) = msgs.last() {
                cur[&ch] = last["id"].clone();
            }
            // The first look only records where to start.
            if after.is_none() {
                continue;
            }
            for m in msgs {
                let author = &m["author"];
                if author["id"].as_str() == Some(&me) || author["bot"].as_bool() == Some(true) {
                    continue;
                }
                items.push(Inbound {
                    attachments: files::files(&m["attachments"], false).0,
                    external_id: m["id"].as_str().unwrap_or_default().into(),
                    thread: ch.clone(),
                    from: author["id"].as_str().unwrap_or_default().into(),
                    from_name: author["global_name"]
                        .as_str()
                        .or(author["username"].as_str())
                        .map(str::to_string),
                    text: m["content"].as_str().unwrap_or_default().into(),
                    sent_at: m["timestamp"].as_str().and_then(rfc3339).unwrap_or(0),
                    group: true,
                    mentioned: m["mentions"]
                        .as_array()
                        .is_some_and(|a| a.iter().any(|u| u["id"].as_str() == Some(&me))),
                    ..Default::default()
                });
            }
        }
        Ok(Some(Batch { items, cursor: Some(cur), more: false }))
    }
    async fn revoke(&self, c: &Conn) -> Result<()> {
        c.hub.discord.forget(&c.row.id);
        Ok(())
    }
}
