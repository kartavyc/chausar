//! Feishu and Lark custom-app bots. The only send path is the owner review in Inbox.
mod webhook;

use super::*;
use crate::connection::{Connection, ConnectionState, secret_name};
use chausar_kernel::{
    Actor, Ctx, Secret, external::Dispatch, kernel::OwnerDevices, rusqlite::Connection as Db,
};
use std::collections::BTreeMap;

pub(crate) use webhook::routes;
pub(crate) const ID: &str = "lark";
const FEISHU: &str = "https://open.feishu.cn";
const LARK: &str = "https://open.larksuite.com";
const APP_SECRET: &str = "app_secret";
const VERIFY: &str = "verification_token";
const MAX_TEXT: usize = 4000;

pub struct Lark(Manifest);

impl Lark {
    pub fn new() -> Self {
        Self(Manifest {
            id: ID.into(),
            name: "Feishu / Lark".into(),
            enables:
                "Receive direct text from one Feishu or Lark account and review each bot reply in Inbox."
                    .into(),
            category: "messaging".into(),
            sign_in: vec![key_sign_in(
                SignInKind::BotToken,
                "Feishu or Lark custom app",
                vec![
                    Field::text(
                        "region",
                        "Service",
                        "Enter feishu for China or lark for the international service.",
                    ),
                    Field::text(
                        "app_id",
                        "App ID",
                        "Copy the App ID from the custom app's credentials page.",
                    ),
                    Field::secret(APP_SECRET, "App secret", "Copy the app secret from the same page."),
                    Field::secret(
                        VERIFY,
                        "Verification token",
                        "Copy the verification token from the app's event settings.",
                    ),
                    Field::text(
                        "peer_open_id",
                        "Your app-scoped Open ID",
                        "Use your own ou_ ID for this app. Ask your workspace admin if you need help finding it.",
                    ),
                ],
            )],
            scopes: vec![scope("im:message", "Receive direct text and send replies as the bot.")],
            cost: "Uses your Feishu or Lark account.".into(),
            setup: strings(&[
                "Create a custom app for your organization in the Feishu or Lark developer console and enable its bot.",
                "Grant messaging permission to the bot.",
                "Under event delivery, select a webhook and leave the Encrypt Key empty. Keep the verification token private.",
                "After connecting here, paste the callback URL into the app's event settings. Add im.message.receive_v1, publish the app for your account only, and send the bot a direct text.",
                "To revoke access at the service, disable the bot or rotate its app secret and verification token in the developer console.",
            ]),
            capabilities: strings(&["Receive direct text", "Review and send a direct text reply"]),
            triggers: strings(&["message received"]),
            alternatives: strings(&[]),
            keywords: strings(&["feishu", "lark", "direct chat"]),
            verification: Verification::Documented,
            verification_note: None,
            docs_url: "https://open.larksuite.com/document/".into(),
            base_url: LARK.into(),
            verbs: vec![],
        })
    }
}

pub(crate) fn owner(ctx: &Ctx) -> Result<()> {
    if !matches!(ctx.actor, Actor::Owner) {
        return Err(owner_required());
    }
    Ok(())
}

fn owner_required() -> Error {
    Error::new(Code::Denied, "Only the owner can connect or reply on Feishu or Lark.")
}

pub(crate) fn owner_grant(ctx: &Ctx, db: &Db) -> Result<Option<String>> {
    owner(ctx)?;
    if !ctx.is_paired() {
        return Ok(None);
    }
    // An in-flight call may still carry Actor::Owner after the device loses its role.
    let id = ctx.authenticated_device().ok_or_else(owner_required)?;
    let owners = ctx.k.ext::<OwnerDevices>().ok_or_else(owner_required)?;
    Ok(Some((owners.0)(db, id)?.ok_or_else(owner_required)?.grant))
}

pub(crate) fn sign_in_context(ctx: &Ctx, ws: &str) -> Result<Ctx> {
    use crate::mcp::restrictions::require_personal;

    let grant = ctx.read(|db| {
        require_personal(db, ws)?;
        owner_grant(ctx, db)
    })?;
    let ws = ws.to_owned();
    let owner = ctx.clone();
    // Check again in the write that stores credentials or records the provider's answer.
    Ok(ctx.clone().with_write_check(move |db| {
        require_personal(db, &ws)?;
        if owner_grant(&owner, db)? != grant {
            return Err(owner_required());
        }
        Ok(())
    }))
}

pub(crate) fn review_only() -> Error {
    Error::invalid("Review and send a direct Feishu or Lark reply from Inbox.")
}

pub(crate) fn unavailable() -> Error {
    Error::new(Code::AuthRequired, "Feishu or Lark could not verify this bot connection.")
        .recovery("Check the app's credentials and permissions, then repair the connection.")
}

pub(crate) fn valid_id(s: &str, prefix: &str) -> bool {
    s.strip_prefix(prefix).is_some_and(|rest| {
        !rest.is_empty() && rest.len() <= 120 && rest.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
    })
}

pub(crate) fn valid_text(text: &str) -> bool {
    !text.trim().is_empty() && !text.contains('\0') && text.chars().count() <= MAX_TEXT
}

fn setting<'a>(row: &'a Connection, name: &str) -> &'a str {
    row.config[name].as_str().unwrap_or_default()
}

pub(crate) fn app(row: &Connection) -> &str {
    setting(row, "app_id")
}

pub(crate) fn peer(row: &Connection) -> &str {
    setting(row, "peer_open_id")
}

fn region(row: &Connection) -> &str {
    setting(row, "region")
}

fn bot(row: &Connection) -> Option<&str> {
    let (app, id) = row.account.as_ref()?.id.rsplit_once(':')?;
    let (domain, app_id) = app.split_once(':')?;
    (domain == region(row) && app_id == self::app(row) && valid_id(id, "ou_")).then_some(id)
}

pub(crate) fn active(row: &Connection) -> bool {
    row.connector == ID
        && row.state == ConnectionState::Ready
        && crate::connection::free(row)
        && bot(row).is_some_and(|bot| bot != peer(row))
        && valid_id(peer(row), "ou_")
}

pub(crate) fn check_form(row: &Connection, values: &BTreeMap<String, String>) -> Result<()> {
    let value = |key| values.get(key).map_or_else(|| setting(row, key), |v| v.trim());
    if !matches!(value("region"), "feishu" | "lark")
        || !valid_id(value("app_id"), "cli_")
        || !valid_id(value("peer_open_id"), "ou_")
        || [APP_SECRET, VERIFY].iter().any(|key| {
            let value = value(key);
            value.is_empty() || value.len() > 512 || !value.bytes().all(|b| b.is_ascii_graphic())
        })
    {
        return Err(Error::invalid("Check the service, App ID, Open ID and credentials for this bot."));
    }
    if row.account.is_some()
        && ["region", "app_id", "peer_open_id"].iter().any(|&key| setting(row, key) != value(key))
    {
        return Err(Error::invalid(
            "Disconnect this bot before changing its service, app or personal account.",
        ));
    }
    Ok(())
}

fn credential(ctx: &Ctx, db: &Db, id: &str, field: &str) -> Result<(Secret, String)> {
    ctx.k.vault().versioned_in(db, &secret_name(id, field))?.ok_or_else(unavailable)
}

pub(crate) fn review_key(ctx: &Ctx, db: &Db, id: &str) -> Result<(Secret, [String; 2])> {
    let (secret, revision) = credential(ctx, db, id, APP_SECRET)?;
    let (_, callback_revision) = credential(ctx, db, id, VERIFY)?;
    Ok((secret, [revision, callback_revision]))
}

fn base(c: &Conn) -> Result<String> {
    let base = match region(&c.row) {
        "feishu" => FEISHU,
        "lark" => LARK,
        _ => return Err(unavailable()),
    };
    // Tests use a process-local loopback fixture, never a stored API address.
    let chosen = c.hub.base_override(ID).unwrap_or_else(|| base.into());
    let url = url::Url::parse(&chosen).map_err(|_| unavailable())?;
    if chosen != base && !chausar_net::secret::this_computer(&url) {
        return Err(unavailable());
    }
    chausar_net::secret::may_carry(&url)?;
    Ok(chosen.trim_end_matches('/').into())
}

async fn request(req: reqwest::RequestBuilder, authenticating: bool) -> Result<Value> {
    let failed = || Error::unavailable("Feishu or Lark did not confirm the request.");
    let r = req.send().await.map_err(|e| crate::http::transport("Feishu / Lark", e.without_url()))?;
    let status = r.status();
    if matches!(status.as_u16(), 401 | 403) {
        return Err(unavailable());
    }
    if status.as_u16() == 429 {
        return Err(crate::http::status("Feishu / Lark", ID, 429, "", None));
    }
    if status.is_server_error() || status.is_redirection() {
        return Err(failed());
    }
    let v: Value = r.json().await.map_err(|_| failed())?;
    match v["code"].as_i64() {
        Some(0) if status.is_success() => Ok(v),
        Some(code) if code != 0 => {
            if authenticating || matches!(code, 99991661..=99991664 | 99991668) {
                return Err(unavailable());
            }
            Err(Error::invalid("Feishu or Lark refused this reply. Check the bot's messaging permission."))
        }
        _ => Err(failed()),
    }
}

async fn tenant_token(c: &Conn) -> Result<Secret> {
    let base = base(c)?;
    let secret = c.secret(APP_SECRET)?;
    let v = request(
        c.http()
            .post(format!("{base}/open-apis/auth/v3/tenant_access_token/internal"))
            .json(&json!({"app_id": app(&c.row), "app_secret": secret.expose()})),
        true,
    )
    .await?;
    let token = v["tenant_access_token"].as_str().filter(|s| !s.is_empty()).ok_or_else(unavailable)?;
    Ok(Secret::new(token))
}

async fn bot_info(c: &Conn, token: &Secret) -> Result<Identity> {
    let base = base(c)?;
    let v = request(c.http().get(format!("{base}/open-apis/bot/v3/info")).bearer_auth(token.expose()), true)
        .await?;
    let open_id = v["bot"]["open_id"].as_str().filter(|id| valid_id(id, "ou_")).ok_or_else(unavailable)?;
    if open_id == peer(&c.row) {
        return Err(Error::invalid("Use your personal Open ID instead of the bot's Open ID."));
    }
    let name = v["bot"]["app_name"].as_str().filter(|s| !s.trim().is_empty()).unwrap_or("Feishu / Lark");
    Ok(Identity {
        id: format!("{}:{}:{open_id}", region(&c.row), app(&c.row)),
        name: name.chars().take(160).collect(),
        ..Identity::default()
    })
}

pub(crate) async fn checked_token(c: &Conn) -> Result<Secret> {
    let token = tenant_token(c).await?;
    let who = bot_info(c, &token).await?;
    if c.row.account.as_ref().is_none_or(|account| account.id != who.id) {
        return Err(unavailable());
    }
    Ok(token)
}

pub(crate) async fn send(c: &Conn, token: &Secret, to: &str, chat: &str, text: &str, uuid: &str) -> Dispatch {
    if peer(&c.row) != to {
        return Dispatch::Rejected(review_only());
    }
    let base = match base(c) {
        Ok(base) => base,
        Err(e) => return Dispatch::Rejected(e),
    };
    // An Open ID can only address a user. The reply's chat must match the authenticated DM.
    let result = request(
        c.http().post(format!("{base}/open-apis/im/v1/messages"))
            .query(&[("receive_id_type", "open_id")])
            .bearer_auth(token.expose())
            .json(&json!({"receive_id": to, "msg_type": "text", "content": json!({"text": text}).to_string(), "uuid": uuid})),
        false,
    ).await;
    match result {
        Ok(v)
            if v["data"]["chat_id"] == chat
                && v["data"]["message_id"].as_str().is_some_and(|id| valid_id(id, "om_")) =>
        {
            Dispatch::Confirmed(json!({"id": v["data"]["message_id"]}))
        }
        Err(e) if !crate::http::maybe_happened(&e) => Dispatch::Rejected(e),
        _ => {
            Dispatch::Unknown("Check the status through the connected service. Do not send it again.".into())
        }
    }
}

#[async_trait::async_trait]
impl Connector for Lark {
    fn manifest(&self) -> &Manifest {
        &self.0
    }

    async fn identify(&self, c: &Conn) -> Result<Identity> {
        let token = tenant_token(c).await?;
        bot_info(c, &token).await
    }

    async fn call(&self, _: &Conn, verb: &str, _: Value) -> Result<Value> {
        Err(unknown_verb(&self.0.name, verb))
    }
}
