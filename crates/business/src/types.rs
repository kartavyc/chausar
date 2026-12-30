//! Object types as data: fields, relations with cardinality, validation, computed properties, a
//! state machine described as rows, and actions that call operations.
//!
//! Built-in types live in code. Saving a type with a built-in name extends it (extra fields, titles,
//! actions); the built-in fields and the machines of managed money documents cannot be changed.

use chausar_kernel::machine::{MachineInfo, StateInfo};
use chausar_kernel::{Actor, Code, Error, Result};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FieldKind {
    Text,
    LongText,
    /// Any number, for measurements. Never use for money.
    Number,
    Integer,
    /// `{minor, currency}` in the currency's smallest unit.
    Money,
    Boolean,
    /// `YYYY-MM-DD`, a calendar day in the workspace's time zone.
    Date,
    /// Unix milliseconds.
    Datetime,
    Select,
    MultiSelect,
    Email,
    Phone,
    Url,
    /// A file id from the files module.
    File,
    Json,
    /// Another object. The id (or ids, for `many`) is kept in the field and in the links table.
    Relation,
    /// Worked out from other fields when read; never stored.
    Computed,
}
impl FieldKind {
    /// Kinds that get an expression index so filters and groups stay fast at 100,000 objects.
    pub fn indexed(self) -> bool {
        matches!(
            self,
            FieldKind::Select
                | FieldKind::Date
                | FieldKind::Datetime
                | FieldKind::Relation
                | FieldKind::Email
                | FieldKind::Phone
                | FieldKind::Integer
                | FieldKind::Money
        )
    }
    pub fn numeric(self) -> bool {
        matches!(self, FieldKind::Number | FieldKind::Integer | FieldKind::Money)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Cardinality {
    #[default]
    One,
    Many,
}

/// A small, safe expression for computed properties. No code, no loops.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Expr {
    Field(String),
    Value(Value),
    Add(Vec<Expr>),
    Sub(Vec<Expr>),
    Mul(Vec<Expr>),
    /// Integer division rounded half away from zero.
    Div(Vec<Expr>),
    /// Whole days from a date or datetime field until today (negative when in the future).
    DaysSince(Box<Expr>),
    DaysUntil(Box<Expr>),
    Concat(Vec<Expr>),
    /// The first value that is not empty.
    Coalesce(Vec<Expr>),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct FieldDef {
    /// Lower case letters, digits and underscores, starting with a letter.
    pub key: String,
    pub title: String,
    pub kind: FieldKind,
    #[serde(default, skip_serializing_if = "is_false")]
    pub required: bool,
    /// Allowed values for `select` and `multi_select`. Empty means any short label.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<String>,
    /// Types a relation may point at. Empty means any.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub to: Vec<String>,
    #[serde(default, skip_serializing_if = "is_default")]
    pub cardinality: Cardinality,
    /// Smallest allowed value (minor units for money, length for text is `max_length`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_length: Option<u32>,
    /// No two live objects of this type may share a value.
    #[serde(default, skip_serializing_if = "is_false")]
    pub unique: bool,
    /// Keep an index for fast filtering even when the kind does not get one by default.
    #[serde(default, skip_serializing_if = "is_false")]
    pub indexed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub formula: Option<Expr>,
    /// Used when an object is created without this field, and to fill existing objects when a
    /// required field is added.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub help: Option<String>,
    /// Missing values are worth mentioning to the owner.
    #[serde(default, skip_serializing_if = "is_false")]
    pub important: bool,
    /// A date after which something lapses (contracts, consents, subscriptions).
    #[serde(default, skip_serializing_if = "is_false")]
    pub expiry: bool,
    /// Hidden from forms and queries; saved values are kept and come back if the field returns.
    #[serde(default, skip_serializing_if = "is_false")]
    pub removed: bool,
    /// `builtin`, `owner`, `playbook:{id}` or `agent:{id}`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
    /// Only this actor (`system:market`) may set or change it, the owner included: a total kept by
    /// a module is corrected through the records it is built from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub written_by: Option<String>,
    /// Must be filled in unless the owner writes the record on their own word.
    #[serde(default, skip_serializing_if = "is_false")]
    pub required_unless_owner: bool,
}
fn is_false(b: &bool) -> bool {
    !*b
}
fn is_default<T: Default + PartialEq>(v: &T) -> bool {
    *v == T::default()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct StateDef {
    pub name: String,
    pub title: String,
    #[serde(default)]
    pub terminal: bool,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TransitionDef {
    pub from: String,
    pub event: String,
    pub to: String,
    /// The button label, such as "Mark won".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
}
/// A lifecycle as data. The first state is where new objects start.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct StatesDef {
    pub states: Vec<StateDef>,
    pub transitions: Vec<TransitionDef>,
}
impl StatesDef {
    pub fn info(&self, name: &str) -> MachineInfo {
        let mut events: Vec<String> = Vec::new();
        for t in &self.transitions {
            if !events.contains(&t.event) {
                events.push(t.event.clone());
            }
        }
        MachineInfo {
            name: format!("object:{name}"),
            table: "objects".into(),
            states: self
                .states
                .iter()
                .map(|s| StateInfo { name: s.name.clone(), terminal: s.terminal, explain: s.title.clone() })
                .collect(),
            events,
            transitions: self
                .transitions
                .iter()
                .map(|t| (t.from.clone(), t.event.clone(), t.to.clone()))
                .collect(),
        }
    }
    pub fn from_info(m: &MachineInfo, titles: &[(&str, &str)]) -> Self {
        let title = |e: &str| titles.iter().find(|(k, _)| *k == e).map(|(_, t)| t.to_string());
        StatesDef {
            states: m
                .states
                .iter()
                .map(|s| StateDef { name: s.name.clone(), title: s.explain.clone(), terminal: s.terminal })
                .collect(),
            transitions: m
                .transitions
                .iter()
                .map(|(f, e, t)| TransitionDef {
                    from: f.clone(),
                    event: e.clone(),
                    to: t.clone(),
                    title: title(e),
                })
                .collect(),
        }
    }
    pub fn initial(&self) -> Option<&str> {
        self.states.first().map(|s| s.name.as_str())
    }
    pub fn next(&self, from: &str, event: &str) -> Option<&str> {
        self.transitions.iter().find(|t| t.from == from && t.event == event).map(|t| t.to.as_str())
    }
}

/// A named thing people and agents can do to an object: it calls one operation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ActionDef {
    pub name: String,
    pub title: String,
    pub op: String,
    /// Input for the operation. Text `{{id}}` and `{{fields.key}}` are filled from the object.
    #[serde(default)]
    pub input: Value,
    /// Only offered in these states. Empty means always.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub states: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TypeDef {
    pub name: String,
    pub title: String,
    pub plural: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    pub fields: Vec<FieldDef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub states: Option<StatesDef>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub actions: Vec<ActionDef>,
    pub title_field: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
    /// The creating agent, if only that agent and the workspace owner may change the columns.
    /// This never gives access to a record or to the operation itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schema_agent_id: Option<String>,
    /// When the owner took this table out of the active catalog. Rows keep their own archive dates.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub table_archived_at: Option<i64>,
    /// Highlighted for the calling agent in objects.types. This is not a permission.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shared_with_me: Option<bool>,
    /// Built into Chausar. Its own fields cannot be removed or changed in kind.
    #[serde(default)]
    pub builtin: bool,
    /// A money document: change it with `money.*`, never with `objects.update`.
    #[serde(default)]
    pub managed: bool,
    /// The module whose own tables are the truth for these records. They arrive through
    /// `objects.project` and are read-only everywhere else.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub managed_by: Option<String>,
    /// The operation people and agents should call to change one of these records.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub change_with: Option<String>,
    #[serde(default)]
    pub version: u32,
}
impl TypeDef {
    pub fn field(&self, key: &str) -> Option<&FieldDef> {
        self.fields.iter().find(|f| f.key == key && !f.removed)
    }
    pub fn live_fields(&self) -> impl Iterator<Item = &FieldDef> {
        self.fields.iter().filter(|f| !f.removed)
    }
}

/// What `objects.type_save` accepts. Leave out `version` for a new type.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct TypeSave {
    pub name: String,
    pub title: String,
    pub plural: String,
    #[serde(default)]
    pub icon: Option<String>,
    pub fields: Vec<FieldDef>,
    #[serde(default)]
    pub states: Option<StatesDef>,
    #[serde(default)]
    pub actions: Vec<ActionDef>,
    pub title_field: String,
    #[serde(default)]
    pub origin: Option<String>,
    /// Set true only when an agent creates a new shared table whose columns it will maintain.
    /// For later edits supply version and leave this out. Row permissions stay the same.
    #[serde(default)]
    pub agent_owned: bool,
    /// Module that owns these records and publishes them with `objects.project`.
    #[serde(default)]
    pub managed_by: Option<String>,
    /// Operation to call to change one of them, named in refusals.
    #[serde(default)]
    pub change_with: Option<String>,
    /// The version you edited, so two people changing a type at once do not overwrite each other.
    #[serde(default)]
    pub version: Option<u32>,
}

/// Field keys reserved for the object's own columns.
pub const RESERVED: &[&str] = &[
    "id",
    "type",
    "title",
    "state",
    "version",
    "created_at",
    "updated_at",
    "archived",
    "workspace_id",
    "links",
];

pub fn valid_key(k: &str) -> bool {
    let mut c = k.chars();
    matches!(c.next(), Some('a'..='z'))
        && k.len() <= 48
        && c.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

/// Field builder for the built-in catalogue.
fn f(key: &str, title: &str, kind: FieldKind) -> FieldDef {
    FieldDef {
        key: key.into(),
        title: title.into(),
        kind,
        required: false,
        options: vec![],
        to: vec![],
        cardinality: Cardinality::One,
        min: None,
        max: None,
        max_length: None,
        unique: false,
        indexed: false,
        formula: None,
        default: None,
        help: None,
        important: false,
        expiry: false,
        removed: false,
        origin: Some("builtin".into()),
        written_by: None,
        required_unless_owner: false,
    }
}
trait FieldExt {
    fn req(self) -> Self;
    fn opts(self, o: &[&str]) -> Self;
    fn to(self, t: &[&str]) -> Self;
    fn many(self) -> Self;
    fn important(self) -> Self;
    fn expiry(self) -> Self;
    fn range(self, min: i64, max: i64) -> Self;
}
impl FieldExt for FieldDef {
    fn req(mut self) -> Self {
        self.required = true;
        self
    }
    fn opts(mut self, o: &[&str]) -> Self {
        self.options = o.iter().map(|s| s.to_string()).collect();
        self
    }
    fn to(mut self, t: &[&str]) -> Self {
        self.to = t.iter().map(|s| s.to_string()).collect();
        self
    }
    fn many(mut self) -> Self {
        self.cardinality = Cardinality::Many;
        self
    }
    fn important(mut self) -> Self {
        self.important = true;
        self
    }
    fn expiry(mut self) -> Self {
        self.expiry = true;
        self
    }
    fn range(mut self, min: i64, max: i64) -> Self {
        self.min = Some(min);
        self.max = Some(max);
        self
    }
}

fn machine(states: &[(&str, &str, bool)], transitions: &[(&str, &str, &str, &str)]) -> StatesDef {
    StatesDef {
        states: states
            .iter()
            .map(|(n, t, fin)| StateDef { name: n.to_string(), title: t.to_string(), terminal: *fin })
            .collect(),
        transitions: transitions
            .iter()
            .map(|(f, e, t, title)| TransitionDef {
                from: f.to_string(),
                event: e.to_string(),
                to: t.to_string(),
                title: Some(title.to_string()),
            })
            .collect(),
    }
}

fn ty(
    name: &str,
    title: &str,
    plural: &str,
    icon: &str,
    title_field: &str,
    fields: Vec<FieldDef>,
) -> TypeDef {
    TypeDef {
        name: name.into(),
        title: title.into(),
        plural: plural.into(),
        icon: Some(icon.into()),
        fields,
        states: None,
        actions: vec![],
        title_field: title_field.into(),
        origin: Some("builtin".into()),
        schema_agent_id: None,
        table_archived_at: None,
        shared_with_me: None,
        builtin: true,
        managed: false,
        managed_by: None,
        change_with: None,
        version: 0,
    }
}

use FieldKind::*;

/// Money documents are created and changed only through `money.*` and `consent.*`.
pub const MANAGED: &[&str] =
    &["offer", "order", "invoice", "payment", "expense", "credit_note", "refund", "recurring_plan"];

fn party() -> Vec<&'static str> {
    vec!["customer", "organisation", "person", "lead"]
}
fn lines() -> FieldDef {
    f("lines", "Lines", Json)
}
fn doc_totals() -> Vec<FieldDef> {
    vec![
        f("currency", "Currency", Text).req(),
        f("subtotal", "Subtotal", Money),
        f("discount", "Discount", Money),
        f("taxable", "Before tax", Money),
        f("tax", "Tax", Money),
        f("total", "Total", Money),
        f("tax_treatment", "Tax treatment", Select).opts(&[
            "none",
            "single",
            "igst",
            "cgst_sgst",
            "zero_rated_lut",
        ]),
        f("tax_lines", "Tax breakdown", Json),
    ]
}

/// Every built-in type. Machines of managed documents come from `money::machines` so the data and the
/// Rust machines can never disagree.
pub fn builtins() -> Vec<TypeDef> {
    let p = party();
    let mut out = vec![
        ty(
            "person",
            "Person",
            "People",
            "user",
            "name",
            vec![
                f("name", "Name", Text).req(),
                f("email", "Email", Email).important(),
                f("phone", "Phone", Phone),
                f("organisation", "Organisation", Relation).to(&["organisation"]),
                f("role", "Role", Text),
                f("city", "City", Text),
                f("tags", "Tags", MultiSelect),
                f("notes", "Notes", LongText),
            ],
        ),
        ty(
            "organisation",
            "Organisation",
            "Organisations",
            "building",
            "name",
            vec![
                f("name", "Name", Text).req(),
                f("domain", "Website", Url),
                f("industry", "Industry", Text),
                f("address", "Address", LongText),
                f("city", "City", Text),
                f("region", "State or region", Text),
                f("country", "Country", Text),
                f("tax_id", "Tax registration (GSTIN)", Text),
            ],
        ),
        TypeDef {
            states: Some(machine(
                &[
                    ("new", "Just arrived.", false),
                    ("contacted", "We have been in touch.", false),
                    ("qualified", "A real prospect.", false),
                    ("converted", "Became a customer.", true),
                    ("lost", "Not going ahead.", false),
                ],
                &[
                    ("new", "contact", "contacted", "Mark contacted"),
                    ("new", "lose", "lost", "Mark lost"),
                    ("contacted", "qualify", "qualified", "Qualify"),
                    ("contacted", "lose", "lost", "Mark lost"),
                    ("qualified", "convert", "converted", "Convert to customer"),
                    ("qualified", "lose", "lost", "Mark lost"),
                    ("lost", "reopen", "new", "Reopen"),
                ],
            )),
            ..ty(
                "lead",
                "Lead",
                "Leads",
                "sparkles",
                "name",
                vec![
                    f("name", "Name", Text).req(),
                    f("email", "Email", Email).important(),
                    f("phone", "Phone", Phone),
                    f("company", "Company", Text),
                    f("source", "Source", Select).opts(&[
                        "website",
                        "referral",
                        "social",
                        "event",
                        "outreach",
                        "marketplace",
                        "other",
                    ]),
                    f("notes", "Notes", LongText),
                ],
            )
        },
        TypeDef {
            states: Some(machine(
                &[
                    ("active", "A current customer.", false),
                    ("paused", "Paused for now.", false),
                    ("churned", "No longer buying.", false),
                ],
                &[
                    ("active", "pause", "paused", "Pause"),
                    ("active", "churn", "churned", "Mark churned"),
                    ("paused", "resume", "active", "Resume"),
                    ("paused", "churn", "churned", "Mark churned"),
                    ("churned", "win_back", "active", "Won back"),
                ],
            )),
            ..ty(
                "customer",
                "Customer",
                "Customers",
                "users",
                "name",
                vec![
                    f("name", "Name", Text).req(),
                    f("email", "Email", Email).important(),
                    f("phone", "Phone", Phone).important(),
                    f("person", "Contact person", Relation).to(&["person"]),
                    f("organisation", "Organisation", Relation).to(&["organisation"]),
                    f("address", "Address", LongText),
                    f("city", "City", Text),
                    f("region", "State or region", Text),
                    f("country", "Country", Text),
                    f("tax_id", "Tax registration (GSTIN)", Text),
                    f("since", "Customer since", Date),
                    f("tags", "Tags", MultiSelect),
                    f("notes", "Notes", LongText),
                ],
            )
        },
        TypeDef {
            states: Some(machine(
                &[
                    ("open", "Being worked on.", false),
                    ("proposal", "A proposal is with them.", false),
                    ("won", "Agreed.", true),
                    ("lost", "Not this time.", false),
                ],
                &[
                    ("open", "propose", "proposal", "Proposal sent"),
                    ("open", "win", "won", "Mark won"),
                    ("open", "lose", "lost", "Mark lost"),
                    ("proposal", "win", "won", "Mark won"),
                    ("proposal", "lose", "lost", "Mark lost"),
                    ("proposal", "revise", "open", "Back to open"),
                    ("lost", "reopen", "open", "Reopen"),
                ],
            )),
            ..ty(
                "opportunity",
                "Opportunity",
                "Opportunities",
                "target",
                "title",
                vec![
                    f("title", "Title", Text).req(),
                    f("customer", "With", Relation).to(&p),
                    f("value", "Value", Money).important(),
                    f("probability_bps", "Chance of winning (basis points)", Integer).range(0, 10_000),
                    f("expected_close", "Expected to close", Date),
                    f("service", "Service", Relation).to(&["service"]),
                    f("source", "Source", Text),
                    f("notes", "Notes", LongText),
                ],
            )
        },
        ty(
            "service",
            "Service",
            "Services",
            "briefcase",
            "name",
            vec![
                f("name", "Name", Text).req(),
                f("description", "Description", LongText),
                f("price", "Price", Money),
                f("unit", "Charged per", Select).opts(&["fixed", "hour", "day", "month", "item"]),
                f("tax_bps", "Tax rate (basis points)", Integer).range(0, 10_000),
                f("code", "Service code (SAC/HSN)", Text),
            ],
        ),
        TypeDef {
            states: Some(machine(
                &[
                    ("planned", "Not started.", false),
                    ("active", "Under way.", false),
                    ("on_hold", "Paused.", false),
                    ("done", "Finished.", true),
                    ("cancelled", "Stopped.", true),
                ],
                &[
                    ("planned", "start", "active", "Start"),
                    ("planned", "cancel", "cancelled", "Cancel"),
                    ("active", "hold", "on_hold", "Put on hold"),
                    ("active", "finish", "done", "Finish"),
                    ("active", "cancel", "cancelled", "Cancel"),
                    ("on_hold", "resume", "active", "Resume"),
                    ("on_hold", "cancel", "cancelled", "Cancel"),
                ],
            )),
            ..ty(
                "project",
                "Project",
                "Projects",
                "folder",
                "name",
                vec![
                    f("name", "Name", Text).req(),
                    f("customer", "Customer", Relation).to(&["customer", "organisation", "person"]),
                    f("starts_on", "Starts", Date),
                    f("due_on", "Due", Date),
                    f("budget", "Budget", Money),
                    f("notes", "Notes", LongText),
                ],
            )
        },
        TypeDef {
            states: Some(machine(
                &[
                    ("todo", "Not started.", false),
                    ("in_progress", "Being made.", false),
                    ("review", "Waiting for a check.", false),
                    ("done", "Delivered.", true),
                    ("cancelled", "Not needed.", true),
                ],
                &[
                    ("todo", "start", "in_progress", "Start"),
                    ("todo", "cancel", "cancelled", "Cancel"),
                    ("in_progress", "submit", "review", "Send for review"),
                    ("in_progress", "cancel", "cancelled", "Cancel"),
                    ("review", "approve", "done", "Approve"),
                    ("review", "rework", "in_progress", "Needs changes"),
                ],
            )),
            ..ty(
                "deliverable",
                "Deliverable",
                "Deliverables",
                "package",
                "title",
                vec![
                    f("title", "Title", Text).req(),
                    f("project", "Project", Relation).to(&["project"]),
                    f("order", "Order", Relation).to(&["order"]),
                    f("customer", "Customer", Relation).to(&["customer", "organisation", "person"]),
                    f("due_on", "Due", Date).important(),
                    f("evidence", "Evidence", Relation).to(&["evidence"]).many(),
                ],
            )
        },
        TypeDef {
            states: Some(machine(
                &[
                    ("draft", "Being written.", false),
                    ("signed", "In force.", false),
                    ("ended", "Finished.", true),
                    ("cancelled", "Never signed.", true),
                ],
                &[
                    ("draft", "sign", "signed", "Mark signed"),
                    ("draft", "cancel", "cancelled", "Cancel"),
                    ("signed", "end", "ended", "End"),
                ],
            )),
            ..ty(
                "contract",
                "Contract",
                "Contracts",
                "file-signature",
                "title",
                vec![
                    f("title", "Title", Text).req(),
                    f("customer", "With", Relation).to(&p),
                    f("starts_on", "Starts", Date),
                    f("ends_on", "Ends", Date).expiry(),
                    f("value", "Value", Money),
                    f("file", "Signed copy", File),
                ],
            )
        },
        TypeDef {
            states: Some(machine(
                &[
                    ("scheduled", "Booked.", false),
                    ("done", "Happened.", true),
                    ("missed", "Did not happen.", true),
                    ("cancelled", "Called off.", true),
                ],
                &[
                    ("scheduled", "complete", "done", "Mark done"),
                    ("scheduled", "miss", "missed", "Mark missed"),
                    ("scheduled", "cancel", "cancelled", "Cancel"),
                ],
            )),
            ..ty(
                "appointment",
                "Appointment",
                "Appointments",
                "calendar",
                "title",
                vec![
                    f("title", "Title", Text).req(),
                    f("with", "With", Relation).to(&p),
                    f("starts_at", "Starts", Datetime).req(),
                    f("ends_at", "Ends", Datetime),
                    f("location", "Where", Text),
                ],
            )
        },
        ty(
            "evidence",
            "Evidence",
            "Evidence",
            "paperclip",
            "title",
            vec![
                f("title", "Title", Text).req(),
                f("about", "About", Relation).many(),
                f("kind", "Kind", Select).opts(&[
                    "document",
                    "screenshot",
                    "message",
                    "link",
                    "receipt",
                    "other",
                ]),
                f("url", "Link", Url),
                f("file", "File", File),
                f("captured_at", "Captured", Datetime),
            ],
        ),
        TypeDef {
            states: Some(machine(
                &[
                    ("open", "Promised, not yet done.", false),
                    ("done", "Kept.", true),
                    ("missed", "Not kept on time.", false),
                    ("cancelled", "No longer needed.", true),
                ],
                &[
                    ("open", "complete", "done", "Mark done"),
                    ("open", "miss", "missed", "Mark missed"),
                    ("open", "cancel", "cancelled", "Cancel"),
                    ("missed", "complete", "done", "Mark done"),
                    ("missed", "renew", "open", "Agree a new date"),
                ],
            )),
            ..ty(
                "commitment",
                "Commitment",
                "Commitments",
                "handshake",
                "title",
                vec![
                    f("title", "What was promised", Text).req(),
                    f("to", "Promised to", Relation).to(&p),
                    f("about", "About", Relation),
                    f("due_on", "Due", Date).req(),
                    f("waiting_on", "Waiting on", Select).opts(&["us", "customer", "third_party"]),
                ],
            )
        },
        ty(
            "note",
            "Note",
            "Notes",
            "note",
            "title",
            vec![
                f("title", "Title", Text).req(),
                f("body", "Text", LongText),
                f("about", "About", Relation).many(),
            ],
        ),
        // A way of looking at one kind of record, kept so it can be opened again: the filters, the
        // words searched for and the order. Made on the records screen.
        ty(
            "saved_view",
            "Saved view",
            "Saved views",
            "bookmark",
            "name",
            vec![
                f("name", "Name", Text).req(),
                f("of", "Kind of record", Text).req(),
                f("search", "Words searched for", Text),
                f("filters", "Filters", Json),
                f("sort", "Order", Json),
            ],
        ),
        // The paper of an issued money document: which file in Files it is and the hash of its bytes.
        // Made by `money.document_file`, once, and never changed.
        ty(
            "document_file",
            "Document file",
            "Document files",
            "file-text",
            "title",
            vec![
                f("title", "Name", Text).req(),
                f("document", "Document", Relation).to(&["invoice", "credit_note", "offer", "payment"]).req(),
                f("file_id", "File", Text).req(),
                f("path", "Path", Text).req(),
                f("format", "Format", Select).opts(&["pdf", "html"]),
                f("sha256", "Hash of the file", Text).req(),
            ],
        ),
        // Managed money documents.
        ty(
            "offer",
            "Offer",
            "Offers",
            "file-text",
            "number",
            [
                vec![
                    f("number", "Number", Text),
                    f("customer", "For", Relation).to(&p).req(),
                    f("opportunity", "Opportunity", Relation).to(&["opportunity"]),
                    lines(),
                    f("valid_until", "Valid until", Date).expiry(),
                    f("terms", "Terms", LongText),
                    f("order", "Order", Relation).to(&["order"]),
                ],
                doc_totals(),
            ]
            .concat(),
        ),
        ty(
            "order",
            "Order",
            "Orders",
            "shopping-bag",
            "number",
            [
                vec![
                    f("number", "Number", Text),
                    f("customer", "Customer", Relation).to(&p).req(),
                    f("offer", "Offer", Relation).to(&["offer"]),
                    f("service", "Service", Relation).to(&["service"]),
                    lines(),
                    f("invoiced", "Invoiced before tax", Money),
                    f("ordered_on", "Ordered", Date),
                    f("delivered_on", "Delivered", Date),
                ],
                doc_totals(),
            ]
            .concat(),
        ),
        ty(
            "invoice",
            "Invoice",
            "Invoices",
            "receipt",
            "number",
            [
                vec![
                    f("number", "Number", Text),
                    f("customer", "Bill to", Relation).to(&p).req(),
                    f("order", "Order", Relation).to(&["order"]),
                    f("part", "Part of order", Select).opts(&[
                        "whole",
                        "advance",
                        "milestone",
                        "partial",
                        "final",
                    ]),
                    lines(),
                    f("issue_date", "Issued", Date),
                    f("supply_date", "Supplied", Date),
                    f("due_date", "Due", Date),
                    f("due_days", "Days to pay", Integer).range(0, 365),
                    f("plan", "Recurring plan", Relation).to(&["recurring_plan"]),
                    f("period", "Period", Text),
                    f("fy", "Financial year", Text),
                    f("paid", "Paid", Money),
                    f("credited", "Credited", Money),
                    f("refunded", "Refunded", Money),
                    f("balance", "Left to pay", Money),
                    f("seller_tax_id", "Your GSTIN", Text),
                    f("buyer_tax_id", "Customer GSTIN", Text),
                    f("place_of_supply", "Place of supply", Text),
                    f("reverse_charge", "Tax payable on reverse charge", Boolean),
                    f("notes", "Notes", LongText),
                    f("void_reason", "Why it was voided", Text),
                ],
                doc_totals(),
            ]
            .concat(),
        ),
        ty(
            "credit_note",
            "Credit note",
            "Credit notes",
            "receipt-refund",
            "number",
            [
                vec![
                    f("number", "Number", Text),
                    f("invoice", "Invoice", Relation).to(&["invoice"]).req(),
                    f("customer", "Customer", Relation).to(&p),
                    f("issue_date", "Issued", Date),
                    f("reason", "Reason", Text).req(),
                    lines(),
                ],
                doc_totals(),
            ]
            .concat(),
        ),
        ty(
            "payment",
            "Payment",
            "Payments",
            "banknote",
            "reference",
            vec![
                f("amount", "Amount", Money).req(),
                f("tds", "Tax deducted at source", Money),
                f("method", "Method", Select).opts(&[
                    "bank_transfer",
                    "upi",
                    "card",
                    "cash",
                    "cheque",
                    "payment_link",
                    "other",
                ]),
                f("received_on", "Received", Date).req(),
                f("customer", "From", Relation).to(&p),
                f("invoices", "Invoices", Relation).to(&["invoice"]).many(),
                f("allocations", "Split across invoices", Json),
                f("reference", "Reference", Text),
                f("bank_line", "Bank statement line", Text),
                f("evidence", "Evidence", Text),
            ],
        ),
        ty(
            "refund",
            "Refund",
            "Refunds",
            "undo",
            "reference",
            vec![
                f("amount", "Amount", Money).req(),
                f("payment", "Payment", Relation).to(&["payment"]).req(),
                f("invoice", "Invoice", Relation).to(&["invoice"]),
                f("credit_note", "Credit note", Relation).to(&["credit_note"]),
                f("refunded_on", "Refunded", Date).req(),
                f("method", "Method", Text),
                f("reference", "Reference", Text),
            ],
        ),
        ty(
            "expense",
            "Expense",
            "Expenses",
            "wallet",
            "description",
            vec![
                f("description", "What for", Text).req(),
                f("amount", "Amount", Money).req(),
                f("tax", "Tax paid", Money),
                f("spent_on", "Date", Date).req(),
                f("category", "Category", Select).opts(&[
                    "agents",
                    "tools",
                    "contractors",
                    "marketing",
                    "travel",
                    "office",
                    "fees",
                    "other",
                ]),
                f("vendor", "Paid to", Text),
                f("about", "For", Relation).to(&[
                    "customer",
                    "order",
                    "service",
                    "project",
                    "organisation",
                    "person",
                ]),
                f("receipt", "Receipt", File),
                f("run_id", "Agent run", Text),
            ],
        ),
        ty(
            "recurring_plan",
            "Recurring plan",
            "Recurring plans",
            "repeat",
            "title",
            [
                vec![
                    f("title", "Name", Text).req(),
                    f("customer", "Customer", Relation).to(&p).req(),
                    f("service", "Service", Relation).to(&["service"]),
                    lines(),
                    f("every", "Every", Select).opts(&["month", "quarter", "year"]).req(),
                    f("day", "Day of month", Integer).range(1, 31),
                    f("starts_on", "Starts", Date).req(),
                    f("ends_on", "Ends", Date).expiry(),
                    f("next_on", "Next invoice", Date),
                    f("due_days", "Days to pay", Integer).range(0, 365),
                ],
                doc_totals(),
            ]
            .concat(),
        ),
        ty(
            "consent",
            "Consent record",
            "Consent records",
            "shield-check",
            "subject",
            vec![
                f("subject", "Address", Text).req(),
                f("person", "Person", Relation).to(&["person", "customer", "lead"]),
                f("scope", "For", Text).req(),
                f("decision", "Decision", Select).opts(&["granted", "withdrawn", "opted_out"]).req(),
                f("wording_digest", "Digest of the words shown", Text),
                f("evidence", "Evidence", Text),
                f("source", "How it was given", Text),
                f("valid_until", "Valid until", Date).expiry(),
            ],
        ),
    ];
    for t in &mut out {
        if MANAGED.contains(&t.name.as_str()) {
            t.managed = true;
            t.states = crate::money::machines::states_for(&t.name);
        }
        if t.name == "document_file" {
            // Which file is the paper of an issued document is the money module's word alone: if anyone
            // else could make or change one, they could call any file "kept" or name a stranger's file as the paper.
            t.managed_by = Some("money".into());
            t.change_with = Some("money.document_file".into());
        }
        if t.name == "consent" {
            // The outreach module keeps the consent ledger and projects it here.
            t.managed_by = Some("outreach".into());
            t.change_with = Some("consent.record".into());
        }
    }
    out
}

/// Check a definition on its own: keys, kinds, machine, actions.
pub fn check(t: &TypeDef, known_types: &[String]) -> Result<()> {
    if !valid_key(&t.name) {
        return Err(Error::invalid(
            "A type name uses lower case letters, digits and underscores, starting with a letter.",
        ));
    }
    if t.title.trim().is_empty() || t.plural.trim().is_empty() {
        return Err(Error::invalid("Give the type a name people will read, in singular and plural."));
    }
    let mut seen = std::collections::BTreeSet::new();
    for f in &t.fields {
        if !valid_key(&f.key) || RESERVED.contains(&f.key.as_str()) {
            return Err(Error::invalid(format!("\"{}\" cannot be used as a field key.", f.key)).recovery(
                "Use lower case letters, digits and underscores, and avoid id, title, state and version.",
            ));
        }
        if !seen.insert(&f.key) {
            return Err(Error::invalid(format!("The field \"{}\" appears twice.", f.key)));
        }
        if f.kind == Computed && f.formula.is_none() {
            return Err(Error::invalid(format!("The computed field \"{}\" needs a formula.", f.title)));
        }
        if f.kind == Relation {
            for to in &f.to {
                if !known_types.contains(to) && to != &t.name {
                    return Err(Error::invalid(format!(
                        "\"{}\" points at a type that does not exist: {to}.",
                        f.title
                    )));
                }
            }
        }
        if let (Some(a), Some(b)) = (f.min, f.max)
            && a > b
        {
            return Err(Error::invalid(format!("\"{}\" has a smallest value above its largest.", f.title)));
        }
    }
    let tf = t.field(&t.title_field).ok_or_else(|| {
        Error::invalid(format!("The title field \"{}\" is not one of the fields.", t.title_field))
    })?;
    if !matches!(tf.kind, Text | Email | Phone | Url | Select | Computed) {
        return Err(Error::invalid("The title field must be text."));
    }
    if let Some(m) = &t.states {
        let problems = m.info(&t.name).audit();
        if !problems.is_empty() {
            return Err(Error::invalid("That lifecycle has gaps.").recovery(problems.join("; ")));
        }
        for tr in &m.transitions {
            if !m.states.iter().any(|s| s.name == tr.from) || !m.states.iter().any(|s| s.name == tr.to) {
                return Err(Error::invalid(format!(
                    "A step goes to or from a state that is not listed: {} to {}.",
                    tr.from, tr.to
                )));
            }
            if !valid_key(&tr.event) {
                return Err(Error::invalid(format!("\"{}\" cannot be used as a step name.", tr.event)));
            }
        }
    }
    for a in &t.actions {
        if !valid_key(&a.name) || !a.op.contains('.') {
            return Err(Error::invalid(format!(
                "The action \"{}\" needs a simple name and an operation such as money.invoice_create.",
                a.title
            )));
        }
    }
    Ok(())
}

pub fn builtin(name: &str) -> Option<TypeDef> {
    builtins().into_iter().find(|t| t.name == name)
}

fn stored(c: &Connection, ws: &str, name: &str) -> Result<Option<TypeDef>> {
    let row: Option<(String, u32, Option<i64>)> = c
        .query_row(
            "SELECT def, version, agent_links->>'$.archived_at' FROM object_types WHERE workspace_id=? AND name=?",
            params![ws, name],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    row.map(|(d, v, archived_at)| {
        let mut t: TypeDef = serde_json::from_str(&d)?;
        t.version = v;
        // Catalog membership travels with the links, independently of schema revisions.
        t.table_archived_at = t.schema_agent_id.as_ref().and(archived_at);
        // Only live links for the calling agent can supply this hint.
        t.shared_with_me = None;
        Ok(t)
    })
    .transpose()
}

/// A built-in type with the owner's extensions laid over it. Code wins for built-in fields, so a
/// newer Chausar can add built-in fields without losing the owner's own.
fn overlay(base: TypeDef, ext: TypeDef) -> TypeDef {
    let mut out = base.clone();
    out.title = ext.title;
    out.plural = ext.plural;
    out.icon = ext.icon.or(base.icon);
    out.version = ext.version;
    for a in ext.actions {
        if !out.actions.iter().any(|b| b.name == a.name) {
            out.actions.push(a);
        }
    }
    for f in ext.fields {
        match out.fields.iter_mut().find(|b| b.key == f.key) {
            Some(b) => {
                b.title = f.title;
                b.help = f.help.or(b.help.take());
                b.important = f.important || b.important;
                if !b.required {
                    b.required = f.required;
                }
            }
            None => out.fields.push(f),
        }
    }
    if !out.managed
        && let Some(s) = ext.states
    {
        out.states = Some(s);
    }
    out
}
pub fn get(c: &Connection, ws: &str, name: &str) -> Result<TypeDef> {
    let saved = stored(c, ws, name)?;
    match (builtin(name), saved) {
        (Some(b), Some(s)) => Ok(overlay(b, s)),
        (Some(b), None) => Ok(b),
        (None, Some(s)) => Ok(s),
        (None, None) => Err(Error::not_found("type", name)
            .recovery("Use objects.types to see what exists, or objects.type_save to make a new type.")),
    }
}

pub fn list(c: &Connection, ws: &str) -> Result<Vec<TypeDef>> {
    let mut names: Vec<String> = builtins().into_iter().map(|t| t.name).collect();
    let mut q = c.prepare_cached("SELECT name FROM object_types WHERE workspace_id=? ORDER BY name")?;
    for n in q.query_map([ws], |r| r.get::<_, String>(0))? {
        let n = n?;
        if !names.contains(&n) {
            names.push(n);
        }
    }
    names.iter().map(|n| get(c, ws, n)).collect()
}

/// Never trust the supplied origin or any proposed owner ID. Check this before approval and
/// again in the writing transaction so two creators racing for the same name cannot take over.
pub fn schema_agent(actor: &Actor, i: &TypeSave, old: Option<&TypeDef>) -> Result<Option<String>> {
    let owner = old.and_then(|t| t.schema_agent_id.as_ref());
    if owner.is_some() || i.agent_owned {
        if i.managed_by.is_some() || i.change_with.is_some() {
            return Err(Error::invalid("An agent table cannot belong to a module."));
        }
        if let Some(id) = owner {
            if !matches!(actor, Actor::Owner)
                && !matches!(actor, Actor::Agent {agent_id, ..} if agent_id == id)
            {
                return Err(Error::new(
                    Code::Denied,
                    "Only the agent that made this table or the workspace owner can change its fields.",
                ));
            }
            if old.is_some_and(|t| t.table_archived_at.is_some()) {
                return Err(Error::conflict("Restore this table before changing its fields."));
            }
            if i.version.is_none() {
                return Err(Error::conflict(
                    "Open the latest version of this table before changing its fields.",
                ));
            }
            return Ok(Some(id.clone()));
        }
        if old.is_some() {
            return Err(Error::conflict("An agent can only take charge of a new table. Choose a new name."));
        }
        let Actor::Agent { agent_id, .. } = actor else {
            return Err(Error::new(Code::Denied, "Ask the agent to create its own table."));
        };
        return Ok(Some(agent_id.clone()));
    }
    Ok(None)
}

/// How a saved type differs from what is there, and whether existing objects survive it.
pub fn save(tx: &chausar_kernel::Tx, ws: &str, i: TypeSave, actor: &Actor) -> Result<TypeDef> {
    save_checked(tx, ws, i, actor, |_, _, _| Ok(()))
}

pub(crate) fn save_checked(
    tx: &chausar_kernel::Tx,
    ws: &str,
    i: TypeSave,
    actor: &Actor,
    check_changes: impl FnOnce(Option<&TypeDef>, &TypeDef, &[(String, Value)]) -> Result<()>,
) -> Result<TypeDef> {
    let known: Vec<String> = list(tx, ws)?.into_iter().map(|t| t.name).chain([i.name.clone()]).collect();
    let base = builtin(&i.name);
    let old = match get(tx, ws, &i.name) {
        Ok(t) => Some(t),
        Err(e) if e.code == chausar_kernel::Code::NotFound => None,
        Err(e) => return Err(e),
    };
    let schema_agent_id = schema_agent(actor, &i, old.as_ref())?;
    let current_version = stored(tx, ws, &i.name)?.map_or(0, |t| t.version);
    if let Some(v) = i.version
        && v != current_version
    {
        return Err(Error::conflict("Someone changed this type while you were editing it.")
            .recovery("Open it again to see the latest version, then make your change."));
    }
    let mut next = TypeDef {
        name: i.name.clone(),
        title: i.title,
        plural: i.plural,
        icon: i.icon,
        fields: i.fields,
        states: i.states,
        actions: i.actions,
        title_field: i.title_field,
        origin: schema_agent_id
            .as_ref()
            .map(|id| format!("agent:{id}"))
            .or(i.origin)
            .or_else(|| Some("owner".into())),
        schema_agent_id,
        table_archived_at: None,
        shared_with_me: None,
        builtin: base.is_some(),
        managed: base.as_ref().is_some_and(|b| b.managed),
        managed_by: base
            .as_ref()
            .and_then(|b| b.managed_by.clone())
            .or(i.managed_by.filter(|m| !m.trim().is_empty())),
        change_with: base
            .as_ref()
            .and_then(|b| b.change_with.clone())
            .or(i.change_with.filter(|m| m.contains('.'))),
        version: current_version + 1,
    };
    for f in &mut next.fields {
        if f.origin.is_none() {
            f.origin = next.origin.clone();
        }
    }
    if let Some(b) = &base {
        for bf in &b.fields {
            match next.fields.iter().find(|f| f.key == bf.key) {
                Some(f) if f.kind != bf.kind || f.removed => {
                    return Err(Error::invalid(format!("\"{}\" is built in and keeps its kind.", bf.title))
                        .recovery("Add a new field instead."));
                }
                Some(_) => {}
                None => next.fields.push(bf.clone()),
            }
        }
        if b.managed {
            next.states = b.states.clone();
        }
        next.title_field = b.title_field.clone();
    }
    // Fields that disappeared are hidden, not dropped, so their values stay with the objects.
    if let Some(o) = &old {
        for of in &o.fields {
            if !next.fields.iter().any(|f| f.key == of.key) {
                let mut hidden = of.clone();
                hidden.removed = true;
                next.fields.push(hidden);
            }
        }
    }
    check(&next, &known)?;
    let count: i64 = tx.query_row(
        "SELECT count(*) FROM objects WHERE workspace_id=? AND type=? AND merged_into IS NULL",
        params![ws, next.name],
        |r| r.get(0),
    )?;
    let mut backfill: Vec<(String, Value)> = Vec::new();
    if let (Some(o), true) = (&old, count > 0) {
        for f in next.live_fields() {
            match o.fields.iter().find(|x| x.key == f.key && !x.removed) {
                Some(of) if of.kind != f.kind => {
                    let bad = crate::objects::incompatible(tx, ws, &next.name, f)?;
                    if bad > 0 {
                        return Err(Error::conflict(format!(
                            "{bad} saved {} have values in \"{}\" that are not a valid {:?}.",
                            next.plural.to_lowercase(),
                            f.title,
                            f.kind
                        ))
                        .recovery("Fix or clear those values first, or add a new field with the new kind."));
                    }
                }
                Some(of) if f.required && !of.required => {
                    let Some(d) = &f.default else {
                        return Err(Error::invalid(format!(
                            "\"{}\" is now required: give it a default for the {count} that exist.",
                            f.title
                        )));
                    };
                    backfill.push((f.key.clone(), d.clone()));
                }
                None if f.required => {
                    let Some(d) = &f.default else {
                        return Err(Error::invalid(format!(
                            "\"{}\" is required: give it a default for the {count} that exist.",
                            f.title
                        )));
                    };
                    backfill.push((f.key.clone(), d.clone()));
                }
                _ => {}
            }
        }
        if let (Some(os), ns) = (&o.states, &next.states) {
            let mut q = tx.prepare(
                "SELECT DISTINCT state FROM objects WHERE workspace_id=? AND type=? AND state IS NOT NULL",
            )?;
            let used: Vec<String> =
                q.query_map(params![ws, next.name], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
            for s in used {
                if !ns.as_ref().is_some_and(|n| n.states.iter().any(|x| x.name == s)) {
                    let title = os.states.iter().find(|x| x.name == s).map_or(s.clone(), |x| x.name.clone());
                    return Err(Error::conflict(format!(
                        "Some {} are still in the state \"{title}\".",
                        next.plural.to_lowercase()
                    ))
                    .recovery("Move them to another state before removing it."));
                }
            }
        }
    }
    check_changes(old.as_ref(), &next, &backfill)?;
    let mut stored_def = next.clone();
    stored_def.version = 0;
    let def = serde_json::to_string(&stored_def)?;
    tx.execute(
        "INSERT INTO object_types(workspace_id,name,def,version,origin,created_at,updated_at) VALUES(?1,?2,?3,?4,?5,?6,?6)
         ON CONFLICT(workspace_id,name) DO UPDATE SET def=?3, version=?4, origin=?5, updated_at=?6",
        params![ws, next.name, def, next.version, next.origin, tx.now],
    )?;
    tx.execute(
        "INSERT INTO object_type_versions(workspace_id,name,version,def,actor,at) VALUES(?,?,?,?,?,?)",
        params![ws, next.name, next.version, def, actor.to_string(), tx.now],
    )?;
    ensure_indexes(tx, &next)?;
    for (key, value) in backfill {
        crate::objects::backfill(tx, ws, &next, &key, &value)?;
    }
    tx.emit(chausar_kernel::NewEvent::new(
        ws,
        "object_types",
        "updated",
        &next.name,
        serde_json::json!({"version": next.version}),
    ))?;
    get(tx, ws, &next.name)
}

/// The JSON path of a stored field, as a SQL literal. Keys are checked by `valid_key` first, so
/// nothing from outside reaches the SQL text.
pub fn json_path(key: &str, money_part: Option<&str>) -> String {
    debug_assert!(valid_key(key));
    match money_part {
        Some(p) => format!("'$.{key}.{p}'"),
        None => format!("'$.{key}'"),
    }
}

/// One expression index per indexed field key, shared by every type that has that key.
pub fn ensure_indexes(c: &Connection, t: &TypeDef) -> Result<()> {
    for f in t.live_fields() {
        if !(f.kind.indexed() || f.indexed || f.unique) || !valid_key(&f.key) {
            continue;
        }
        if f.kind == Relation && f.cardinality == Cardinality::Many {
            continue;
        }
        let (name, path) = if f.kind == Money {
            (format!("objx_{}_minor", f.key), json_path(&f.key, Some("minor")))
        } else {
            (format!("objx_{}", f.key), json_path(&f.key, None))
        };
        c.execute_batch(&format!(
            "CREATE INDEX IF NOT EXISTS {name} ON objects(workspace_id, type, json_extract(fields, {path}))"
        ))?;
    }
    Ok(())
}
