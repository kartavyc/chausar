//! What the hub needs from a provider beyond running turns: is it there, is it signed in, what to
//! do if not. Implementations report what they could prove and nothing more.

use crate::runtime::{Capabilities, Ended, ModelInfo, Runtime, TurnEvent, TurnRequest};
use async_trait::async_trait;
use chausar_kernel::{Error, Ms, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tokio::sync::{mpsc, watch};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Found {
    /// The provider accepted the key or account. That alone does not make it ready: only an answer
    /// does.
    Proven,
    /// Everything on this side looks right, but nothing has shown that it works.
    Unproven,
    NeedsSignIn,
    NotInstalled,
    Broken,
}

/// The next thing the owner has to do, in a form a screen can turn into a button.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Fix {
    pub kind: FixKind,
    /// Plain words, such as "Install Gemini CLI".
    pub label: String,
    /// To run in a terminal, when that is how it is done.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// For `allow_hosts`: what it asked for and did not get.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hosts: Vec<String>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FixKind {
    Install,
    /// `providers.sign_in`.
    SignIn,
    /// `providers.connect` with a key.
    EnterKey,
    /// `providers.test`.
    Test,
    /// `providers.test` with a model the owner picks.
    ChooseModel,
    /// Start a program, then check again.
    Start,
    /// Download a model first.
    AddModel,
    /// `providers.set_hosts` with these and those it had, if they are its own.
    AllowHosts,
    /// Nothing to set up; check again later.
    CheckAgain,
}
impl Fix {
    pub fn new(kind: FixKind, label: impl Into<String>) -> Self {
        Self { kind, label: label.into(), command: None, url: None, hosts: vec![] }
    }
    pub fn command(mut self, c: impl Into<String>) -> Self {
        self.command = Some(c.into());
        self
    }
    pub fn url(mut self, u: impl Into<String>) -> Self {
        self.url = Some(u.into());
        self
    }
}

/// How much of a plan is used, when the provider tells.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Limit {
    pub name: String,
    pub used_percent: f64,
    /// Only the account plan can report this. It neither lifts a spend limit
    /// nor grants unattended work permission to use paid capacity.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credits_available: Option<bool>,
    #[serde(default)]
    pub window_minutes: Option<u64>,
    #[serde(default)]
    pub resets_at: Option<Ms>,
}

#[derive(Debug, Clone)]
pub struct Health {
    pub found: Found,
    pub version: Option<String>,
    pub account: Option<String>,
    /// Plain words for the owner when it is not ready.
    pub reason: Option<String>,
    pub fix: Option<Fix>,
    pub models: Vec<ModelInfo>,
    pub capabilities: Option<Capabilities>,
    pub limits: Vec<Limit>,
    /// The expiry of the subscription sign-in itself, from non-secret local status.
    pub sign_in_expiry: Option<SignInExpiry>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SignInExpiry {
    pub signed_in_at: Ms,
    pub expires_at: Ms,
}

impl SignInExpiry {
    pub(crate) fn is_current(self, now: Ms) -> bool {
        self.signed_in_at > 0
            && self.signed_in_at <= now
            && self.expires_at > now
            && self.expires_at <= 253_402_300_799_999
    }
}

impl Health {
    pub fn new(found: Found) -> Self {
        Self {
            found,
            version: None,
            account: None,
            reason: None,
            fix: None,
            models: vec![],
            capabilities: None,
            limits: vec![],
            sign_in_expiry: None,
        }
    }
    pub fn because(mut self, reason: impl Into<String>, fix: Fix) -> Self {
        self.reason = Some(reason.into());
        self.fix = Some(fix);
        self
    }
    /// Something went wrong while looking.
    pub fn broken(e: &Error) -> Self {
        let mut h = Self::new(Found::Broken);
        h.reason = Some(e.message.clone());
        let label = match crate::fault::first_step(e) {
            Some(first) => format!("{first}, then check again"),
            None => e.recovery.clone().unwrap_or_else(|| "Check again in a moment.".into()),
        };
        h.fix = Some(Fix::new(FixKind::CheckAgain, label));
        h
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SignInWay {
    /// Finish in a browser on the computer that runs the engine.
    #[default]
    Browser,
    /// Type a short code on any device. Use this when the engine is on another machine.
    Code,
}

/// What happens next after asking to sign in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "step", rename_all = "snake_case")]
pub enum SignIn {
    /// Already signed in.
    Done,
    /// Open this address. Chausar notices when it is finished.
    OpenUrl { url: String },
    /// Open this address and type the code.
    Code { url: String, code: String },
    /// Paste a key from this page into `providers.connect`.
    Key { url: String },
    /// Run this in a terminal, follow it, then check again.
    Command { command: String, note: String },
}

#[async_trait]
pub trait Backend: Runtime {
    /// Bind account preferences to the workspace already checked by the provider hub.
    fn in_workspace(&self, _workspace: &str) -> Option<std::sync::Arc<dyn Backend>> {
        None
    }
    /// Only the official adapters whose allowance headers we understand.
    fn quota_service(&self) -> Option<crate::models::Kind> {
        None
    }
    /// Recent local evidence for shared backup selection. Never start work or fetch limits here.
    fn fallback_quota(&self, _workspace: &str, _model: &str) -> Option<(crate::models::Kind, u16)> {
        None
    }
    /// The installed Codex runtime, if this backend owns it.
    fn codex(&self) -> Option<&crate::codex::Codex> {
        None
    }
    /// The built-in OpenCode runtime, when this host can manage its executable.
    fn opencode(&self) -> Option<&crate::acp::Acp> {
        None
    }
    /// Restore the model list learned from a connected program, before passive health checks.
    /// This supplies no new evidence about sign-in, model access or workspace permission.
    fn restore_catalog(&self, _models: Vec<ModelInfo>) {}
    async fn check(&self) -> Health;
    /// Only a reviewed connection may start an empty session to list models.
    /// Keep that authority on this call, out of pending and background checks.
    async fn connection_catalog(&self) -> Health {
        self.check().await
    }
    /// Inspect a supported program's installation using paths already known to the engine.
    /// This must not start processes, load a shell profile, use credentials or contact a service.
    fn program_presence(&self) -> Option<Health> {
        None
    }
    /// Whether it is there at all, without starting it. Used for providers the owner has not chosen:
    /// nobody's program should run because Chausar was curious.
    async fn glance(&self) -> Health {
        self.check().await
    }
    /// Only opt in if requests can run without local sessions, logs of the
    /// exchange, or tools outside the ones supplied by the caller.
    async fn temporary_answer(
        &self,
        _req: TurnRequest,
        _events: mpsc::Sender<TurnEvent>,
    ) -> Option<Result<Ended>> {
        None
    }
    /// A turn for `providers.test`: never repeated by itself, because each attempt may cost something.
    async fn answer_once(&self, req: TurnRequest, events: mpsc::Sender<TurnEvent>) -> Result<Ended> {
        self.turn(req, events).await
    }
    async fn sign_in(&self, way: SignInWay) -> Result<SignIn>;
    async fn cancel_sign_in(&self) {}
    /// The owner is done with the steps of a `SignIn::Command`.
    async fn signed_in(&self) -> Result<()> {
        Ok(())
    }
    /// What Chausar cannot control about it, for its card. One that has this needs the owner's word
    /// before it works for a business.
    fn caution(&self) -> Option<String> {
        None
    }
    /// What connecting does outside Chausar. The owner has to agree first, and until then nothing of
    /// it is started.
    fn before(&self) -> Option<String> {
        None
    }
    /// Delete what was kept for it here, its sign-in included.
    async fn clear(&self) {}
    /// Ticks when the provider says its account changed, so the hub can look again.
    fn changed(&self) -> Option<watch::Receiver<u64>> {
        None
    }
    /// Stop long-lived programs.
    async fn stop(&self) {}
}
