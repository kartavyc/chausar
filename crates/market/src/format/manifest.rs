//! `playbook.yaml`: identity, compatibility, the questions the owner answers at install, the
//! permissions it asks for, and the sources its claims rest on.

use chausar_kernel::Effect;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    /// Always 1 for now.
    pub format: u32,
    /// Lowercase letters, digits and dashes.
    pub id: String,
    /// Semantic version of this playbook.
    pub version: String,
    pub title: String,
    /// One sentence: what business this runs, for whom.
    pub summary: String,
    pub category: String,
    #[serde(default)]
    pub tags: Vec<String>,
    pub publisher: Publisher,
    #[serde(default)]
    pub licence: Option<String>,
    /// Languages its customer-facing text is written in.
    #[serde(default = "english")]
    pub languages: Vec<String>,
    pub requires: Requires,
    /// What the owner answers at install. Prices are always parameters without defaults.
    #[serde(default)]
    pub parameters: Vec<Parameter>,
    /// Standing permissions it proposes. They are created switched off and shown before install.
    #[serde(default)]
    pub permissions: Vec<PermissionRequest>,
    /// Where facts, rules and assumptions come from.
    #[serde(default)]
    pub sources: Vec<Source>,
    /// What changed in this version, newest first.
    #[serde(default)]
    pub changes: Vec<String>,
    /// ISO 4217 code for money the playbook talks about, such as INR. Records' own currency wins.
    #[serde(default)]
    pub currency: Option<String>,
    /// A simple line icon's name for lists. The category's icon is used when it is left out.
    #[serde(default)]
    pub icon: Option<String>,
}
fn english() -> Vec<String> {
    vec!["en".into()]
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Publisher {
    pub name: String,
    /// Stable id, such as `chausar` or a domain the publisher controls.
    #[serde(default)]
    pub id: Option<String>,
    /// Base64 ed25519 public key, when packages are signed.
    #[serde(default)]
    pub key: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Requires {
    /// Engine versions it works with, as a semver requirement such as `>=0.1`.
    pub engine: String,
    /// Feature modules whose operations it calls. The validator derives the exact operations.
    #[serde(default)]
    pub modules: Vec<String>,
    /// Other packages it needs, as `kind:id@requirement`.
    #[serde(default)]
    pub packages: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Parameter {
    /// Referred to as `params.<id>` in formulas and templates.
    pub id: String,
    /// Asked in plain words at install.
    pub question: String,
    #[serde(default)]
    pub help: Option<String>,
    pub kind: ParamKind,
    #[serde(default = "yes")]
    pub required: bool,
    #[serde(default)]
    pub options: Vec<String>,
    /// Not allowed for money: the owner sets every price.
    #[serde(default)]
    pub default: Option<Value>,
    /// Used only by the validator and previews; never installed as an answer.
    #[serde(default)]
    pub sample: Option<Value>,
    /// Whether the owner's answer may travel in an export. Money is never shareable unless the
    /// owner marks it so.
    #[serde(default)]
    pub shareable: Option<bool>,
}
fn yes() -> bool {
    true
}
impl Parameter {
    pub fn shareable(&self) -> bool {
        self.shareable.unwrap_or(!matches!(self.kind, ParamKind::Money | ParamKind::Percent))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ParamKind {
    Text,
    LongText,
    Number,
    Integer,
    /// An amount in the workspace currency, as text like `1500` or `1500.50`.
    Money,
    /// Whole percent, such as `18`.
    Percent,
    Boolean,
    Select,
    Email,
    Url,
    Hours,
    /// One of the owner's connected accounts, such as a mailbox, chosen from a list. The answer
    /// is its connection id.
    Connection,
}

/// A standing permission the playbook proposes. Agents are playbook agent ids.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PermissionRequest {
    pub id: String,
    /// The permission in the owner's words.
    pub title: String,
    /// Why the business needs it.
    pub why: String,
    pub rule: PermissionRule,
    #[serde(default)]
    pub tools: Vec<String>,
    #[serde(default)]
    pub effects: Vec<Effect>,
    #[serde(default)]
    pub agents: Vec<String>,
    #[serde(default)]
    pub count_per_day: Option<u32>,
    /// Local hours, `[9, 19]`.
    #[serde(default)]
    pub hours: Option<(u32, u32)>,
    /// For anything that spends: the parameters (kind money, no default) holding the largest
    /// single amount, and the largest per day and per 30 days. The owner sets them.
    #[serde(default)]
    pub max_each: Option<String>,
    #[serde(default)]
    pub max_per_day: Option<String>,
    #[serde(default)]
    pub max_per_month: Option<String>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PermissionRule {
    Allow,
    Ask,
    Deny,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Source {
    pub id: String,
    pub title: String,
    pub publisher: String,
    #[serde(default)]
    pub url: Option<String>,
    /// When the author last read it, `YYYY-MM-DD`. Leave out if not read first-hand.
    #[serde(default)]
    pub checked: Option<String>,
    /// When it should be read again, `YYYY-MM-DD`. The validator warns once it has passed.
    #[serde(default)]
    pub review_by: Option<String>,
    /// What the playbook relies on it for.
    pub supports: String,
}
