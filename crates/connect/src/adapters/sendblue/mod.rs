//! Dedicated, inbound-first Sendblue lines. Only Inbox may send, so a connector
//! tool cannot bypass review, outreach, the outbox reservation or its receipt.
mod webhook;
pub(crate) use webhook::routes;

use super::*;
use crate::connection::{self, Connection, ConnectionState, secret_name};
use chausar_kernel::{Actor, Ctx, Dispatch, Tx};
use std::sync::LazyLock;

pub(crate) const ID: &str = "sendblue";
const API: &str = "https://api.sendblue.co";
const KEY: &str = "api_key_id";
const SECRET: &str = "api_secret";
const HOOK: &str = "signing_secret";

pub struct Sendblue(Manifest);

impl Sendblue {
    pub fn new() -> Self {
        Self(Manifest {
            id: ID.into(),
            name: "Sendblue".into(),
            enables: "Receive direct messages on a dedicated Sendblue number and reply by text from Inbox."
                .into(),
            category: "messaging".into(),
            sign_in: vec![key_sign_in(
                SignInKind::ApiKey,
                "Sendblue",
                vec![
                    Field::text("line", "Sendblue number", "Include + and the country code, without spaces."),
                    Field::secret(KEY, "API key ID", "Copy the key ID from Sendblue."),
                    Field::secret(SECRET, "API secret", "Copy the API secret from Sendblue."),
                    Field::secret(HOOK, "Webhook secret", "Use a different secret for each receive webhook."),
                ],
            )],
            scopes: vec![],
            cost: "Your Sendblue plan and carrier charges apply.".into(),
            setup: strings(&[
                "Set up a dedicated line in Sendblue. The service may use iMessage, SMS or RCS.",
                "Save the credentials here, then add the HTTPS callback and matching secret to the receive webhook in Sendblue.",
                "Wait for the person to write first. After 140 unanswered messages, wait for another reply.",
            ]),
            capabilities: strings(&["Receive direct text", "Review and send a direct text reply"]),
            triggers: strings(&["message received"]),
            alternatives: vec![],
            keywords: strings(&["sendblue", "imessage", "sms", "rcs"]),
            verification: Verification::Unverified,
            verification_note: Some(
                "Setup checks the saved fields only. Sendblue checks the API credentials on the first send."
                    .into(),
            ),
            docs_url: "https://docs.sendblue.com/api/resources/messages/methods/send/".into(),
            base_url: API.into(),
            verbs: vec![],
        })
    }
}

fn number(s: &str) -> bool {
    s.strip_prefix('+').is_some_and(|n| {
        (8..=15).contains(&n.len()) && !n.starts_with('0') && n.bytes().all(|b| b.is_ascii_digit())
    })
}

pub(crate) fn auth() -> Error {
    Error::new(Code::AuthRequired, "Check the original Sendblue number and credentials in Connections.")
}

pub(crate) fn line(row: &Connection) -> Result<&str> {
    let line = row.config["line"].as_str().filter(|s| number(s)).ok_or_else(auth)?;
    if row.connector != ID
        || row.account.as_ref().is_none_or(|a| a.id != line)
        || row.state != ConnectionState::Ready
        || !connection::free(row)
    {
        return Err(auth());
    }
    Ok(line)
}

#[async_trait::async_trait]
impl Connector for Sendblue {
    fn manifest(&self) -> &Manifest {
        &self.0
    }

    async fn identify(&self, c: &Conn) -> Result<Identity> {
        if c.ctx.actor != Actor::Owner {
            return Err(owner_required());
        }
        let line = c.config_str("line").filter(|s| number(s)).ok_or_else(auth)?;
        if c.row.account.as_ref().is_some_and(|a| a.id != line) {
            return Err(auth());
        }
        for field in [KEY, SECRET, HOOK] {
            let value = c.secret(field)?;
            if value.expose().is_empty() || !value.expose().bytes().all(|b| b.is_ascii_graphic()) {
                return Err(auth());
            }
        }
        Ok(Identity { id: line.clone(), name: "Sendblue".into(), handle: Some(line), email: None })
    }

    async fn call(&self, _: &Conn, verb: &str, _: Value) -> Result<Value> {
        Err(unknown_verb(&self.0.name, verb))
    }
}

pub(crate) fn owner_required() -> Error {
    Error::new(Code::Denied, "Only the owner can set up or reply through Sendblue.")
}

static HTTP: LazyLock<reqwest::Client> = LazyLock::new(|| {
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        .timeout(std::time::Duration::from_secs(60))
        .build()
        .expect("Sendblue HTTP client")
});

/// Prepare from this transaction's credentials only. No stored base URL,
/// redirect, automatic retry or provider response body in a receipt.
pub(crate) fn prepare(
    ctx: &Ctx,
    tx: &Tx,
    row: &Connection,
    to: &str,
    text: &str,
) -> Result<reqwest::RequestBuilder> {
    let line = line(row)?;
    let base = ctx.k.ext::<crate::hub::Hub>().and_then(|h| h.base_override(ID)).unwrap_or_else(|| API.into());
    let url = url::Url::parse(&base).map_err(|_| auth())?;
    if base != API && !chausar_net::secret::this_computer(&url) {
        return Err(auth());
    }
    chausar_net::secret::may_carry(&url)?;
    let secret = |name| ctx.k.vault().get_in(tx, &secret_name(&row.id, name))?.ok_or_else(auth);
    Ok(HTTP
        .post(format!("{base}/api/send-message"))
        .header("sb-api-key-id", secret(KEY)?.expose())
        .header("sb-api-secret-key", secret(SECRET)?.expose())
        .json(&json!({"from_number":line, "number":to, "content":text})))
}

pub(crate) async fn post(request: reqwest::RequestBuilder, line: &str, to: &str) -> Dispatch {
    let unknown = || Dispatch::Unknown("Check this message in Sendblue before trying again.".into());
    let response = match request.send().await {
        Ok(r) => r,
        Err(e) if e.is_connect() || e.is_builder() => {
            return Dispatch::Rejected(crate::http::transport("Sendblue", e.without_url()));
        }
        Err(_) => return unknown(),
    };
    let code = response.status();
    if code.is_client_error() && code.as_u16() != 408 {
        return Dispatch::Rejected(crate::http::status("Sendblue", ID, code.as_u16(), "", None));
    }
    if !code.is_success() {
        return unknown();
    }
    let Ok(v) = response.json::<Value>().await else { return unknown() };
    let Some(id) = v["message_handle"].as_str().filter(|s| !s.trim().is_empty()) else { return unknown() };
    if !matches!(v["status"].as_str(), Some("QUEUED" | "SENT" | "DELIVERED" | "READ"))
        || v.get("is_outbound").is_some_and(|v| v.as_bool() != Some(true))
        || v.get("from_number").is_some_and(|v| v != line)
        || v.get("sendblue_number").is_some_and(|v| v != line)
        || v.get("to_number").is_some_and(|v| v != to)
    {
        return unknown();
    }
    Dispatch::Confirmed(json!({"id":id}))
}
