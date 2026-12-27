//! What a connector is, in words an owner can judge before connecting it.

use chausar_kernel::Effect;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// How the owner signs in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SignInKind {
    /// Works without an account.
    None,
    /// OAuth 2.0 in the browser, with PKCE and a loopback redirect to this computer.
    Oauth,
    /// A code shown here, typed on the provider's site (OAuth device flow).
    DeviceCode,
    /// A key copied from the provider's settings.
    ApiKey,
    /// A bot token from the provider's bot settings.
    BotToken,
    /// A server address, user name and password (mail servers).
    Password,
}

/// One field in a sign-in form.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Field {
    pub name: String,
    pub label: String,
    /// Stored in the vault, never shown again.
    pub secret: bool,
    pub required: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub help: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<String>,
}
impl Field {
    pub fn secret(name: &str, label: &str, help: &str) -> Self {
        Field {
            name: name.into(),
            label: label.into(),
            secret: true,
            required: true,
            help: Some(help.into()),
            default: None,
        }
    }
    pub fn text(name: &str, label: &str, help: &str) -> Self {
        Field {
            name: name.into(),
            label: label.into(),
            secret: false,
            required: true,
            help: Some(help.into()),
            default: None,
        }
    }
    pub fn optional(mut self) -> Self {
        self.required = false;
        self
    }
    pub fn default(mut self, v: &str) -> Self {
        self.default = Some(v.into());
        self.required = false;
        self
    }
}

/// Where an OAuth provider lives. Every URL can be overridden per connection (`config.oauth`),
/// which is how tests point at fixture servers and how self-hosted services are reached.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct OauthSpec {
    pub authorize_url: String,
    pub token_url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_url: Option<String>,
    pub scopes: Vec<String>,
    /// Extra query parameters for the authorize URL (`access_type=offline`, `prompt=consent`).
    #[serde(default)]
    pub extra: Vec<(String, String)>,
    /// The owner registers their own OAuth client and pastes its id (and secret, if the
    /// provider issues one for desktop clients).
    pub owner_client: bool,
}

/// One way of signing in. A connector may offer several (GitHub: device code or a token).
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SignIn {
    pub kind: SignInKind,
    pub title: String,
    /// Fields the owner fills in before (OAuth client) or instead of (keys) a browser step.
    pub fields: Vec<Field>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oauth: Option<OauthSpec>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ScopeNote {
    pub scope: String,
    pub why: String,
}

/// How sure we are that this connector works against the real service.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Verification {
    /// Request and response shapes follow the provider's published reference and are exercised
    /// against wire-format fixtures. Not yet run against the live service from this build.
    Documented,
    /// Parts of the API (named in `verification_note`) could not be confirmed from official docs.
    Unverified,
    /// Written from the provider's reference but not yet exercised against any fixture. Never shown
    /// as checked.
    Untested,
}

/// A tool the connector adds once connected: `<connector>.<verb>`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Verb {
    pub name: String,
    pub title: String,
    pub description: String,
    pub effect: Effect,
    pub input_schema: Value,
    /// Input fields that name the recipient, amount and object for policy.
    #[serde(default)]
    pub facts: FactFields,
    #[serde(default = "two_minutes")]
    pub timeout_secs: u64,
    /// What one call costs at most, when the service charges per call. Such verbs are spending.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub price: Option<chausar_kernel::Money>,
}
fn two_minutes() -> u64 {
    120
}
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct FactFields {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recipient: Option<String>,
    /// Field holding a `Money` value.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub amount: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub object_id: Option<String>,
    /// Field holding the web address (or addresses) the call opens: judged for data leaving
    /// inside it (`chausar_net::seen`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub address: Option<String>,
    /// Fields holding the words that leave, and the subject, named so the question can say them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub words: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subject: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Manifest {
    /// Short stable id, also the tool prefix: `gmail`, `telegram`.
    pub id: String,
    pub name: String,
    /// What it lets Chausar do, in one or two plain sentences.
    pub enables: String,
    pub category: String,
    pub sign_in: Vec<SignIn>,
    pub scopes: Vec<ScopeNote>,
    /// What it costs, from the provider's published prices; `Free` when it is.
    pub cost: String,
    /// What the owner does, in order. Mentions anything that needs their own account or app.
    pub setup: Vec<String>,
    /// Things it can do, as short phrases (used to match a need).
    pub capabilities: Vec<String>,
    /// Things it can notice and report as events.
    pub triggers: Vec<String>,
    /// Other connectors that meet similar needs.
    pub alternatives: Vec<String>,
    /// Words people use when they need this.
    pub keywords: Vec<String>,
    pub verification: Verification,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verification_note: Option<String>,
    pub docs_url: String,
    /// Default address of the service's API; overridable per connection with `config.base_url`.
    pub base_url: String,
    pub verbs: Vec<Verb>,
}

impl Manifest {
    pub fn needs_account(&self) -> bool {
        !self.sign_in.iter().any(|s| s.kind == SignInKind::None)
    }
}

/// Small builder so adapter files read as a description of the service.
pub fn verb<I: JsonSchema>(name: &str, title: &str, effect: Effect, description: &str) -> Verb {
    Verb {
        name: name.into(),
        title: title.into(),
        description: description.into(),
        effect,
        input_schema: serde_json::to_value(schemars::schema_for!(I)).unwrap_or(Value::Null),
        facts: FactFields::default(),
        timeout_secs: 120,
        price: None,
    }
}
impl Verb {
    /// The field holding the words that leave.
    pub fn words(mut self, field: &str) -> Self {
        self.facts.words = Some(field.into());
        self
    }
    /// The field holding the subject.
    pub fn subject(mut self, field: &str) -> Self {
        self.facts.subject = Some(field.into());
        self
    }
    pub fn recipient(mut self, field: &str) -> Self {
        self.facts.recipient = Some(field.into());
        self
    }
    /// Charged per call: the verb becomes spending, with this as its amount.
    pub fn priced(mut self, minor: i64, currency: &str) -> Self {
        self.effect = self.effect.max(Effect::Spend);
        self.price = Some(chausar_kernel::Money { minor, currency: currency.into() });
        self
    }
    /// The call opens the web address in this field.
    pub fn address(mut self, field: &str) -> Self {
        self.facts.address = Some(field.into());
        self
    }
    pub fn amount(mut self, field: &str) -> Self {
        self.facts.amount = Some(field.into());
        self
    }
    pub fn timeout(mut self, secs: u64) -> Self {
        self.timeout_secs = secs;
        self
    }
}

pub fn strings(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}
pub fn scope(scope: &str, why: &str) -> ScopeNote {
    ScopeNote { scope: scope.into(), why: why.into() }
}
pub fn key_sign_in(kind: SignInKind, title: &str, fields: Vec<Field>) -> SignIn {
    SignIn { kind, title: title.into(), fields, oauth: None }
}
pub fn no_sign_in() -> SignIn {
    SignIn { kind: SignInKind::None, title: "No account needed".into(), fields: vec![], oauth: None }
}
