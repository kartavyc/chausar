//! `delivery.yaml`: how the work is produced, checked, proven, and what happens when it goes wrong.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Delivery {
    pub steps: Vec<Step>,
    pub checks: Vec<Check>,
    pub evidence: Vec<Evidence>,
    pub exceptions: Vec<Exception>,
    /// What the owner does, in order, to complete the first real delivery under supervision.
    pub first_delivery: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Step {
    pub id: String,
    pub title: String,
    /// Agent id, `owner` or `client`.
    #[serde(default)]
    pub owner: String,
    /// What it needs, as `type.field`, file names or earlier step ids.
    pub consumes: Vec<String>,
    /// What it leaves behind.
    pub produces: Vec<String>,
    /// The workflow node that does it, as `workflow_id#node_id`, when automated.
    #[serde(default)]
    pub workflow: Option<String>,
    /// Check ids that must pass before the step counts as done.
    #[serde(default)]
    pub checks: Vec<String>,
    /// Whether the owner approves the result before it leaves Chausar.
    #[serde(default)]
    pub approval: bool,
    /// How to do it by hand.
    #[serde(default)]
    pub how: String,
    /// What happens when it cannot be done or its checks fail: who is told and what they do.
    #[serde(default)]
    pub if_fails: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Check {
    pub id: String,
    pub title: String,
    /// Object type or `message` the check reads.
    pub applies_to: String,
    pub kind: CheckKind,
    /// For `rule`: an expression that must be true to pass. Code decides, never a model.
    #[serde(default)]
    pub rule: Option<String>,
    /// For `judge`: what a reviewing model is asked, and the criteria to pass.
    #[serde(default)]
    pub rubric: Option<Vec<String>>,
    pub severity: Severity,
    /// Shown when it fails: what is wrong and what to do.
    pub fail: String,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CheckKind {
    /// Deterministic, evaluated in code.
    Rule,
    /// A model reviews against a rubric; the result is advice, never the only gate on sending.
    Judge,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    /// Stops the step.
    Block,
    /// Shown to the owner alongside the result.
    Warn,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Evidence {
    pub id: String,
    pub what: String,
    /// The claim it supports.
    pub proves: String,
    pub kind: EvidenceKind,
    /// Step ids that are not done without it.
    pub required_for: Vec<String>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceKind {
    /// A receipt of an external action.
    Receipt,
    File,
    /// A reply received from someone.
    Reply,
    /// A record in Chausar with a state or field.
    Record,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Exception {
    pub id: String,
    /// What goes wrong, recognisably.
    pub when: String,
    /// Agent id or `owner`.
    pub handled_by: String,
    pub action: String,
    /// Hours before it is raised to the owner, if it waits. Needs `detect`.
    #[serde(default)]
    pub raise_after_hours: Option<u32>,
    /// How code recognises it: records of a type in a state, and a rule they meet. The hours
    /// count from when the record entered the state.
    #[serde(default)]
    pub detect: Option<Detect>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Detect {
    #[serde(rename = "type")]
    pub object_type: String,
    #[serde(default)]
    pub state: Option<String>,
    #[serde(rename = "if", default)]
    pub rule: Option<String>,
}
