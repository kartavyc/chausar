//! The connector contract and the context an adapter works in.

use crate::connection::{self, Connection};
use crate::hub::Hub;
use crate::manifest::Manifest;
use chausar_kernel::{Code, Ctx, Error, Result, Secret};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::Arc;

/// Who a connection is signed in as.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Identity {
    /// The provider's id for the account, bot or workspace.
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handle: Option<String>,
}

/// Something that arrived from outside, before it is filed in the inbox.
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct Inbound {
    /// The provider's id for this message, unique within the connector.
    pub external_id: String,
    /// Conversation or thread on the provider's side.
    pub thread: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subject: Option<String>,
    /// Address, phone number, user id or chat id of the sender.
    pub from: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_name: Option<String>,
    pub text: String,
    /// When the sender sent it, by the provider's clock.
    pub sent_at: i64,
    #[serde(default)]
    pub attachments: Vec<Attachment>,
    /// Group chat or channel rather than a direct conversation.
    #[serde(default)]
    pub group: bool,
    /// Our bot or account is mentioned by name.
    #[serde(default)]
    pub mentioned: bool,
    /// Sent by us (seen again through sync); used to mark delivery, never filed as received.
    #[serde(default)]
    pub ours: bool,
    /// Delivery news about something we sent: `delivered`, `read`, `failed`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    /// Provider headers that matter for threading and automatic replies.
    #[serde(default)]
    pub meta: Value,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct Attachment {
    pub name: String,
    pub mime: String,
    pub size: u64,
    /// Provider reference to fetch it later.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference: Option<String>,
}

/// What one poll found, and where the next one starts.
#[derive(Debug, Default)]
pub struct Batch {
    pub items: Vec<Inbound>,
    pub cursor: Option<Value>,
    /// More is waiting; poll again at once.
    pub more: bool,
}

/// One provider folder eligible for new-mail checks.
#[derive(Debug, Serialize, JsonSchema)]
pub(crate) struct MailFolder {
    pub id: String,
    pub name: String,
    pub path: Vec<String>,
}

#[async_trait::async_trait]
pub trait Connector: Send + Sync {
    fn manifest(&self) -> &Manifest;
    /// Check the credentials and say who they belong to. Used after sign-in and for health.
    async fn identify(&self, c: &Conn) -> Result<Identity>;
    /// Validate a reviewed key before it replaces any saved studio token.
    /// Only built-in studio connectors with a fixed destination opt in.
    async fn check_studio_key(&self, _key: &Secret) -> Result<(), Code> {
        Err(Code::Denied)
    }
    /// Run one verb. Verbs whose effect leaves Chausar are wrapped in a receipt by the caller.
    async fn call(&self, c: &Conn, verb: &str, input: Value) -> Result<Value>;
    /// Fetch what arrived since `cursor`. Connectors without incoming messages return nothing.
    async fn poll(&self, _c: &Conn, _cursor: Option<Value>) -> Result<Option<Batch>> {
        Ok(None)
    }
    /// Revoke the grant at the provider, where it has an endpoint for that.
    async fn revoke(&self, _c: &Conn) -> Result<()> {
        Ok(())
    }
}

pub fn unknown_verb(connector: &str, verb: &str) -> Error {
    Error::new(Code::NotFound, format!("{connector} has no action called \"{verb}\"."))
}

/// Everything an adapter needs for one connection.
#[derive(Clone)]
pub struct Conn {
    pub ctx: Ctx,
    pub row: Connection,
    pub hub: Arc<Hub>,
    pub manifest: Arc<Manifest>,
}
impl Conn {
    pub fn http(&self) -> &reqwest::Client {
        &self.hub.http
    }
    /// The API base, without a trailing slash.
    pub fn base(&self) -> String {
        self.config_str("base_url")
            .or_else(|| self.hub.base_override(&self.row.connector))
            .unwrap_or_else(|| self.manifest.base_url.clone())
            .trim_end_matches('/')
            .to_string()
    }
    /// Per-connection request time limit (`timeout_seconds`), for slow services and tests.
    pub fn timed(&self, req: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        match self.row.config.get("timeout_seconds").and_then(Value::as_u64) {
            Some(s) => req.timeout(std::time::Duration::from_secs(s.max(1))),
            None => req,
        }
    }
    pub fn config_str(&self, key: &str) -> Option<String> {
        self.row.config.get(key).and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_string)
    }
    pub fn service(&self) -> &str {
        &self.manifest.name
    }
    /// A stored credential field, such as `api_key` or `bot_token`.
    pub fn secret(&self, field: &str) -> Result<Secret> {
        self.ctx.k.vault().get(&connection::secret_name(&self.row.id, field))?.ok_or_else(|| {
            Error::new(Code::AuthRequired, format!("{} is missing a credential.", self.service()))
                .recovery("Open Connections and repair this connection.")
                .data(serde_json::json!({ "connector": self.row.connector }))
        })
    }
    /// Limits for addresses that came from outside: public places only, unless the owner allowed
    /// a host on their own network (`connect.private_hosts`).
    pub fn guard(&self) -> chausar_net::Guard {
        let allowed_hosts = self
            .ctx
            .read(|c| chausar_kernel::base::setting(c, "connect.private_hosts"))
            .ok()
            .flatten()
            .and_then(|v| serde_json::from_value(v).ok())
            .unwrap_or_default();
        chausar_net::Guard {
            allowed_hosts,
            allow_private: self.hub.allow_private.load(std::sync::atomic::Ordering::Relaxed),
        }
    }
    /// Signed in through OAuth (browser or device code), so a refused token is refreshed once
    /// before the connection is marked as needing sign-in.
    fn refreshable(&self) -> bool {
        matches!(
            self.row.method,
            crate::manifest::SignInKind::Oauth | crate::manifest::SignInKind::DeviceCode
        )
    }
    /// An access token, refreshed first if it has expired.
    pub async fn bearer(&self) -> Result<Secret> {
        crate::oauth::access_token(self, false).await
    }
    /// Send, reading JSON, with one refresh-and-retry when an OAuth token was rejected.
    pub async fn bearer_json(&self, build: impl Fn(&Secret) -> reqwest::RequestBuilder) -> Result<Value> {
        let token = self.bearer().await?;
        match self.send(build(&token)).await {
            Err(e) if e.code == Code::AuthRequired && self.refreshable() => {
                let fresh = crate::oauth::access_token(self, true).await?;
                self.send(build(&fresh)).await
            }
            other => other,
        }
    }
    /// Send and read JSON, mapping failures to plain errors.
    pub async fn send(&self, req: reqwest::RequestBuilder) -> Result<Value> {
        let svc = self.manifest.name.clone();
        let r = self.timed(req).send().await.map_err(|e| crate::http::transport(&svc, e.without_url()))?;
        let out = crate::http::read(&svc, &self.row.connector, r).await;
        if let Err(e) = &out
            && e.code == Code::AuthRequired
            && !self.refreshable()
        {
            connection::mark_problem(&self.ctx, &self.row.id, &e.message, true);
        }
        out
    }
}

/// Input field helpers for adapters.
pub fn field<'a>(v: &'a Value, name: &str) -> Result<&'a str> {
    v.get(name).and_then(Value::as_str).filter(|s| !s.trim().is_empty()).ok_or_else(|| {
        Error::invalid(format!("Say what {name} should be.")).data(serde_json::json!({"field": name}))
    })
}
pub fn opt<'a>(v: &'a Value, name: &str) -> Option<&'a str> {
    v.get(name).and_then(Value::as_str).filter(|s| !s.trim().is_empty())
}
pub fn parse<T: serde::de::DeserializeOwned>(v: Value) -> Result<T> {
    chausar_kernel::op::parse(v)
}
