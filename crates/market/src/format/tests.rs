//! `tests/*.yaml`: scenarios the validator runs against a real engine with invented data, a
//! scripted model and fixture connectors.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Scenario {
    pub id: String,
    pub title: String,
    pub kind: ScenarioKind,
    /// Parameter answers, over the parameters' samples.
    /// The day the scenario happens on, `YYYY-MM-DD`. 2026-12-16 unless set, so results never
    /// depend on when the check runs.
    #[serde(default)]
    pub today: Option<String>,
    #[serde(default)]
    pub answers: BTreeMap<String, Value>,
    /// Fixture files with records to load first.
    #[serde(default)]
    pub fixtures: Vec<String>,
    /// What the scripted model answers, first match wins.
    #[serde(default)]
    pub model: Vec<ScriptedReply>,
    /// What fixture connector tools return, by tool name.
    #[serde(default)]
    pub connectors: BTreeMap<String, Value>,
    pub steps: Vec<TestStep>,
    /// Set by the loader.
    #[serde(default, skip_deserializing)]
    pub path: String,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ScenarioKind {
    /// The ordinary path.
    Normal,
    /// Something needed is not there; nothing may be guessed.
    MissingInformation,
    /// The same thing arrives twice.
    Duplicate,
    /// Someone does not answer in time.
    Timeout,
    /// A change nobody approved, or an approval that no longer matches.
    UnauthorisedChange,
    /// A client who pushes for promises, discounts or shortcuts.
    PushyClient,
    /// Disputes, refunds, opt-outs and other edges.
    Edge,
}
pub const REQUIRED_KINDS: &[ScenarioKind] =
    &[ScenarioKind::Normal, ScenarioKind::MissingInformation, ScenarioKind::Duplicate];

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ScriptedReply {
    /// Text the prompt must contain for this reply to be used.
    pub when: String,
    /// Only at this step of the scenario, counted from 1. Any step when left out.
    #[serde(default)]
    pub step: Option<usize>,
    #[serde(default)]
    pub text: Option<String>,
    /// A text `$named:<words>` in it stands for the id in square brackets before those words in the
    /// question, for an answer that has to name a record Chausar made.
    #[serde(default)]
    pub data: Option<Value>,
}

/// Records in a fixture file.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FixtureFile {
    /// Invented, and says so.
    pub note: String,
    #[serde(default)]
    pub records: Vec<FixtureRecord>,
    /// Sandbox accounts on channels other than mail, such as a practice's WhatsApp number. A
    /// `con_` id in a record's fields is a sandbox mailbox without being listed here.
    #[serde(default)]
    pub accounts: Vec<FixtureAccount>,
}
/// A sandbox account that behaves as the real channel does, limits included.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FixtureAccount {
    /// `con_...`, as the records name it.
    pub id: String,
    /// `mail`, `whatsapp` or `telegram`, the channels Chausar connects for messages to people.
    pub channel: String,
    /// WhatsApp: the templates Meta has approved for this number, which are all it may send to
    /// someone who has not written in the last 24 hours.
    #[serde(default)]
    pub templates: Vec<FixtureTemplate>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FixtureTemplate {
    pub name: String,
    #[serde(default = "english")]
    pub language: String,
    /// The approved words, with `{{1}}`, `{{2}}` where the values go.
    pub text: String,
}
fn english() -> String {
    "en".into()
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FixtureRecord {
    /// Name used by steps.
    #[serde(rename = "ref")]
    pub reference: String,
    #[serde(rename = "type")]
    pub object_type: String,
    #[serde(default)]
    pub state: Option<String>,
    pub fields: serde_json::Map<String, Value>,
    /// What outreach has on record about this record: `sent`, `last_sent_on`, `waiting`,
    /// `replied`. Rules and templates read it as `outreach.*`.
    #[serde(default)]
    pub outreach: Option<Value>,
}
pub const DEFAULT_TODAY: &str = "2026-12-16";
/// What `outreach.*` is for a record outreach has never contacted.
pub fn no_outreach() -> Value {
    serde_json::json!({"sent": 0, "last_sent_on": null, "waiting": 0, "replied": 0, "stopped": 0})
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum TestStep {
    Qualify {
        record: String,
        expect: QualifyExpect,
    },
    Check {
        id: String,
        record: Option<String>,
        message: Option<String>,
        with: Option<Value>,
        expect: Verdict,
    },
    Render {
        message: String,
        record: Option<String>,
        with: Option<Value>,
        expect: RenderExpect,
    },
    Economics {
        expect: BTreeMap<String, Value>,
    },
    Transition {
        record: String,
        event: String,
        expect: String,
    },
    Form {
        answers: serde_json::Map<String, Value>,
        expect: FormExpect,
    },
    Call {
        op: String,
        input: Value,
        expect: CallExpect,
    },
    /// The owner does what only a person does on the screen, such as accepting what a client's
    /// file becomes (`standins::OWNER_STEPS`). The check opens what the owner would be shown and
    /// passes its digest itself; leave out `id` to take the newest one waiting. In the check only:
    /// a workflow, a routine, an agent or the running engine cannot do this, and the
    /// correspondence says it was "the owner (in this check)".
    Owner {
        op: String,
        #[serde(default)]
        input: Value,
        #[serde(default)]
        expect: CallExpect,
    },
    Workflow {
        id: String,
        #[serde(default)]
        input: Value,
        /// Scripted answers for its agent steps, by step id: what the agent would answer, in the
        /// shape the step declares. Marked as a test in the run; no model is asked.
        #[serde(default)]
        answers: serde_json::Map<String, Value>,
        /// For a person's step, the choice the owner makes, by step id. Marked as a test.
        #[serde(default)]
        choices: serde_json::Map<String, Value>,
        expect: CallExpect,
    },
    /// The owner's choice at a person's step of a run that something else started, such as a
    /// reply: the latest run of `workflow` waiting at `step` gets `choice`. Marked as a test.
    Answer {
        workflow: String,
        step: String,
        choice: String,
    },
    /// Move the engine's clock forward by whole hours, for what happens within a day.
    NextHours {
        hours: u32,
    },
    /// Move the engine's clock forward to the next time it reads `at` ("14:30") where the business
    /// is: later today, or tomorrow when that time has passed.
    ClockTo {
        at: String,
    },
    /// Move the engine's clock forward.
    NextDay {
        #[serde(default = "one")]
        days: u32,
    },
    /// The owner approves waiting texts in outreach, as shown.
    Approve {
        /// How many texts should be waiting.
        expect: usize,
        /// Only approve texts to this exact recipient address when given.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        to: Option<String>,
    },
    /// How many messages the controlled senders have sent since the scenario started.
    Sent {
        expect: usize,
    },
    /// Someone writes back. Waits until outreach has heard it and workflows listening for it
    /// have finished, then compares the kind outreach decided.
    Reply {
        from: String,
        text: String,
        /// bounce, auto, complaint, stop or reply.
        expect: String,
        /// Start a new email conversation instead of replying to the last message.
        #[serde(default, skip_serializing_if = "is_false")]
        unrelated: bool,
        /// Reply to a sent email with this subject instead of the last message.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reply_to_subject: Option<String>,
        /// The sender address is only a claim in the email, without an independent attestation.
        #[serde(default, skip_serializing_if = "is_false")]
        unverified: bool,
    },
}
fn is_false(value: &bool) -> bool {
    !value
}
fn one() -> u32 {
    1
}
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct QualifyExpect {
    #[serde(default)]
    pub tier: Option<String>,
    #[serde(default)]
    pub points: Option<i64>,
    #[serde(default)]
    pub disqualified: Option<String>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Pass,
    Fail,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RenderExpect {
    #[serde(default)]
    pub contains: Vec<String>,
    #[serde(default)]
    pub absent: Vec<String>,
    /// Expect rendering to be refused with a message containing this.
    #[serde(default)]
    pub refused: Option<String>,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FormExpect {
    /// Field names expected to be reported missing or invalid.
    #[serde(default)]
    pub missing: Vec<String>,
    #[serde(default)]
    pub invalid: Vec<String>,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CallExpect {
    /// Error code expected, such as `approval_required`. Leave out to expect success.
    #[serde(default)]
    pub code: Option<String>,
    /// JSON that must be contained in the result.
    #[serde(default)]
    pub output: Option<Value>,
}
