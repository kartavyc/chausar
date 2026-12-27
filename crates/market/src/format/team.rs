//! `objects.yaml`, `team.yaml`, `connectors.yaml` and `routines.yaml`.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Objects {
    pub types: Vec<ObjectType>,
}

/// An object type in the shape `objects.type_save` takes, with states as data.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ObjectType {
    /// Lowercase with underscores. Prefix with a short playbook tag to avoid clashes.
    pub name: String,
    pub title: String,
    pub plural: String,
    #[serde(default)]
    pub icon: Option<String>,
    /// What one record is, for owners and agents.
    pub description: String,
    pub fields: Vec<Field>,
    pub title_field: String,
    #[serde(default)]
    pub states: Option<States>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Field {
    pub name: String,
    pub title: String,
    pub kind: String,
    #[serde(default)]
    pub required: bool,
    #[serde(default)]
    pub options: Vec<String>,
    /// For relations: the object type it points at.
    #[serde(default)]
    pub to: Option<String>,
    #[serde(default)]
    pub help: Option<String>,
    /// Personal or confidential data.
    #[serde(default)]
    pub sensitive: bool,
    /// For computed fields: expression over the record's `fields`.
    #[serde(default)]
    pub expr: Option<String>,
    /// A total over the records of another type that point at this one, kept up to date in code
    /// whenever one of them changes. The field's kind is the kind of the total (money, integer).
    #[serde(default)]
    pub rollup: Option<Rollup>,
    /// Empty is refused unless the owner writes it: a payment's bank reference, which only the
    /// owner may leave out, on their own word.
    #[serde(default)]
    pub required_unless_owner: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Rollup {
    /// The type whose records are totalled, such as `od_payment`.
    pub from: String,
    /// Its relation field that points at this record, such as `invoice`.
    pub via: String,
    /// `sum`, `count`, `min` or `max`.
    #[serde(rename = "fn")]
    pub func: String,
    /// The field totalled; not for `count`.
    #[serde(default)]
    pub field: Option<String>,
    /// Only rows in these states.
    #[serde(default)]
    pub states: Vec<String>,
}
pub const FIELD_KINDS: &[&str] = &[
    "text",
    "long_text",
    "number",
    "integer",
    "money",
    "boolean",
    "date",
    "datetime",
    "select",
    "multi_select",
    "email",
    "phone",
    "url",
    "file",
    "json",
    "relation",
    "computed",
    "connection",
];

/// A state machine as data. The first state is where records start.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct States {
    pub states: Vec<StateDef>,
    pub transitions: Vec<TransitionDef>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StateDef {
    pub name: String,
    /// One sentence for the owner.
    pub explain: String,
    #[serde(default, rename = "final")]
    pub terminal: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TransitionDef {
    pub from: String,
    pub event: String,
    pub to: String,
    /// Expression over `fields` that must hold, checked in code.
    #[serde(default)]
    pub guard: Option<String>,
    /// Who may cause it: `owner`, `agent`, `client`, `system`.
    #[serde(default)]
    pub by: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Team {
    pub agents: Vec<AgentDef>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AgentDef {
    pub id: String,
    pub name: String,
    pub role: String,
    pub responsibilities: Vec<String>,
    /// What it must never do. Enforced by permissions and checks where possible.
    pub never: Vec<String>,
    /// Path of a Markdown file under `instructions/`.
    pub instructions: String,
    /// Tool names or `area.*`.
    pub tools: Vec<String>,
    /// Skill folder names under `skills/`.
    #[serde(default)]
    pub skills: Vec<String>,
    pub autonomy: String,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub color: Option<String>,
}
pub const AUTONOMY: &[&str] = &["suggest", "prepare", "within_limits", "autonomous"];

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Connectors {
    pub connectors: Vec<ConnectorNeed>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ConnectorNeed {
    /// Connector id in the connect catalogue, such as `gmail`.
    pub id: String,
    pub title: String,
    pub why: String,
    /// Tools from it the playbook uses.
    pub tools: Vec<String>,
    /// How the work gets done before it is connected. Never "it does not work".
    pub manual: String,
    /// Whether the first delivery can happen without it.
    #[serde(default)]
    pub optional: bool,
    /// Costs or account types involved, in words.
    #[serde(default)]
    pub cost: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Routines {
    pub routines: Vec<RoutineDef>,
}
/// A routine in the shape `routines.save` takes; agent and workflow ids are playbook ids.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RoutineDef {
    pub id: String,
    pub title: String,
    pub schedule: Value,
    #[serde(default)]
    pub quiet: Option<Value>,
    #[serde(default)]
    pub check: Option<Value>,
    #[serde(rename = "do")]
    pub action: Value,
    /// Why it runs at this time.
    pub why: String,
}
