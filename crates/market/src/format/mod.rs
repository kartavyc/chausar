//! The playbook format, version 1: an executable service business as a folder of readable files.
//!
//! ```text
//! playbook.yaml      who publishes it, version, compatibility, parameters, permissions, sources
//! business.yaml      customer, problem, outcome, offer, pricing, unit economics, industry limits
//! sales.yaml         channels, prospect research, qualification, sales process, onboarding,
//!                    retention, upsell
//! objects.yaml       business object types with fields and states
//! team.yaml          agents: responsibilities, instructions, tools, skills, autonomy
//! connectors.yaml    accounts it needs, why, and the manual path until connected
//! routines.yaml      scheduled work
//! delivery.yaml      production steps, quality checks, evidence, exceptions, first delivery
//! billing.yaml       invoices and payment handling
//! measure.yaml       metrics, dashboards, improvement loop
//! workflows/*.json   workflow definitions in the workflows module's own format
//! messages/*.md      message templates (front matter plus body)
//! instructions/*.md  long instructions for agents
//! skills/*/SKILL.md  skills in the common SKILL.md format
//! tests/*.yaml       scenarios with fixtures and expected results
//! fixtures/*         invented data the scenarios use
//! samples/*.md       sample deliverables
//! ```
//!
//! Every struct denies unknown fields so a typo is a reported problem, not a silently ignored line.
//! Prices never appear in the files: pricing points at owner parameters that have no default.

mod business;
mod delivery;
pub mod manifest;
mod sales;
mod team;
mod tests;

pub use business::*;
pub use delivery::*;
pub use manifest::*;
pub use sales::*;
pub use team::*;
pub use tests::*;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// The format version this engine reads and writes.
pub const FORMAT: u32 = 1;

/// Files every playbook has, in the order a reviewer should read them.
pub const REQUIRED_FILES: &[&str] = &[
    "playbook.yaml",
    "business.yaml",
    "sales.yaml",
    "objects.yaml",
    "team.yaml",
    "connectors.yaml",
    "delivery.yaml",
    "billing.yaml",
    "measure.yaml",
];
pub const OPTIONAL_FILES: &[&str] = &["routines.yaml"];
/// Folders and what may live in them.
pub const FOLDERS: &[(&str, &[&str])] = &[
    ("workflows", &["json"]),
    ("messages", &["md"]),
    ("instructions", &["md"]),
    ("skills", &["md", "txt", "json", "yaml", "py", "sh"]),
    ("tests", &["yaml"]),
    ("fixtures", &["yaml", "json", "md", "txt", "csv"]),
    ("samples", &["md", "csv", "txt"]),
];

/// A whole playbook, loaded. `files` keeps the raw text so diagnostics can point at lines and
/// merges can work on what the author wrote.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Playbook {
    pub manifest: Manifest,
    pub business: Business,
    pub sales: Sales,
    pub objects: Objects,
    pub team: Team,
    pub connectors: Connectors,
    #[serde(default)]
    pub routines: Routines,
    pub delivery: Delivery,
    pub billing: Billing,
    pub measure: Measure,
    pub workflows: Vec<WorkflowFile>,
    pub messages: Vec<Message>,
    pub skills: Vec<SkillDoc>,
    pub tests: Vec<Scenario>,
    pub samples: Vec<Sample>,
    /// Every file by relative path.
    pub files: BTreeMap<String, String>,
}

/// One workflow, in the definition format owned by the workflows module (`docs/contracts.md`).
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WorkflowFile {
    pub id: String,
    pub title: String,
    /// What it is for, for the owner.
    #[serde(default)]
    pub summary: String,
    /// The workflow that delivers the service day to day. A scenario must run it twice on one
    /// day and again the next, and prove nothing is sent twice.
    #[serde(default)]
    pub main: bool,
    pub definition: WorkflowDefinition,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WorkflowDefinition {
    pub nodes: Vec<WorkflowNode>,
    pub edges: Vec<WorkflowEdge>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub inputs: Vec<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings: Option<Value>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WorkflowNode {
    pub id: String,
    pub kind: String,
    pub title: String,
    #[serde(default)]
    pub config: Value,
    #[serde(default)]
    pub position: Position,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on_error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retry: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_secs: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub join: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct Position {
    // Match the workflow editor, including fractional positions after a drag.
    pub x: f64,
    pub y: f64,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WorkflowEdge {
    pub from: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<String>,
    pub to: String,
    #[serde(default, rename = "type", skip_serializing_if = "Option::is_none")]
    pub data_type: Option<WorkflowEdgeType>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum WorkflowEdgeType {
    Text,
    Image,
    File,
}
/// Node kinds the workflow contract defines.
pub const NODE_KINDS: &[&str] = &[
    "trigger",
    "agent",
    "model",
    "tool",
    "condition",
    "switch",
    "each",
    "wait",
    "human",
    "transform",
    "workflow",
    "browser",
    "computer",
    "media",
    "http",
    "code",
    "end",
];

/// A message template: front matter for the machine, body for people.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Message {
    pub path: String,
    pub meta: MessageMeta,
    pub body: String,
    /// Line in the file where the body starts, for diagnostics.
    pub body_line: usize,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MessageMeta {
    pub id: String,
    pub title: String,
    pub channel: Channel,
    pub audience: Audience,
    /// Why this message exists and when it is sent.
    pub purpose: String,
    #[serde(default)]
    pub subject: Option<String>,
    /// Who must agree before it goes out.
    #[serde(default)]
    pub approval: ApprovalRule,
    /// Names the template uses, so a reviewer sees them without reading the body.
    #[serde(default)]
    pub variables: Vec<String>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Channel {
    Email,
    Whatsapp,
    Sms,
    Letter,
    InApp,
    Document,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Audience {
    /// Someone who is not a customer yet.
    Prospect,
    Client,
    /// The client's own customers, contacted on the client's behalf.
    ClientCustomer,
    Owner,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalRule {
    /// Every message is shown to the owner before it is sent.
    #[default]
    Always,
    /// The first of its kind for each recipient; later ones follow standing permission.
    FirstPerRecipient,
    /// Internal notes that never leave Chausar.
    Never,
}

/// A skill in the common SKILL.md format.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SkillDoc {
    /// Folder name under `skills/`.
    pub id: String,
    pub name: String,
    pub description: String,
    pub body: String,
    /// Other files in the skill folder by path relative to it.
    pub files: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Sample {
    pub path: String,
    pub title: String,
    pub text: String,
}
