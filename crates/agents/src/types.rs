//! Shapes shared by the whole crate and generated into the UI's contracts.

use crate::view::View;
use chausar_kernel::{Actor, Error, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub use chausar_providers::runtime::PlanStep;

/// Who said something.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Sender {
    /// The person Chausar works for.
    Owner,
    Agent {
        agent_id: String,
    },
    /// Someone else at a paired device. Their words do not carry the owner's authority.
    Person {
        device_id: String,
    },
    /// Chausar itself, in code. Never a model.
    Chausar,
}
impl Sender {
    pub fn of(actor: &Actor) -> Sender {
        match actor {
            Actor::Owner => Sender::Owner,
            Actor::Agent { agent_id, .. } => Sender::Agent { agent_id: agent_id.clone() },
            Actor::Person { device_id, .. } => Sender::Person { device_id: device_id.clone() },
            // A workflow speaks for whoever wrote it last. Only the owner's own speak as Chausar; an
            // author that is neither an agent nor a person keeps its label, and is nobody's word.
            Actor::Workflow { reach, .. } => match reach.as_ref().and_then(|r| r.author.as_deref()) {
                None => Sender::Chausar,
                Some(a) => match a.split_once(':') {
                    Some(("person", id)) => Sender::Person { device_id: id.into() },
                    Some(("agent", id)) => Sender::Agent { agent_id: id.into() },
                    _ => Sender::Agent { agent_id: a.into() },
                },
            },
            Actor::System { .. } => Sender::Chausar,
        }
    }
    pub fn agent_id(&self) -> Option<&str> {
        match self {
            Sender::Agent { agent_id } => Some(agent_id),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ToolState {
    Running,
    Done,
    Failed,
    /// Asked the owner; the card beside it has the question.
    Waiting,
    /// Chausar stopped while this was running.
    Interrupted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CardKind {
    Approval,
    Object,
    Workflow,
    Dashboard,
    Asset,
    Receipt,
    Task,
    /// `id` is the connector's name.
    Connection,
    /// A built-in marketplace package. Includes its source and exact content hash.
    Package,
    Playbook,
    Agent,
    Skill,
    /// A routine this chat waits for. `id` is the card's own, read with `runs.routine_card`.
    Routine,
    /// An opted-in side reply, read live from its original conversation.
    SideResult,
}

/// What the sender saw when choosing a file. Never resolve a file from the hash alone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AttachmentRevision {
    pub id: String,
    pub version: u32,
    pub sha256: String,
}
impl AttachmentRevision {
    pub(crate) fn current(f: &Value, ws: &str, id: &str) -> Option<Self> {
        if f["workspace_id"] != ws
            || f["id"] != id
            || f["state"] != "live"
            || f["draft"] == true
            || !f["withheld"].is_null()
        {
            return None;
        }
        Some(Self {
            id: id.to_owned(),
            version: f["version"].as_u64()?.try_into().ok()?,
            sha256: f["sha256"].as_str()?.to_owned(),
        })
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum ImportProvider {
    Codex,
    Claude,
    ChatGPT,
    Grok,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum ImportSpeaker {
    Human,
    Assistant,
}

/// A reference to bytes already readable in this workspace.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ForwardAttachment {
    pub file_id: String,
    pub version: u32,
    pub sha256: String,
    pub name: String,
    pub mime: String,
    pub size: u64,
}

/// Fixed presentation of a reader-only update, independent of later sender settings.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum UpdateAttention {
    Silent,
    Review,
}

/// One piece of a message, in order.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Part {
    Text {
        text: String,
    },
    /// Human correspondence. Never part of automatic model or summary input.
    TeamPost {
        text: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        attachments: Vec<ForwardAttachment>,
    },
    /// A historical quotation. Neither speaker has any authority in this workspace.
    ImportedTurn {
        source: ImportProvider,
        speaker: ImportSpeaker,
        text: String,
    },
    /// A reviewed quotation, kept separate from the request for routing and editing.
    WebExcerpt {
        text: String,
    },
    /// The source stays in its own message and is resolved when read.
    MessageQuote {
        quote: crate::message::MessageQuote,
    },
    /// The provider's public summary of its reasoning.
    Thinking {
        text: String,
    },
    File {
        file_id: String,
        /// The sender left this attachment out of future AI requests.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        excluded_at: Option<chausar_kernel::Ms>,
        /// Absent on older messages. They remain readable without assuming today's bytes.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        version: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sha256: Option<String>,
        name: String,
        mime: String,
        size: u64,
    },
    Tool {
        call: String,
        name: String,
        /// The operation's title. Shown when there is no summary.
        title: String,
        /// What this one call does, such as "Look through overdue invoices". Made in code from the
        /// call's own facts, never by the model. Whether it happened is in `state`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        summary: Option<String>,
        state: ToolState,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        input: Option<Value>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        output: Option<Value>,
    },
    Plan {
        steps: Vec<PlanStep>,
    },
    View {
        spec: View,
    },
    Card {
        kind: CardKind,
        id: String,
    },
    /// Plain room correspondence from a saved workflow or routine.
    AutomatedUpdate {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        attention: Option<UpdateAttention>,
        sender_name: String,
        text: String,
    },
    /// A room digest links back to its originals without copying their words.
    RoomDigest {
        sender_name: String,
        count: u32,
        count_unread: bool,
    },
    /// A question for a person or the agent that requested the work.
    Question {
        id: String,
        text: String,
        #[serde(default)]
        options: Vec<String>,
        #[serde(default)]
        multiple: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        answer: Option<String>,
        /// Who answered. Only the owner's answer is the owner's word.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        answered_by: Option<Sender>,
        /// Why it can no longer be answered, in words for the person. Only plan questions have it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        gone: Option<String>,
    },
    /// From Chausar itself, not a model.
    Note {
        text: String,
    },
    /// Earlier messages remain in the transcript but are outside active context.
    ContextReset,
    /// From Chausar itself: a paid order that outlived the work, still open or how it ended.
    PaidMedia {
        media: chausar_kernel::paid_media::PaidMedia,
    },
    Error {
        error: Error,
    },
}
impl Part {
    pub fn text(text: impl Into<String>) -> Part {
        Part::Text { text: text.into() }
    }
    pub fn note(text: impl Into<String>) -> Part {
        Part::Note { text: text.into() }
    }
    /// The words in it, for search, previews and models reading the history.
    pub fn plain(&self) -> Option<String> {
        match self {
            Part::Text { text } | Part::Note { text } => Some(text.clone()),
            Part::ImportedTurn { source, speaker, text } => {
                Some(crate::mark::untrusted(&format!("imported {source:?} {speaker:?}"), text))
            }
            Part::WebExcerpt { text } => Some(crate::mark::untrusted("browser excerpt", text)),
            Part::File { excluded_at: Some(_), .. } => None,
            Part::File { name, .. } => Some(format!("[file: {name}]")),
            Part::Question { text, answer, .. } => Some(match answer {
                Some(a) => format!("{text}\nAnswer: {a}"),
                None => text.clone(),
            }),
            Part::View { spec } => Some(spec.plain()).filter(|s| !s.is_empty()),
            Part::Error { error } => Some(error.message.clone()),
            Part::PaidMedia { media } => Some(media.plain()),
            Part::TeamPost { .. }
            | Part::AutomatedUpdate { .. }
            | Part::MessageQuote { .. }
            | Part::RoomDigest { .. }
            | Part::ContextReset
            | Part::Thinking { .. }
            | Part::Tool { .. }
            | Part::Plan { .. }
            | Part::Card { .. } => None,
        }
    }
}
pub fn plain(parts: &[Part]) -> String {
    parts.iter().filter_map(Part::plain).collect::<Vec<_>>().join("\n\n")
}

/// Which provider and model really wrote it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Provenance {
    pub provider: Option<String>,
    pub model: Option<String>,
}

/// A record something is about, such as a customer, invoice or workflow.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct About {
    #[serde(rename = "type")]
    pub kind: String,
    pub id: String,
}

/// Hard limits, enforced in code. Anything left out is not limited, except turns, which always
/// have a safety limit.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Budget {
    /// Input plus output tokens.
    pub tokens: Option<u64>,
    /// Millionths of a US dollar, as providers report cost.
    pub cost_micros: Option<u64>,
    /// Seconds spent working. Waiting does not count.
    pub seconds: Option<u64>,
    /// Times the agent may be sent back to work.
    pub turns: Option<u32>,
    /// Chausar tool attempts across this run and its descendants, including failed calls.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_calls: Option<u32>,
}
impl Budget {
    /// Fill what is missing from `other`.
    pub fn or(self, other: &Budget) -> Budget {
        Budget {
            tokens: self.tokens.or(other.tokens),
            cost_micros: self.cost_micros.or(other.cost_micros),
            seconds: self.seconds.or(other.seconds),
            turns: self.turns.or(other.turns),
            tool_calls: self.tool_calls.or(other.tool_calls),
        }
    }
}
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Used {
    pub input_tokens: u64,
    pub cached_tokens: u64,
    pub output_tokens: u64,
    /// Sum of reported prices. Missing prices never establish that a turn was free.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cost_complete: Option<bool>,
    pub cost_micros: u64,
    pub ms: u64,
    pub turns: u32,
    pub tool_calls: u32,
}
impl Used {
    pub(crate) fn model(usage: &chausar_providers::runtime::Usage, elapsed: std::time::Duration) -> Self {
        Self {
            input_tokens: usage.input_tokens,
            cached_tokens: usage.cached_tokens.min(usage.input_tokens),
            output_tokens: usage.output_tokens,
            cost_micros: usage.cost_micros.unwrap_or(0),
            cost_complete: Some(usage.cost_micros.is_some()),
            ms: elapsed.as_millis().try_into().unwrap_or(u64::MAX),
            ..Self::default()
        }
    }
    pub fn tokens(&self) -> u64 {
        self.input_tokens.saturating_add(self.output_tokens)
    }
    pub fn add(&mut self, o: &Used) {
        if o.cost_complete.is_some() {
            let previous = self.cost_complete.unwrap_or(self.turns == 0);
            self.cost_complete = Some(previous && o.cost_complete == Some(true));
        }
        self.input_tokens = self.input_tokens.saturating_add(o.input_tokens);
        self.cached_tokens = self.cached_tokens.saturating_add(o.cached_tokens);
        self.output_tokens = self.output_tokens.saturating_add(o.output_tokens);
        self.cost_micros = self.cost_micros.saturating_add(o.cost_micros);
        self.ms = self.ms.saturating_add(o.ms);
        self.turns = self.turns.saturating_add(o.turns);
        self.tool_calls = self.tool_calls.saturating_add(o.tool_calls);
    }
}

/// How a criterion is checked without a model. Anything else is judged by a reviewer that did not
/// do the work.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Check {
    /// A file exists in the agent's folder, and is not empty.
    File { path: String },
    /// The final answer contains these words.
    Says { text: String },
    /// A read-only operation returns something that fits. `path` is a JSON pointer into the result.
    Op {
        op: String,
        #[serde(default)]
        input: Value,
        #[serde(default)]
        path: Option<String>,
        #[serde(default)]
        equals: Option<Value>,
        /// The value is a number, or a list with a length, of at least this.
        #[serde(default)]
        at_least: Option<f64>,
    },
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Criterion {
    /// Left out, the check speaks for itself.
    #[serde(default)]
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub check: Option<Check>,
}
/// A plain sentence, or one with a check code can do.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum CriterionInput {
    Text(String),
    Full(Box<Criterion>),
}
impl From<CriterionInput> for Criterion {
    fn from(c: CriterionInput) -> Criterion {
        match c {
            CriterionInput::Text(text) => Criterion { text, check: None },
            CriterionInput::Full(c) => {
                let mut c = *c;
                if let Some(check) = c.check.as_ref().filter(|_| c.text.trim().is_empty()) {
                    c.text = match check {
                        Check::File { path } => format!("The file {path} is there"),
                        Check::Says { text } => format!("The answer says \"{text}\""),
                        Check::Op { op, .. } => format!("{op} shows it"),
                    };
                }
                c
            }
        }
    }
}
pub fn criteria(list: Vec<CriterionInput>) -> Vec<Criterion> {
    list.into_iter().map(Criterion::from).filter(|c| !c.text.trim().is_empty()).collect()
}

/// What a run is for and how we will know it worked.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Goal {
    pub outcome: String,
    #[serde(default)]
    pub criteria: Vec<Criterion>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Finding {
    pub criterion: String,
    pub met: bool,
    /// What shows it, or what is missing.
    pub evidence: String,
    /// `check` when code decided, `reviewer` when a separate model turn did.
    pub by: String,
}
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Report {
    pub met: bool,
    pub findings: Vec<Finding>,
    /// Model that reviewed it, when one did.
    #[serde(default)]
    pub reviewer: Option<Provenance>,
}
impl Report {
    pub fn unmet(&self) -> impl Iterator<Item = &Finding> {
        self.findings.iter().filter(|f| !f.met)
    }
}

/// Something that backs a claim: a file, a receipt, a record, a message or a link.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Evidence {
    /// `file`, `receipt`, `object`, `run`, `link` or `note`.
    pub kind: String,
    /// Path, id or address.
    #[serde(default, rename = "ref")]
    pub reference: Option<String>,
    pub text: String,
}

/// Shorten for a title or preview, on a character boundary.
pub fn brief(text: &str, max: usize) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= max {
        return line;
    }
    let mut cut: String = line.chars().take(max.saturating_sub(1)).collect();
    if let Some(i) = cut.rfind(' ').filter(|i| *i > max / 2) {
        cut.truncate(i);
    }
    cut + "…"
}
/// An optional text field in an update: missing keeps it, empty clears it.
pub fn patch(slot: &mut Option<String>, new: Option<String>) {
    if let Some(v) = new {
        *slot = Some(v.trim().to_string()).filter(|s| !s.is_empty());
    }
}
pub fn needed(text: &str, what: &str) -> Result<String> {
    let t = text.trim();
    if t.is_empty() { Err(Error::invalid(what)) } else { Ok(t.to_string()) }
}
