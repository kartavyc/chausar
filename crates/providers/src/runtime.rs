//! The contract between the agent harness and whatever does the thinking.
//!
//! Two families implement it. *Agent runtimes* (Codex, Claude Code, ACP programs) bring their own
//! loop and reach Chausar's tools through the MCP address in `TurnRequest`. *Model APIs* (OpenAI-
//! compatible, Anthropic, Gemini, Ollama) are driven by `loop_runtime`, which calls `ToolHost`.
//! The harness cannot tell them apart.

use async_trait::async_trait;
use chausar_kernel::{Code, Error, Result, ToolSpec};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Effort {
    Minimal,
    Low,
    Medium,
    High,
    Max,
}

/// What a provider can really do, found by asking it, never assumed from its version.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Capabilities {
    pub tools: bool,
    pub images: bool,
    pub files: bool,
    /// Explicit support for a WAV beside a chat transcript, on this model and protocol.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub audio: bool,
    pub reasoning: bool,
    /// Can accept more input while a turn is running.
    pub steer: bool,
    /// Keeps its own session that can be resumed by id.
    pub sessions: bool,
    /// Can summarise its own context on request.
    pub compact: bool,
    /// Can follow a JSON schema for the final answer.
    pub structured: bool,
    /// Runs shell commands and edits files by itself inside a sandbox.
    pub executes: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct LocalModel {
    pub loaded: bool,
    pub cloud: bool,
    pub priced: bool,
    /// A change detector for what was offered, independent of whether it is loaded.
    pub revision: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ModelInfo {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hosted: Option<LocalModel>,
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub context_window: Option<u64>,
    /// Longest answer, in tokens.
    #[serde(default)]
    pub max_output: Option<u64>,
    #[serde(default)]
    pub efforts: Vec<Effort>,
    #[serde(default)]
    pub is_default: bool,
    pub capabilities: Capabilities,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Input {
    Text { text: String },
    Image { path: PathBuf, mime: String },
    File { path: PathBuf, name: String, mime: String },
}

/// One earlier exchange, for runtimes without their own sessions and for switching runtimes.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Past {
    pub from_agent: bool,
    pub text: String,
}

/// Rechecks whether locally assembled input may still leave for the provider.
pub type PromptGuard = Arc<dyn Fn() -> Result<()> + Send + Sync>;

/// Rechecks permission and, if allowed, runs one nonblocking attempt to write or flush a frame.
/// Called again when the pipe becomes writable. The callback must run synchronously after the
/// check and at most once per attempt.
pub type DispatchGuard = Arc<dyn Fn(&mut dyn FnMut()) -> Result<()> + Send + Sync>;

pub struct TurnRequest {
    pub run_id: String,
    pub model: Option<String>,
    pub effort: Option<Effort>,
    /// Identity, instructions, memory and workspace context, already assembled. Keep it the same
    /// between turns of one session where you can: a runtime with sessions has to repeat the whole
    /// text to its model whenever it changes. Put what is new this turn in `input`.
    pub system: String,
    pub input: Vec<Input>,
    /// Apply at dispatch time, including requests that replay this turn's input.
    pub prompt_guard: Option<PromptGuard>,
    /// Used only when there is no usable `session`. Always pass it: a session can be gone.
    pub history: Vec<Past>,
    /// The runtime's own session id from an earlier `Started` or `Ended`. Opaque. If the runtime no
    /// longer has it, a new one is started from `history`.
    pub session: Option<String>,
    /// Private account check for a routine opening a saved Codex thread.
    pub reopen: Option<crate::codex::recovery::Reopen>,
    /// Working folder the runtime may read and write.
    pub cwd: PathBuf,
    pub extra_dirs: Vec<PathBuf>,
    /// Chausar's tools over MCP for agent runtimes: streamable HTTP address and bearer token.
    pub mcp: Option<McpAddress>,
    /// Chausar's tools in process for model APIs.
    pub tools: Arc<dyn ToolHost>,
    /// The final message must match this schema.
    pub output_schema: Option<Value>,
    pub network: bool,
    /// Whether the runtime may use tools of its own: commands, files, the web, helpers. False: this
    /// turn has Chausar's `tools` and nothing else, so switch your own off. Hold what cannot be
    /// switched off read-only and say so with a `Notice`. If you can do neither, fail the turn.
    pub own_tools: bool,
    pub cancel: CancellationToken,
    /// Extra input while running, if the runtime can steer. A failed send means the turn is over;
    /// what was accepted but came too late is handed back in `Ended::leftover`.
    pub steer: mpsc::Receiver<Vec<Input>>,
}

impl TurnRequest {
    /// The final program write may wait behind setup or a full pipe. Check on each poll.
    pub fn prompt_dispatch_guard(&self) -> Result<DispatchGuard> {
        let native = self.tools.native_prompt_guard(self.own_tools)?;
        let private = self.prompt_guard.clone();
        let cancel = self.cancel.clone();
        Ok(Arc::new(move |write| {
            if cancel.is_cancelled() {
                return Err(crate::fault::stopped());
            }
            if let Some(check) = &private {
                check()?;
            }
            if let Some(check) = &native {
                return check(write);
            }
            write();
            Ok(())
        }))
    }
}

#[derive(Debug, Clone)]
pub struct McpAddress {
    pub url: String,
    pub token: String,
}

/// Gives a model API the same tools an agent runtime gets over MCP, and answers when a program
/// with tools of its own asks to use one.
#[async_trait]
pub trait ToolHost: Send + Sync {
    /// Check a personal Codex login against the reviewed account before
    /// opening a thread. Never pass a login name or account response to tools.
    fn check_codex_login(&self, _label_digest: Option<&str>) -> Result<()> {
        Ok(())
    }
    /// Stable local chat and agent identity for routing. Absent for isolated requests.
    fn conversation_scope(&self) -> Option<(&str, &str)> {
        None
    }
    async fn tools(&self) -> Result<Vec<ToolSpec>>;
    async fn call(&self, name: &str, input: Value) -> Result<Value>;
    /// A model requested a tool but the adapter could not decode or route it.
    /// Count the attempt without passing malformed or sensitive data to a tool.
    fn refused_call(&self) -> Result<()> {
        Ok(())
    }
    /// Check the latest usage before another model round or a batch of actions.
    fn check_usage(&self, _usage: &Usage) -> Result<()> {
        Ok(())
    }
    /// Whether a program may do this one thing with its own tools. Asked while the program waits,
    /// so it may take as long as the owner does; the runtime gives up after a while and that is a
    /// no. Dropping the future means nobody waits any more. Not to be offered to a model.
    async fn permit(&self, _act: &OwnAct) -> Result<Permit> {
        Ok(Permit::No)
    }
    /// Check the worker's authority on the pipe, recording possible native activity if writable.
    fn native_prompt_guard(&self, _writable: bool) -> Result<Option<DispatchGuard>> {
        Ok(None)
    }
    /// Commit a record that a native action may run and return the guard for writing its approval.
    /// Pass the exact action sent to `permit`, or `None` for an automatic fetch. Link the approval
    /// when the writer can attest to delivery. Use the guard for actions outside `call`.
    async fn before_native_action(
        &self,
        _act: Option<&OwnAct>,
        _approval_id: Option<&str>,
    ) -> Result<DispatchGuard> {
        Err(Error::new(Code::Cancelled, "This work was stopped."))
    }
}

/// What a program asks to do with its own tools, as it asked it. The program's words are a claim:
/// what really bounds it is whether Chausar holds it (`confined`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OwnAct {
    /// Chausar's identity for one live request, independent of the program's IDs. Old saved
    /// actions can still be read without it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
    /// The program, by the name the owner knows it by.
    pub program: String,
    pub kind: OwnKind,
    /// The command exactly as asked, or the program's own title for anything else.
    pub what: String,
    /// The files it names. Always inside the work folder: anything else is refused before asking.
    pub paths: Vec<PathBuf>,
    /// The action details for the approval card, with the provider's tracking fields removed.
    pub request: Value,
    /// Whether Chausar's confinement holds the program in this run, whatever it asks.
    pub confined: bool,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum OwnKind {
    /// Changes or moves files in the work folder.
    Change,
    Delete,
    Command,
    /// Anything it does not name in a way we know.
    Unknown,
}
impl OwnAct {
    /// What it counts as. Held, a command is bounded by the confinement like Codex's. Not held, a
    /// command can reach anything the owner can, so it is `Admin`: always asked, and no standing
    /// permission covers it. Whatever cannot be named is the most serious it could be.
    pub fn effect(&self) -> chausar_kernel::Effect {
        use chausar_kernel::Effect;
        match (self.kind, self.confined) {
            (OwnKind::Change, _) => Effect::Write,
            (OwnKind::Delete, _) => Effect::Delete,
            (OwnKind::Command, true) => Effect::Act,
            (OwnKind::Command, false) | (OwnKind::Unknown, _) => Effect::Admin,
        }
    }
}
/// The answer to an `OwnAct`. A yes is for that one request.
pub enum Permit {
    Yes,
    Reviewed(chausar_kernel::approval::native::Reply),
    No,
}

/// What happens during a turn, in order. Text deltas belong to the item they name.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum TurnEvent {
    /// Local evidence only. No program can supply this as a serialized event.
    #[serde(skip)]
    CodexAccepted(crate::codex::recovery::Accepted),
    /// Local refusal of a native private prompt. Carries neither the prompt nor an answer.
    #[serde(skip)]
    PrivateInput,
    /// A buffered tool began acting. The retry guard needs no tool details.
    #[serde(skip)]
    ToolActivity,
    /// An ACP wrapper whose target could not be identified. Treat its session as private.
    #[serde(skip)]
    UnidentifiedTool {
        call: String,
        acted: bool,
    },
    /// The session to pass next time, and the model that is really answering.
    Started {
        session: Option<String>,
        model: Option<String>,
    },
    TextDelta {
        item: String,
        text: String,
    },
    /// A complete message. `last` marks the answer rather than commentary along the way.
    Text {
        item: String,
        text: String,
        last: bool,
    },
    /// The provider's own public summary of its reasoning, when it offers one. Pieces with the same
    /// item join up, like text deltas.
    Thinking {
        item: String,
        text: String,
    },
    ToolStarted {
        call: String,
        name: String,
        title: String,
        input: Value,
    },
    /// Public provider activity for the original call. Never carries a child prompt or response.
    Helper {
        call: String,
        report: crate::helper::Report,
    },
    ToolOutput {
        call: String,
        text: String,
    },
    ToolEnded {
        call: String,
        ok: bool,
        output: Value,
    },
    Plan {
        steps: Vec<PlanStep>,
    },
    /// Files the runtime changed itself.
    Changed {
        paths: Vec<PathBuf>,
    },
    Usage(Usage),
    /// A human has to do something before it can go on (sign in, for example).
    Notice {
        text: String,
    },
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct PlanStep {
    pub text: String,
    /// `pending`, `active` or `done`.
    pub state: String,
}

/// Running totals for the turn, not for the session.
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Usage {
    /// Everything read, including the cached part.
    pub input_tokens: u64,
    /// The part of `input_tokens` that came from the provider's cache.
    pub cached_tokens: u64,
    pub output_tokens: u64,
    /// Tokens now in the session's context, and how many fit.
    pub context_tokens: Option<u64>,
    pub context_window: Option<u64>,
    /// Millionths of a US dollar, only when the provider reports or prices it.
    pub cost_micros: Option<u64>,
}

#[derive(Debug, Clone, Default)]
pub struct Ended {
    pub session: Option<String>,
    pub model: Option<String>,
    pub text: String,
    /// The final answer when `output_schema` was given and the answer really matches it.
    pub data: Option<Value>,
    pub usage: Usage,
    /// Steering that arrived too late to be used. Start the next turn with it.
    pub leftover: Vec<Input>,
}

/// Per-turn receipts, local to the harness. The sender appends only on successful send,
/// under one lock. The receiver takes one ticket per batch in that same FIFO order.
/// Neither the ticket nor any database id is put in the text or sent over the wire.
#[derive(Default)]
pub struct Steering {
    confirmed: Vec<bool>,
    on_confirm: Option<Box<dyn Fn(usize) + Send + Sync>>,
}

impl Steering {
    /// Publish acknowledgements before the adapter can perform further work. A
    /// cancelled turn may never return an Ended value to its caller.
    pub fn observing(f: impl Fn(usize) + Send + Sync + 'static) -> Self {
        Self { on_confirm: Some(Box::new(f)), ..Self::default() }
    }

    pub(crate) fn has_observer(&self) -> bool {
        self.on_confirm.is_some()
    }

    pub(crate) fn begin(slot: &mut Option<Self>) -> &mut Self {
        let receipts = slot.get_or_insert_default();
        receipts.confirmed.clear();
        receipts
    }

    /// Batches past this point have never left the local input channel.
    pub fn read_count(&self) -> usize {
        self.confirmed.len()
    }

    /// Reserve the next batch before any work that might fail or complete out of order.
    pub fn received(&mut self) -> usize {
        let position = self.confirmed.len();
        self.confirmed.push(false);
        position
    }
    pub fn confirm(&mut self, position: usize) {
        if !std::mem::replace(&mut self.confirmed[position], true)
            && let Some(observer) = &self.on_confirm
        {
            observer(position);
        }
    }
    /// Unread batches and those without an acknowledgement stay pending.
    pub fn confirmed(&self, position: usize) -> bool {
        self.confirmed.get(position).copied().unwrap_or(false)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionRemoval {
    Deleted,
    Archived,
    Retained,
}

#[async_trait]
pub trait Runtime: Send + Sync {
    fn capabilities(&self) -> Capabilities;
    /// Can a stored session from an earlier engine process be offered to this
    /// adapter? Some protocols only advertise resume during the next handshake.
    fn accepts_saved_session(&self) -> bool {
        self.capabilities().sessions
    }
    /// Spelling of a short, registered Chausar tool in this runtime's prompt.
    /// Use this for concrete calls supplied alongside an attachment.
    fn prompt_tool(&self, operation: &str) -> String {
        operation.into()
    }
    /// The adapter uses the host's dispatch guard for prompts that could start native work.
    fn tracks_native_prompt_dispatch(&self) -> bool {
        false
    }
    /// Whether tool observations lack a reliable link to the calls the host dispatched.
    fn unattributed_tool_steps(&self) -> bool {
        false
    }
    async fn models(&self) -> Result<Vec<ModelInfo>>;
    /// Run one turn to its end. Errors are structured: `auth_required`, `rate_limited` (with
    /// `data.retry_at` in Unix milliseconds when the provider says), `budget_exceeded`,
    /// `unavailable` and so on, so the harness can wait, fall back or ask. The session from
    /// `Started` stays usable after an error.
    async fn turn(&self, req: TurnRequest, events: mpsc::Sender<TurnEvent>) -> Result<Ended>;
    /// A replayable goal review with the supplied read-only tools. Runtimes that need extra
    /// isolation must establish it before dispatching the review.
    async fn goal_review_turn(&self, req: TurnRequest, events: mpsc::Sender<TurnEvent>) -> Result<Ended> {
        self.turn(req, events).await
    }
    /// Only runtimes that can stop after one model request may opt in.
    fn supports_one_request(&self) -> bool {
        false
    }
    /// A single model request, without retries, corrections or continuations.
    async fn turn_once(&self, _req: TurnRequest, _events: mpsc::Sender<TurnEvent>) -> Result<Ended> {
        Err(chausar_kernel::Error::internal("runtime does not support a one-request turn"))
    }
    /// Upper bound in millionths of USD for one text review. A runtime without a
    /// provable bound cannot be used by the background reviewer.
    fn review_cost_bound(&self, _model: &str, _input_bytes: usize, _now: chausar_kernel::Ms) -> Option<u64> {
        None
    }
    fn review_model_matches(&self, selected: &str, answered: &str) -> bool {
        selected == answered
    }
    /// One standard-tier request with a hard output limit. No fallback, tools,
    /// continuations or retry after dispatch.
    async fn review_turn(&self, _req: TurnRequest, _events: mpsc::Sender<TurnEvent>) -> Result<Ended> {
        Err(chausar_kernel::Error::new(
            chausar_kernel::Code::BudgetExceeded,
            "This AI cannot enforce a background review spending limit.",
        ))
    }
    /// Adapters that can identify individual steering batches fill in receipts, including
    /// when the turn fails. Others retain the original turn and leftover contract.
    async fn turn_tracked(
        &self,
        req: TurnRequest,
        events: mpsc::Sender<TurnEvent>,
        receipts: &mut Option<Steering>,
    ) -> Result<Ended> {
        *receipts = None;
        self.turn(req, events).await
    }
    /// Voice mode keeps the recording outside serializable inputs, history and steering.
    /// Only adapters with a matching catalogue entry can consume it.
    async fn turn_with_voice(
        &self,
        req: TurnRequest,
        events: mpsc::Sender<TurnEvent>,
        receipts: &mut Option<Steering>,
        _voice: crate::VoiceAttachment,
    ) -> Result<Ended> {
        self.turn_tracked(req, events, receipts).await
    }
    /// Ask the runtime to shrink its own session. Returns the session to continue with.
    /// Return None only before asking for model work, when a separate summary is safe.
    async fn compact(&self, _session: &str) -> Result<Option<String>> {
        Ok(None)
    }
    /// Retain the selected model when reopening a session to shorten it.
    async fn compact_on(&self, session: &str, _model: Option<&str>) -> Result<Option<String>> {
        self.compact(session).await
    }
    /// The conversation was deleted: remove the runtime's own copy of it too, where it keeps one.
    /// `false` means it has one and no way to delete it.
    async fn forget(&self, _session: &str) -> Result<bool> {
        Ok(false)
    }
    /// Report what happened to the provider copy, including when it was only archived.
    async fn remove_session(&self, session: &str) -> Result<SessionRemoval> {
        Ok(if self.forget(session).await? { SessionRemoval::Deleted } else { SessionRemoval::Retained })
    }
    /// True only for idempotent removal of files under this runtime's own home.
    fn removes_session_files(&self, _session: &str) -> bool {
        false
    }
}

/// Close a turn's steering and collect what nobody read. After this, sending fails.
pub fn leftover(steer: &mut mpsc::Receiver<Vec<Input>>) -> Vec<Input> {
    steer.close();
    let mut late = Vec::new();
    while let Ok(more) = steer.try_recv() {
        late.extend(more);
    }
    late
}
