//! `sales.yaml`: finding, qualifying, selling to and onboarding customers, and keeping them.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Sales {
    pub channels: Vec<SalesChannel>,
    pub research: Vec<ResearchStep>,
    pub qualification: Qualification,
    pub process: Vec<SalesStage>,
    pub onboarding: Onboarding,
    pub retention: Vec<Play>,
    pub upsell: Vec<Play>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SalesChannel {
    pub id: String,
    pub title: String,
    /// Why these customers can be reached this way.
    pub why: String,
    pub steps: Vec<String>,
    /// Volume and etiquette limits, such as how many first messages a day.
    pub limits: Vec<String>,
    /// Connector ids it needs to run automatically. Empty means it runs by hand or in Chausar.
    #[serde(default)]
    pub needs: Vec<String>,
    /// Message template ids it uses.
    #[serde(default)]
    pub messages: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ResearchStep {
    pub id: String,
    /// What to find out.
    pub step: String,
    /// Where to look. Public sources only unless the prospect gave it.
    pub source: String,
    /// The object field it fills, as `type.field`.
    pub fills: Vec<String>,
    /// What must be true about the finding before it is used.
    pub rule: String,
    /// Tool names it uses, if any.
    #[serde(default)]
    pub tools: Vec<String>,
}

/// Points-based qualification evaluated in code over a lead's fields.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Qualification {
    /// Object type the rules read, such as `rd_prospect`.
    #[serde(rename = "type")]
    pub object_type: String,
    pub rules: Vec<QualifyRule>,
    pub disqualify: Vec<QualifyRule>,
    /// Highest first. A lead lands in the first tier whose minimum it reaches.
    pub tiers: Vec<Tier>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct QualifyRule {
    pub id: String,
    /// Expression over `fields.<name>`.
    pub when: String,
    #[serde(default)]
    pub points: i64,
    /// Shown to the owner next to the score.
    pub reason: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Tier {
    pub id: String,
    pub min: i64,
    /// What happens to leads in this tier.
    pub action: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SalesStage {
    pub id: String,
    /// The object state this stage corresponds to, as `type.state`.
    pub state: String,
    pub goal: String,
    pub actions: Vec<String>,
    /// Agent id, `owner`, or `prospect`.
    pub owner: String,
    #[serde(default)]
    pub messages: Vec<String>,
    /// Days a record may stay in this state before the owner is told, with `follow_up` ready.
    #[serde(default)]
    pub wait_days: Option<u32>,
    /// The message to send when the wait is over, prepared in the owner's notice.
    #[serde(default)]
    pub follow_up: Option<String>,
    /// The event that ends the stage when the other side stays silent, offered to the owner.
    #[serde(default)]
    pub if_silent: Option<String>,
    /// What moves it on, and what ends it.
    pub exit: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Onboarding {
    /// Object type the answers are stored on.
    #[serde(rename = "type")]
    pub object_type: String,
    pub form: Vec<FormField>,
    /// Things needed before the first delivery that are not form answers (files, access).
    pub required: Vec<Requirement>,
    /// Message template id that sends the form.
    pub message: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FormField {
    /// The object field it fills.
    pub field: String,
    pub label: String,
    #[serde(default)]
    pub help: Option<String>,
    #[serde(default = "yes")]
    pub required: bool,
    /// Expression that must hold for the answer, over `value`.
    #[serde(default)]
    pub valid: Option<String>,
    /// A realistic invented answer.
    pub sample: Value,
    /// What we say when it is missing, so nothing is guessed.
    pub missing: String,
    /// Personal or confidential data: stays in this workspace, never in exports or prompts
    /// beyond the agents that need it.
    #[serde(default)]
    pub sensitive: bool,
}
fn yes() -> bool {
    true
}
fn monthly() -> crate::format::Every {
    crate::format::Every::Month
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Requirement {
    pub id: String,
    pub what: String,
    pub why: String,
    /// How the client provides it.
    pub how: String,
    /// What happens while it is missing.
    pub until: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Play {
    pub id: String,
    /// The record type it looks at; the onboarding type unless given.
    #[serde(rename = "type", default)]
    pub object_type: Option<String>,
    /// A rule over the record, worked out each day. `period.metrics.<id>` is a metric for the
    /// record over the last month.
    pub when: String,
    /// At most once per record in each `month`, or `once` ever.
    #[serde(default = "monthly")]
    pub every: crate::format::Every,
    pub action: String,
    #[serde(default)]
    pub message: Option<String>,
}
