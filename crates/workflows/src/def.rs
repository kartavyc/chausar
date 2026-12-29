//! A workflow as data. This shape is what the editor, agents, playbooks and the executor share.

use crate::schedule::Schedule;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Map, Value};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
#[schemars(rename = "WorkflowDefinition")]
pub struct Definition {
    pub nodes: Vec<Node>,
    pub edges: Vec<Edge>,
    /// The form shown when someone starts it by hand. Values arrive as `{{ trigger.<id> }}`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub inputs: Vec<Field>,
    pub settings: Settings,
}
impl Definition {
    pub fn node(&self, id: &str) -> Option<&Node> {
        self.nodes.iter().find(|n| n.id == id)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "WorkflowNode")]
pub struct Node {
    /// Lowercase letters, digits and underscores. Used in `{{ nodes.<id>.output }}`.
    pub id: String,
    pub kind: Kind,
    #[serde(default)]
    pub title: String,
    /// Depends on the kind; see the `*Config` types.
    #[serde(default)]
    pub config: Map<String, Value>,
    #[serde(default)]
    pub position: Position,
    /// What happens when this step fails. `stop` unless set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on_error: Option<OnError>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retry: Option<Retry>,
    /// Give up after this long. Steps that send, publish or spend use the tool's own limit instead,
    /// because stopping to listen would leave us not knowing whether it happened.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_secs: Option<u32>,
    /// When several paths lead here. `all` unless set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub join: Option<Join>,
    /// A note for people.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Skip this step and close its outgoing paths in runs of this version.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub paused: bool,
}
impl Node {
    /// What to call it on screen.
    pub fn label(&self) -> &str {
        if self.title.trim().is_empty() { self.kind.title() } else { self.title.trim() }
    }
    pub fn config<T: DeserializeOwned>(&self) -> Result<T, ConfigError> {
        serde_json::from_value(Value::Object(self.config.clone())).map_err(|e| ConfigError(e.to_string()))
    }
    pub fn on_error(&self) -> OnError {
        self.on_error.unwrap_or_default()
    }
    pub fn join(&self) -> Join {
        self.join.unwrap_or_default()
    }
}
#[derive(Debug)]
pub struct ConfigError(pub String);

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
#[schemars(rename = "NodePosition")]
pub struct Position {
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "WorkflowEdge")]
pub struct Edge {
    pub from: String,
    /// Which way out: `yes` or `no`, a case or choice id, `item` or `done` of a loop, `timeout`,
    /// `error`. Left out for the ordinary way on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<String>,
    pub to: String,
    /// The kind of value the steps exchange through their settings. Omitted for ordering alone.
    #[serde(default, rename = "type", skip_serializing_if = "Option::is_none")]
    pub data_type: Option<DataPortType>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "WorkflowDataPortType")]
pub enum DataPortType {
    Text,
    Image,
    File,
}
/// The ordinary way out of a step.
pub const OUT: &str = "out";
impl Edge {
    pub fn port(&self) -> &str {
        self.port.as_deref().unwrap_or(OUT)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "NodeKind")]
pub enum Kind {
    Trigger,
    Agent,
    Model,
    Tool,
    Condition,
    Switch,
    Each,
    Wait,
    Human,
    Transform,
    Workflow,
    Browser,
    Computer,
    Media,
    Http,
    Code,
    End,
}
impl Kind {
    pub const ALL: [Kind; 17] = [
        Kind::Trigger,
        Kind::Agent,
        Kind::Model,
        Kind::Tool,
        Kind::Condition,
        Kind::Switch,
        Kind::Each,
        Kind::Wait,
        Kind::Human,
        Kind::Transform,
        Kind::Workflow,
        Kind::Browser,
        Kind::Computer,
        Kind::Media,
        Kind::Http,
        Kind::Code,
        Kind::End,
    ];
    pub fn title(self) -> &'static str {
        match self {
            Kind::Trigger => "Start",
            Kind::Agent => "Ask an agent",
            Kind::Model => "Think it through",
            Kind::Tool => "Use a tool",
            Kind::Condition => "Yes or no",
            Kind::Switch => "Choose a path",
            Kind::Each => "Repeat",
            Kind::Wait => "Wait",
            Kind::Human => "Ask a person",
            Kind::Transform => "Prepare data",
            Kind::Workflow => "Run a workflow",
            Kind::Browser => "Use the browser",
            Kind::Computer => "Use an app",
            Kind::Media => "Make media",
            Kind::Http => "Call a web address",
            Kind::Code => "Run code",
            Kind::End => "Finish",
        }
    }
    pub fn about(self) -> &'static str {
        match self {
            Kind::Trigger => {
                "What sets it off: by hand, on a schedule, a webhook, a change to a record, a message or an event."
            }
            Kind::Agent => {
                "Give one of your agents a piece of work. It can use its tools, and can answer in fields you choose."
            }
            Kind::Model => {
                "Read, write, sort or summarise with a model. It only thinks; it cannot use tools."
            }
            Kind::Tool => "Do one exact thing with any Chausar operation or connected app.",
            Kind::Condition => "Check something and go one way or the other.",
            Kind::Switch => "Go down one of several paths, depending on a value.",
            Kind::Each => "Do the steps inside once for every item in a list, or until something is true.",
            Kind::Wait => "Pause for a time, until a moment, or until something happens.",
            Kind::Human => "Ask a person a question, with choices or a short form, and wait for the answer.",
            Kind::Transform => "Pick, rename, combine or reshape values for the next steps.",
            Kind::Workflow => "Run another workflow and use its result.",
            Kind::Browser => "Open pages, read them and act on them in the Chausar browser.",
            Kind::Computer => "Work in an app on this computer.",
            Kind::Media => "Create or edit images, video and sound.",
            Kind::Http => "Fetch from or send to a web address.",
            Kind::Code => "A little JavaScript with no access to files, the internet or Chausar.",
            Kind::End => "End here with a result.",
        }
    }
    /// The operations area this kind must stay inside, if it is a tool call in disguise.
    pub fn area(self) -> Option<&'static str> {
        match self {
            Kind::Browser => Some("browser"),
            Kind::Computer => Some("computer"),
            Kind::Media => Some("content"),
            _ => None,
        }
    }
    pub fn is_tool(self) -> bool {
        self == Kind::Tool || self.area().is_some()
    }
    pub fn as_str(self) -> String {
        chausar_kernel::enum_str(&self).unwrap_or_default()
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "OnNodeError")]
pub enum OnError {
    /// The run fails. It can be fixed and continued from here.
    #[default]
    Stop,
    /// Carry on as if it had finished; its output is `{error}`.
    Continue,
    /// Take the path drawn from `error`.
    Branch,
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "NodeJoin")]
pub enum Join {
    /// Wait for every path that is still coming.
    #[default]
    All,
    /// Go as soon as the first one arrives.
    Any,
}
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "NodeRetry")]
pub struct Retry {
    /// Tries in total, including the first.
    pub attempts: u32,
    /// Pause before the second try; each later pause doubles. 5 unless set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delay_secs: Option<u32>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
#[schemars(rename = "WorkflowSettings")]
pub struct Settings {
    /// At most this many unfinished runs at the same time, waiting ones included. Unless set there is
    /// only a safety limit on how many work at once, and runs that wait do not count.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_running: Option<u32>,
    /// What to do with a new run when that many are going. They queue unless set to `skip`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub when_busy: Option<WhenBusy>,
    /// Stop a run that has been going this long, waits included.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timeout_minutes: Option<u32>,
    /// IANA time zone for waits and dates. The workspace's unless set.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timezone: Option<String>,
    /// Fixed values any step may use, as `{{ settings.<name> }}`. A playbook keeps the id of its
    /// installation here.
    #[serde(skip_serializing_if = "Map::is_empty")]
    pub values: Map<String, Value>,
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum WhenBusy {
    #[default]
    Queue,
    Skip,
}

/// One value a person fills in, or one value we want back from a model.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "WorkflowField")]
pub struct Field {
    pub id: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub kind: FieldKind,
    #[serde(default)]
    pub required: bool,
    /// For `choice` and `choices`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub help: Option<String>,
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "WorkflowFieldKind")]
pub enum FieldKind {
    #[default]
    Text,
    LongText,
    Number,
    Integer,
    YesNo,
    Choice,
    Choices,
    Date,
    DateTime,
    /// A file id from the workspace.
    File,
    /// A list of texts.
    List,
}

/// A single selected mailbox. Signing in under another account must not retarget the workflow.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct InboxAccountFilter {
    pub connection_id: String,
    pub account_id: String,
}

/// What sets a workflow off.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "on", rename_all = "snake_case")]
pub enum TriggerConfig {
    /// Someone presses run, or another workflow or agent starts it.
    Manual {},
    Schedule {
        schedule: Schedule,
        #[serde(default)]
        catch_up: CatchUp,
        /// Automatic starts only. Older workflows retain their original overlap rules.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        skip_if_running: bool,
    },
    /// A call to this workflow's own web address.
    Webhook {
        #[serde(default)]
        check: HookCheck,
        /// Where a sender puts the id of a delivery, for example `{{ trigger.body.id }}`. The usual
        /// headers are tried when this is empty.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        dedupe: Option<String>,
        /// Exact comparisons against the signed body, before starting a run.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        only: Vec<HookFilter>,
    },
    /// A record was created or changed.
    Object {
        #[serde(rename = "type")]
        object_type: String,
        /// Any of `created updated state linked archived`. `created` unless set.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        change: Vec<String>,
        /// Only when the record matches all of these.
        #[serde(default, rename = "where", skip_serializing_if = "Vec::is_empty")]
        filter: Vec<Match>,
    },
    /// A message arrived in the inbox.
    Message {
        /// Connector id, or any_email for Gmail, Outlook and IMAP inboxes.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        channel: Option<String>,
        /// Part of the sender's address or chat identifier.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from: Option<String>,
        /// A full address or chat identifier, or @domain for an exact email domain.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sender: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mailbox: Option<InboxAccountFilter>,
        /// An exact address or alias on this mailbox. Requires an independently
        /// authenticated sender and one explicitly chosen agent.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bot_address: Option<String>,
        /// Exact provider folder or Gmail label ID within the selected mailbox at arrival.
        /// Omit for all incoming mail. An empty ID needs a new choice after sharing.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        folder_id: Option<String>,
        /// Literal words in the subject, regardless of case.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        subject: Option<String>,
        /// Present, absent or either when omitted.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        has_files: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        contains: Option<String>,
    },
    /// Anything in the event log.
    Event {
        topic: String,
        #[serde(default, rename = "event", skip_serializing_if = "Option::is_none")]
        event_kind: Option<String>,
        #[serde(default, rename = "where", skip_serializing_if = "Vec::is_empty")]
        filter: Vec<Match>,
    },
}

/// What to do about times that passed while Chausar was not running.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CatchUp {
    /// Run once for all of them, as soon as possible.
    #[default]
    Once,
    /// Forget them and wait for the next time.
    Skip,
    /// Run each one, at most the latest 24.
    Each,
}

/// Match a JSON scalar. A missing field never matches, even when the expected value is null.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HookFilter {
    /// Dot-separated object keys or a JSON Pointer starting with /, e.g. /items/0/sku.
    pub path: String,
    #[schemars(schema_with = "hook_scalar")]
    pub equals: Value,
}

fn hook_scalar(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({"type": ["string", "number", "boolean", "null"]})
}

/// How a web call proves it may start the workflow.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum HookCheck {
    /// The secret itself, in `Authorization: Bearer` or `X-Chausar-Secret`.
    #[default]
    Secret,
    /// HMAC-SHA256 of `{timestamp}.{body}` in `X-Chausar-Signature: t=...,v1=...`. Stripe signs the
    /// same way in `Stripe-Signature`.
    Signature,
    /// HMAC-SHA256 of the body in `X-Hub-Signature-256`, as GitHub and many others do.
    BodySignature,
}

/// `field op value`, the same comparisons `objects.query` uses. Every one in a list must hold.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "FieldMatch")]
pub struct Match {
    /// Path inside the record or event data, for example `fields.status`.
    pub field: String,
    #[serde(default)]
    pub op: Compare,
    #[serde(default)]
    pub value: Value,
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "CompareOp")]
pub enum Compare {
    #[default]
    Eq,
    Ne,
    Gt,
    Gte,
    Lt,
    Lte,
    Contains,
    NotContains,
    In,
    Empty,
    NotEmpty,
    IsTrue,
    IsFalse,
    /// The date is at most this many days from now, either way.
    WithinDays,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AgentConfig {
    /// Owner-reviewed account for this scheduled agent step in its own work chat.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step_ai: Option<chausar_kernel::check_in::CheckInChoice>,
    /// The workspace's lead agent unless set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_id: Option<String>,
    pub prompt: String,
    /// Ask for these values back. They arrive as `{{ nodes.<id>.output.data.<field> }}`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub answer: Vec<Field>,
    /// Material to work from, kept apart from the instructions because it may come from outside.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conversation_id: Option<String>,
    /// Most it may cost, in millionths of a US dollar.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub budget_micros: Option<u64>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ToolConfig {
    /// `area.verb`, such as `objects.create` or `gmail.send`.
    pub tool: String,
    #[serde(default)]
    pub input: Map<String, Value>,
}
/// One check. `value` and `to` may use `{{ }}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "CheckRule")]
pub struct Rule {
    pub value: Value,
    #[serde(default)]
    pub op: Compare,
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub to: Value,
}
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct ConditionConfig {
    pub rules: Vec<Rule>,
    /// Whether all rules must hold, or any one. `all` unless set.
    #[serde(rename = "match")]
    pub needs: Needs,
    /// Instead of rules: an expression such as `nodes.total.output > 100`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expression: Option<String>,
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "CheckNeeds")]
pub enum Needs {
    #[default]
    All,
    Any,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SwitchConfig {
    pub value: Value,
    /// Tried in order; the first that fits wins. The way out is the case's id, or `other`.
    pub cases: Vec<Case>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "SwitchCase")]
pub struct Case {
    pub id: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub op: Compare,
    #[serde(default)]
    pub to: Value,
}
/// The steps inside are the ones drawn from `item`; what follows is drawn from `done`. Inside,
/// `{{ item }}` is the current item and `{{ index }}` counts from 0.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct EachConfig {
    /// A list, usually `{{ nodes.<id>.output.<list> }}`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub items: Option<Value>,
    /// Instead of a list: repeat until this holds. Checked after every round, where `{{ item }}` is
    /// that round's result.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub until: Option<ConditionConfig>,
    /// Most rounds. 1000 for lists and 10 for `until`, unless set.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max: Option<u32>,
    /// Items worked on at the same time, up to 20. One after another unless set.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub concurrency: Option<u32>,
    /// When one item fails: `stop` the run, or `continue` with the others. `stop` unless set.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub on_item_error: Option<OnItemError>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum OnItemError {
    Stop,
    Continue,
}
/// Exactly one of `for`, `until` and `event`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct WaitConfig {
    /// `30m`, `2h`, `3d` or `1w`.
    #[serde(rename = "for", skip_serializing_if = "Option::is_none")]
    pub duration: Option<String>,
    /// A date and time, local to the workspace unless it names an offset.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub until: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub event: Option<EventMatch>,
    /// With `event`: stop waiting after this long and take the `timeout` path.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timeout: Option<String>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct EventMatch {
    pub topic: String,
    #[serde(default, rename = "event", skip_serializing_if = "Option::is_none")]
    pub event_kind: Option<String>,
    /// Only about this record, thread or run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entity_id: Option<String>,
    #[serde(default, rename = "where", skip_serializing_if = "Vec::is_empty")]
    pub filter: Vec<Match>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HumanConfig {
    pub question: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub details: Option<String>,
    /// Buttons. Each can have its own path, named by its id.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub choices: Vec<Choice>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<Field>,
    /// Stop waiting after this long, for example `2d`, and take the `timeout` path or fail.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deadline: Option<String>,
}
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "HumanChoice")]
pub struct Choice {
    pub id: String,
    #[serde(default)]
    pub label: String,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TransformConfig {
    /// An object, list or text whose `{{ }}` parts are filled in.
    pub value: Value,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SubworkflowConfig {
    pub workflow_id: String,
    #[serde(default)]
    pub input: Map<String, Value>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HttpConfig {
    #[serde(default)]
    pub method: Method,
    pub url: String,
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    pub query: Map<String, Value>,
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    pub headers: Map<String, Value>,
    /// Header name to the name of a saved web secret. The secret itself is never in a definition.
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    pub secrets: Map<String, Value>,
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub body: Value,
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "UPPERCASE")]
#[schemars(rename = "HttpMethod")]
pub enum Method {
    #[default]
    Get,
    Post,
    Put,
    Patch,
    Delete,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CodeConfig {
    /// The body of a JavaScript function that gets `input` and returns the result.
    pub code: String,
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub input: Value,
}
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct EndConfig {
    /// What the run hands back.
    #[serde(skip_serializing_if = "Value::is_null")]
    pub result: Value,
    /// End as a failure, with `message` as the reason.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub failed: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

/// The ways out of a step, in the order to draw them.
pub fn ports(n: &Node) -> Vec<Port> {
    let port = |id: &str, label: &str| Port { id: id.into(), label: label.into() };
    let mut out = match n.kind {
        Kind::End => vec![],
        Kind::Condition => vec![port("yes", "Yes"), port("no", "No")],
        Kind::Switch => {
            let cases = n.config::<SwitchConfig>().map(|c| c.cases).unwrap_or_default();
            let mut v: Vec<Port> = cases
                .iter()
                .map(|c| port(&c.id, if c.label.is_empty() { &c.id } else { &c.label }))
                .collect();
            v.push(port("other", "Anything else"));
            v
        }
        Kind::Each => vec![port("item", "For each"), port("done", "After all")],
        Kind::Human => {
            let c = n.config::<HumanConfig>().ok();
            let mut v: Vec<Port> = c
                .iter()
                .flat_map(|c| &c.choices)
                .map(|c| port(&c.id, if c.label.is_empty() { &c.id } else { &c.label }))
                .collect();
            if v.is_empty() {
                v.push(port(OUT, ""));
            }
            if c.is_some_and(|c| c.deadline.is_some()) {
                v.push(port("timeout", "No answer"));
            }
            v
        }
        Kind::Wait => {
            let timed = n.config::<WaitConfig>().is_ok_and(|c| c.event.is_some() && c.timeout.is_some());
            let mut v = vec![port(OUT, "")];
            if timed {
                v.push(port("timeout", "Nothing came"));
            }
            v
        }
        _ => vec![port(OUT, "")],
    };
    if n.on_error() == OnError::Branch {
        out.push(port("error", "If it fails"));
    }
    out
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "NodePort")]
pub struct Port {
    pub id: String,
    pub label: String,
}
