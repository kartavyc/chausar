//! The kernel: modules register operations, machines, jobs and subscribers; `Ctx` is how anything
//! gets done on someone's behalf.

use crate::approval::{self, Ask};
use crate::clock::{Clock, Ms};
use crate::db::{Db, Migration};
use crate::error::{Code, Error, Result};
use crate::event::{Event, Signal};
use crate::job::{Job, JobHandler, Runner};
use crate::machine::{Machine, MachineInfo, describe};
use crate::op::{Effect, Facts, Registry, ToolSource, ToolSpec};
use crate::policy::{self, Autonomy, Decision, Question, Rule};
use crate::vault::{Sealer, Vault};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::any::{Any, TypeId};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use tokio::sync::broadcast;
use tokio_util::sync::CancellationToken;

/// In-progress browser sign-ins live in the running engine. An update must
/// not lose a callback. No credentials or account names cross this boundary.
pub struct AppSignIn(pub Box<dyn Fn() -> bool + Send + Sync>);
pub struct AiSignIn(pub Box<dyn Fn() -> bool + Send + Sync>);

/// The agents module owns the chat wait. Connect owns the eligible accounts and their
/// revisions. Neither hook reads credentials or dispatches a connector tool.
pub struct RequestSavedAccount(pub fn(&Ctx, &str, &str) -> Result<()>);
pub struct SavedAccount {
    pub id: String,
    pub label: String,
    pub added_at: Ms,
    pub revision: String,
}
pub struct SavedAccounts(pub fn(&Ctx, &Connection, &str, Ms) -> Result<Vec<SavedAccount>>);

/// Installed by the server. True if another person can read this workspace
/// now or redeem a live invitation for it.
pub struct SharedWorkspace(pub fn(&Connection, &str, crate::Ms) -> Result<bool>);

/// The server resolves a paired owner's displayed name and uninterrupted grant
/// inside the same transaction as a decision about sharing the host's screen.
pub struct OwnerDevice {
    pub name: String,
    pub grant: String,
}
pub struct OwnerDevices(pub fn(&Connection, &str) -> Result<Option<OwnerDevice>>);

/// Installed by the server. A confirmed device may hold one additional workspace grant.
/// The handler rechecks it in the snapshot or transaction that actually uses it.
pub struct TeamAdmin(pub fn(&Ctx, &str) -> bool);

/// An opaque handle for an uninterrupted grant in one workspace. Personal
/// rooms, pairing information and device ids stay with the server.
#[derive(Clone, Serialize, Deserialize, JsonSchema)]
pub struct TaskPerson {
    pub key: String,
    pub name: String,
    pub mine: bool,
    pub owner: bool,
}

pub struct TaskPeople(pub fn(&Connection, &str, &Actor) -> Result<Vec<TaskPerson>>);

/// Workflows checks the selected routine revisions and saves only paused copies,
/// within the same transaction as the new agent. No other routine operations.
pub struct CopyCheckIns(pub fn(&crate::Tx, CheckInCopy<'_>) -> Result<()>);
pub struct CheckInCopy<'a> {
    pub workspace: &'a str,
    pub source: &'a str,
    pub lead: bool,
    pub target: &'a str,
    pub name: &'a str,
    pub selected: &'a BTreeMap<String, String>,
}

/// An explicit owner grant for the new agent, bound to the named default seen in review.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BrowserProfileGrant {
    pub id: String,
    pub name: String,
}

/// Browser checks and saves access in the copy transaction, then invalidates live references
/// after commit, outside the database lock.
pub type InvalidateBrowserRefs = Box<dyn FnOnce()>;
pub struct CopyBrowserProfile(
    pub fn(&Ctx, &crate::Tx, &str, &str, &BrowserProfileGrant) -> Result<InvalidateBrowserRefs>,
);

/// Resolve a reader inside this transaction. Private to read receipts and
/// display labels. Never grants authority to act from a different device.
pub struct ChatReader {
    pub cursor: String,
    pub devices: Vec<String>,
}
#[derive(Clone, Copy)]
pub struct ChatReaders(pub fn(&Connection, &str, &str) -> Result<ChatReader>);

/// The owning module checks a direct message pointer in the same transaction
/// as the pair's access. The server does not read chat bodies or board data.
pub struct SharedMessage(pub fn(&Connection, &str, &str, &str, crate::Ms) -> Result<bool>);
pub struct SharedPage(pub fn(&Connection, &str, &str, &str, u32) -> Result<bool>);

/// Installed by the agents module. Follow the original requester even if
/// the device was disconnected between scheduling and execution.
pub struct ComputerOrigin(pub fn(&Connection, &str, &Actor) -> Result<bool>);

/// Resolve only the display name of a current agent in the named workspace.
pub struct ComputerAgentName(pub fn(&Connection, &str, &str) -> Result<Option<String>>);

/// Agents check every chat before an unused browser tab is retired.
pub struct BrowserAgentBusy(pub fn(&Connection, &str, &str) -> Result<bool>);

/// Whether this specific turn is still using its resources between calls.
pub struct BrowserRunBusy(pub fn(&Connection, &str, &str, &str) -> Result<bool>);

/// The agents module resolves the current chat for a browser request's original run.
pub struct BrowserChatOrigin(pub fn(&Connection, &str, &str, &str) -> Result<Option<String>>);

/// Resolved from a stored run. Only ordinary personal chats can pool an agent's tabs.
pub struct BrowserChat {
    pub id: String,
    pub isolated: bool,
}
pub struct BrowserChatScope(pub fn(&Connection, &str, &str, &str) -> Result<Option<BrowserChat>>);

/// Commit the owner's explicit tab selection in the same transaction as the message.
pub struct ShareBrowserTab(pub fn(&Ctx, &crate::Tx, &BrowserChat, &str, &str) -> Result<()>);

/// The host validates the open process, then agents binds it to a fresh chat
/// run in the same transaction. The opaque instance never conveys a grant.
#[derive(Deserialize, JsonSchema)]
pub struct ComputerTask {
    pub conversation_id: String,
    pub agent_id: String,
    pub text: String,
    pub pid: i32,
    pub instance: String,
    pub revision: i64,
}

#[derive(Serialize, JsonSchema)]
pub struct ComputerTaskStarted {
    pub message_id: String,
    pub run_id: String,
}

pub struct ComputerTasks {
    pub start: fn(&crate::Tx, &str, ComputerTask) -> Result<ComputerTaskStarted>,
    pub selection: fn(&Connection, &str, &Actor) -> Result<Option<String>>,
}

/// A read-only view of current work, supplied by agents. Only the agent module
/// reads run state. The workflow matches both the request and the step.
pub struct AgentWaits(pub fn(&Ctx, &Connection) -> Result<HashMap<String, AgentWait>>);

/// Local readiness of an optional question to the lead, with no explicit AI choice.
/// This does not authorize the question. Callers still go through `agents.ask`.
pub struct LeadAskReady(pub fn(&Ctx, &Connection) -> Result<()>);

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct AgentWait {
    pub run_id: String,
    pub because: String,
    /// When the work will be checked again, if known.
    pub until: Option<crate::Ms>,
    /// Only when the provider itself gave a reset time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reset_at: Option<crate::Ms>,
    #[serde(skip)]
    pub agent_id: String,
    #[serde(skip)]
    pub workflow_step: Option<(String, String)>,
}

/// The workflows module resolves an inbound sender for a (workspace, run)
/// within the caller's transaction. The result is an opaque comparison key.
pub struct WorkflowSender(pub fn(&Connection, &str, &str) -> Result<Option<String>>);

/// Connect supplies only the addressed reviews a host owner may link to a
/// team chat. A run lookup must also verify the exact job and keyed ask.
#[derive(Serialize, JsonSchema)]
pub struct MessagingScope {
    pub id: String,
    pub channel: String,
    pub connection_id: String,
    pub account: String,
    pub business: Option<String>,
    pub thread: String,
    pub sender: String,
    pub agent_id: String,
    #[serde(skip)]
    pub seq: i64,
    /// Only populated for an exact, authenticated review, never the owner picker.
    #[serde(skip)]
    pub business_notes: Vec<String>,
}

pub struct CheckBusinessNote(pub fn(&Connection, &str, &str, Option<&str>) -> Result<()>);
pub struct BusinessNoteOrigin(pub fn(&Ctx, &Connection, Option<&str>) -> Result<()>);
pub const PROPOSE_BUSINESS_NOTE: &str = "inbox.propose_business_note";

type ResolveMessagingScopes = fn(&Ctx, &Connection, Option<(&Actor, &str)>) -> Result<Vec<MessagingScope>>;
pub struct MessagingScopes(pub ResolveMessagingScopes);

/// Connect supplies a verified Slack delivery, the current account and whether
/// the owner linked this direct sender. A returned run owns the message in this transaction.
pub struct SlackWorkflow(pub fn(&crate::Tx, &Event, &Value, &str, bool) -> Result<Option<String>>);

/// Extra field checks for a typed workflow step, resolved from the version it is running.
/// Agents can then request one correction for both schema and form problems in the same run.
pub struct WorkflowForm(pub fn(&Connection, &str, &Actor) -> Result<Option<AnswerForm>>);
pub type CheckAnswer = Box<dyn Fn(&Value) -> Result<(), String>>;
pub struct AnswerForm {
    pub check: CheckAnswer,
    pub recovery: &'static str,
}

/// How far a workflow may go when agents had a hand in it: no further than the least free of everyone
/// who wrote it, changed it or started it. The workflows module works it out again at every step.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Reach {
    /// The least of their levels.
    pub autonomy: Autonomy,
    /// The agents among them.
    #[serde(default)]
    pub agents: Vec<String>,
    /// The only tools they all had, `files.read` or `files.*`. None is no limit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tools: Option<Vec<String>>,
    /// `agent:<id>` when the words in it are not the owner's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
}

/// On whose authority something happens.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Actor {
    /// The person, at a paired screen. Their click is the authority.
    Owner,
    Agent {
        agent_id: String,
        run_id: String,
    },
    Workflow {
        workflow_id: String,
        run_id: String,
        /// Which step of the run, so its receipts and requests can be shown next to it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        step: Option<String>,
        /// None once it is worked out that everything in it is the owner's.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reach: Option<Reach>,
    },
    /// Chausar's own deterministic housekeeping.
    System {
        name: String,
    },
    /// Someone else at a paired device, limited by their role (the owner's own devices are `Owner`).
    Person {
        device_id: String,
        role: Role,
    },
}

/// What a person at a paired device may do. Checked in `Ctx::call`, so every door enforces it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// Looks only: reads Chausar's data.
    Viewer,
    /// Works alongside the owner and can delete their own chat messages and notes. Changes to settings,
    /// permissions, devices and connections, and answering requests, stay with the owner.
    Member,
    /// Everything.
    Owner,
}
impl Role {
    pub fn allows(self, effect: Effect) -> bool {
        match self {
            Role::Owner => true,
            Role::Member => !matches!(effect, Effect::Admin | Effect::Delete),
            Role::Viewer => effect <= Effect::Fetch,
        }
    }
    /// Whether this operation is open to the role at all. What one call would do is judged with it.
    pub fn may_call(self, op: &crate::op::Operation) -> bool {
        self.may_call_with_effect(op, op.spec.effect)
    }
    fn may_call_with_effect(self, op: &crate::op::Operation, effect: Effect) -> bool {
        // Viewers can give up their own session or membership or update their own reader state.
        // Dynamic tools keep their ordinary checks.
        let sign_out = matches!(op.spec.name.as_str(), "devices.sign_out" | "devices.leave_server")
            && !op.spec.agent
            && op.spec.effect == Effect::Admin
            && effect == Effect::Admin;
        let reader_state =
            matches!(op.spec.name.as_str(), "dashboards.reader_save" | "conversations.set_channel_alerts")
                && !op.spec.agent
                && op.spec.effect == Effect::Write
                && effect == Effect::Write;
        // These handlers check the author or private reader grant and current chat access.
        let own_chat_record = self == Role::Member
            && matches!(op.spec.name.as_str(), "messages.remove" | "conversations.forget_member_memory")
            && !op.spec.agent
            && op.spec.effect == Effect::Delete
            && effect == Effect::Delete;
        (self.allows(effect) || sign_out || reader_state || own_chat_record)
            && (self == Role::Owner || !op.owners_only())
    }
}
impl Actor {
    pub fn system(name: &str) -> Self {
        Actor::System { name: name.into() }
    }
    pub fn agent_id(&self) -> Option<&str> {
        match self {
            Actor::Agent { agent_id, .. } => Some(agent_id),
            _ => None,
        }
    }
    pub fn workflow_id(&self) -> Option<&str> {
        match self {
            Actor::Workflow { workflow_id, .. } => Some(workflow_id),
            _ => None,
        }
    }
    pub fn reach(&self) -> Option<&Reach> {
        match self {
            Actor::Workflow { reach, .. } => reach.as_ref(),
            _ => None,
        }
    }
    pub fn run_id(&self) -> Option<&str> {
        match self {
            Actor::Agent { run_id, .. } | Actor::Workflow { run_id, .. } => Some(run_id),
            _ => None,
        }
    }
    pub fn step(&self) -> Option<&str> {
        match self {
            Actor::Workflow { step, .. } => step.as_deref(),
            _ => None,
        }
    }
}
impl std::fmt::Display for Actor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Actor::Owner => f.write_str("owner"),
            Actor::Agent { agent_id, .. } => write!(f, "agent:{agent_id}"),
            Actor::Workflow { workflow_id, .. } => write!(f, "workflow:{workflow_id}"),
            Actor::System { name } => write!(f, "system:{name}"),
            Actor::Person { device_id, .. } => write!(f, "person:{device_id}"),
        }
    }
}

#[async_trait::async_trait]
pub trait Subscriber: Send + Sync {
    /// At-least-once, in order. Make it idempotent or enqueue a deduplicated job.
    async fn on_event(&self, k: &Kernel, e: &Event) -> Result<()>;
}

/// A message on its way out: who it goes to, and the record (type, id) it is written for.
pub struct Writing<'a> {
    pub to: &'a crate::address::Address,
    pub about: Option<(&'a str, &'a str)>,
}

/// One exact message somebody wants to let go: looked at when it is approved, and again when it leaves.
pub struct Releasing<'a> {
    pub to: &'a crate::address::Address,
    /// The record (type, id) it is written for.
    pub about: Option<(&'a str, &'a str)>,
    /// What it says it is for.
    pub purpose: &'a str,
    /// Files go with it.
    pub files: bool,
    /// The prepared message this is. `None`: written straight into the inbox.
    pub prepared: Option<Drafted<'a>>,
}
/// A message prepared in a sequence, as it is now.
pub struct Drafted<'a> {
    pub sequence: &'a str,
    pub step: &'a str,
    pub connection_id: &'a str,
    /// Names these exact words, recipient, account and time in this revision. Changing any of it, or
    /// changing it and back again, gives another.
    pub version: &'a str,
    pub revised_at: Ms,
}
/// Why a message may not be let go, by whoever and in whatever way it is approved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Withheld {
    /// Somebody whose yes it needs has not given it for exactly this.
    NotYet(String),
    /// No yes can let it go as it is. It has to be changed first.
    Never(String),
}
impl Withheld {
    pub fn why(&self) -> &str {
        match self {
            Withheld::NotYet(w) | Withheld::Never(w) => w,
        }
    }
}

/// A record's proposed stage, checked in the same transaction as the change.
pub struct RecordStage<'a> {
    pub actor: &'a Actor,
    pub type_: &'a str,
    pub fields: &'a serde_json::Map<String, Value>,
    /// Absent when the record is being created in this stage.
    pub event: Option<&'a str>,
    pub reason: Option<&'a str>,
    pub to: &'a str,
}

/// A feature area. Implement in its own crate and list it in `chausar-cli`'s engine assembly.
#[async_trait::async_trait]
pub trait Module: Send + Sync {
    fn name(&self) -> &'static str;
    fn migrations(&self) -> Vec<Migration> {
        vec![]
    }
    fn register(&self, s: &mut Setup);
    /// Start timers, reconnect things. Runs after every module has registered.
    async fn start(&self, _k: &Kernel) -> Result<()> {
        Ok(())
    }
    /// First pass of forgetting: what this module knows about the same person (more addresses,
    /// chat accounts, record ids, published copies). Follow only firm links, such as the same
    /// record or a verified address, never a matching name. Called until nothing new appears.
    fn also_known(&self, _c: &Connection, _f: &crate::forget::Forget) -> Result<crate::forget::Known> {
        Ok(Default::default())
    }
    /// Second pass: remove the person from this module's own records, inside the one transaction
    /// `Kernel::forget` opens for every module. Return what was kept on purpose and why, or `None`
    /// (the default) to say this module has no hook yet.
    fn forget(
        &self,
        _tx: &crate::Tx,
        _f: &crate::forget::Forget,
    ) -> Result<Option<Vec<crate::forget::Kept>>> {
        Ok(None)
    }
    /// What this module holds about the person `Kernel::recognise` found, for the file they may ask
    /// for: what goes in, and what is left out on purpose with a count and why. Reads only: the
    /// connection refuses anything else, and the hook must write nothing on disk either. Find the
    /// rows as `forget` does (`forget::Read` lets one lookup serve both). `None` (the default): no
    /// hook yet, and the file says this module was not looked at.
    fn held(
        &self,
        _c: &crate::forget::ReadOnly<'_>,
        _f: &crate::forget::Forget,
    ) -> Result<Option<crate::forget::Held>> {
        Ok(None)
    }
    /// A record of this module that an input names, as a yes would be tied to it: its name, what a
    /// person would want to know changed, and a version that changes with that. Answer for records
    /// whose rows change by themselves (counters, last seen) or that live in more than one table (an
    /// invoice and its lines). `None` (the default): the kernel stamps the row it finds by id, without
    /// its bookkeeping columns (`shown::stamp_row`).
    fn stamp(&self, _c: &Connection, _ws: &str, _id: &str) -> Result<Option<crate::shown::Stamp>> {
        Ok(None)
    }
    /// Why nobody may write to this person, or for this record, at the moment. Asked by the last
    /// look before any message leaves, whoever wrote it, so a module need not trust everyone to come
    /// through its own door. Answer from the state of your records, in the owner's words. An error
    /// stops the message.
    fn leave_alone(&self, _c: &Connection, _ws: &str, _m: &Writing) -> Result<Option<String>> {
        Ok(None)
    }
    /// Why this exact message may not be let go, besides what outreach checks itself: such as a yes that
    /// somebody other than the owner has to give. Asked in the transaction that approves a message,
    /// one by one or many at once, and again in the one that takes it on its way, so no other door
    /// leads round it. An error stops the message.
    fn withheld(&self, _c: &Connection, _ws: &str, _m: &Releasing) -> Result<Option<Withheld>> {
        Ok(None)
    }
    /// Stop this workspace's open runs in the transaction that closes admission.
    fn pause_workspace(&self, _tx: &crate::Tx, _ws: &str) -> Result<u32> {
        Ok(0)
    }
    /// Skip occurrences that fell due while the owner had work paused.
    fn resume_workspace(&self, _tx: &crate::Tx, _ws: &str) -> Result<()> {
        Ok(())
    }
    /// What would start in workspace `ws` if it woke now: agents that may act without asking, live
    /// workflows and routines with their next time, sequences under way, shares, connections that
    /// need signing in again. Say each in the owner's words; `Waking::otherwise` is what `wake`
    /// does to it unless the owner keeps it. Return `Some(vec![])` when nothing would; the default
    /// `None` means "no hook yet", and the owner is told this module was not checked.
    fn waking(&self, _c: &Connection, _ws: &str) -> Result<Option<Vec<crate::hold::Waking>>> {
        Ok(None)
    }
    /// The workspace wakes: apply `otherwise` to everything `waking` listed that `keep` does not
    /// keep, and start again what should run (timers of work that arrived without its jobs). In the
    /// one transaction `Kernel::wake` opens; the list was just checked to be what the owner saw.
    fn wake(&self, _tx: &crate::Tx, _ws: &str, _keep: &crate::hold::Keep) -> Result<()> {
        Ok(())
    }
}

type DefaultAutonomy = Arc<dyn Fn(&Connection, &Actor, &str) -> Result<Autonomy> + Send + Sync>;
type Hands = Arc<dyn Fn(&Connection, &Actor) -> Result<Vec<String>> + Send + Sync>;
type Gate = Arc<dyn Fn(&Connection, &Actor) -> Result<Option<Error>> + Send + Sync>;
type StageCheck = fn(&Connection, &str, &RecordStage<'_>) -> Result<serde_json::Map<String, Value>>;

#[derive(Default)]
pub struct Setup {
    pub ops: Registry,
    jobs: HashMap<String, Arc<dyn JobHandler>>,
    machines: BTreeMap<String, MachineInfo>,
    subscribers: Vec<(String, Vec<String>, Arc<dyn Subscriber>)>,
    sources: Vec<(String, Arc<dyn ToolSource>)>,
    ext: HashMap<TypeId, Arc<dyn Any + Send + Sync>>,
    autonomy: Option<DefaultAutonomy>,
    hands: Option<Hands>,
    gate: Option<Gate>,
    stage_checks: Vec<StageCheck>,
    people: Option<crate::people::PeopleFn>,
    member_write: Option<crate::db::MemberWrite>,
    agent_scope: Option<crate::people::agents::AgentScopeFn>,
    ties: Vec<crate::people::agents::TieFn>,
}
impl Setup {
    pub fn job(&mut self, kind: &str, h: impl JobHandler + 'static) {
        assert!(self.jobs.insert(kind.into(), Arc::new(h)).is_none(), "job kind {kind} registered twice");
    }
    pub fn machine<M: Machine>(&mut self) {
        self.machines.insert(M::NAME.into(), describe::<M>());
    }
    /// Durable subscription to event topics. Empty topics means everything.
    pub fn subscribe(&mut self, name: &str, topics: &[&str], s: impl Subscriber + 'static) {
        self.subscribers.push((name.into(), topics.iter().map(|t| t.to_string()).collect(), Arc::new(s)));
    }
    pub fn tools(&mut self, name: &str, s: impl ToolSource + 'static) {
        self.sources.push((name.into(), Arc::new(s)));
    }
    /// Share a service with other modules: `k.ext::<BrowserHub>()`.
    pub fn provide<T: Send + Sync + 'static>(&mut self, t: Arc<T>) {
        self.ext.insert(TypeId::of::<T>(), t);
    }
    /// How to find an actor's autonomy level (the agents module owns this).
    pub fn autonomy(
        &mut self,
        f: impl Fn(&Connection, &Actor, &str) -> Result<Autonomy> + Send + Sync + 'static,
    ) {
        self.autonomy = Some(Arc::new(f));
    }
    /// Why an actor may not change anything at the moment (the agents module owns this: plan first).
    /// Worked out from the record at every call that would, however the call got here.
    pub fn gate(&mut self, f: impl Fn(&Connection, &Actor) -> Result<Option<Error>> + Send + Sync + 'static) {
        self.gate = Some(Arc::new(f));
    }
    /// Register a module's rules and authoritative field updates for a record stage.
    pub fn record_stage(&mut self, check: StageCheck) {
        self.stage_checks.push(check);
    }
    /// Which agents had a hand in what an agent is doing now (the agents module owns this).
    /// Which workspaces a paired device may see (the server owns devices). `Ok(None)` for a device
    /// that does not exist.
    pub fn people(
        &mut self,
        f: impl Fn(&Connection, &str) -> Result<Option<crate::people::Theirs>> + Send + Sync + 'static,
    ) {
        self.people = Some(Arc::new(f));
    }
    /// Check a paired sender again at the point of delivery.
    pub fn member_write(&mut self, f: fn(&Connection, &str, &str) -> Result<bool>) {
        self.member_write = Some(f);
    }
    /// Which agents the owner chose for a device in a workspace (the server owns devices).
    pub fn agent_scope(&mut self, f: crate::people::agents::AgentScopeFn) {
        self.agent_scope = Some(f);
    }
    /// Whose this module's records are, among the agents. Each module answers for the ids it makes.
    pub fn ties(&mut self, f: crate::people::agents::TieFn) {
        self.ties.push(f);
    }
    pub fn hands(&mut self, f: impl Fn(&Connection, &Actor) -> Result<Vec<String>> + Send + Sync + 'static) {
        self.hands = Some(Arc::new(f));
    }
}

/// Where this engine keeps its files.
#[derive(Debug, Clone)]
pub struct Home(PathBuf);
impl Home {
    pub fn new(p: impl Into<PathBuf>) -> Self {
        Home(p.into())
    }
    pub fn root(&self) -> &Path {
        &self.0
    }
    /// A named directory under the home, created on first use.
    pub fn dir(&self, name: &str) -> Result<PathBuf> {
        let p = self.0.join(name);
        std::fs::create_dir_all(&p)?;
        Ok(p)
    }
}

#[derive(Clone)]
pub struct Kernel(Arc<Inner>);
/// A kernel that does not keep it open (`testkit::seen`).
pub(crate) struct WeakKernel(std::sync::Weak<Inner>);
impl WeakKernel {
    pub(crate) fn upgrade(&self) -> Option<Kernel> {
        self.0.upgrade().map(Kernel)
    }
}
impl Kernel {
    pub(crate) fn downgrade(&self) -> WeakKernel {
        WeakKernel(Arc::downgrade(&self.0))
    }
}
struct Inner {
    db: Db,
    clock: Clock,
    home: Home,
    setup: Setup,
    vault: Vault,
    signals: broadcast::Sender<Arc<Signal>>,
    runner: Arc<Runner>,
    stop: CancellationToken,
    started: OnceLock<()>,
    modules: Vec<Box<dyn Module>>,
}

pub struct Options {
    pub home: Home,
    pub clock: Clock,
    pub sealer: Arc<dyn Sealer>,
    /// Jobs running at once.
    pub slots: usize,
}

impl Kernel {
    /// Open the database, migrate it and register every module. Nothing runs until `start`.
    pub fn open(opts: Options, modules: Vec<Box<dyn Module>>) -> Result<Kernel> {
        let fresh = !opts.home.root().join("chausar.sqlite").exists();
        let mut db = Db::open(&opts.home.root().join("chausar.sqlite"), opts.clock.clone())?;
        let mut setup = Setup::default();
        let mut migrations = crate::base::MIGRATIONS.to_vec();
        crate::base::register(&mut setup);
        for m in &modules {
            migrations.extend(m.migrations());
            m.register(&mut setup);
        }
        db.member_write = setup.member_write;
        db.agent_scope = setup.agent_scope;
        db.chat_readers = setup.ext.get(&TypeId::of::<ChatReaders>()).and_then(|v| v.downcast_ref()).copied();
        // A queue advances inside a transaction, including on restart. Pass
        // only the pure catalogue reader through, never a live client.
        db.choices = setup
            .ext
            .get(&TypeId::of::<crate::tool_choice::ToolChoices>())
            .and_then(|v| v.downcast_ref())
            .copied();
        db.media = setup
            .ext
            .get(&TypeId::of::<crate::paid_media::PendingMedia>())
            .and_then(|v| v.downcast_ref())
            .copied();
        db.migrate(&migrations)?;
        db.track_browser_signins(opts.home.root())?;
        let (signals, _) = broadcast::channel(8192);
        let k = Kernel(Arc::new(Inner {
            vault: Vault::new(db.clone(), opts.sealer),
            db,
            clock: opts.clock,
            home: opts.home,
            setup,
            signals,
            runner: Arc::new(Runner::new(opts.slots.max(1))),
            stop: CancellationToken::new(),
            started: OnceLock::new(),
            modules,
        }));
        crate::base::ensure_first_workspace(&k)?;
        crate::mark::check(&k, fresh)?;
        Ok(k)
    }
    pub(crate) fn modules(&self) -> &[Box<dyn Module>] {
        &self.0.modules
    }
    /// The record with this id in this workspace, stamped for a yes: by the module that answers for
    /// it, else by the row the kernel finds.
    pub fn stamp(&self, c: &Connection, ws: &str, id: &str) -> Result<Option<crate::shown::Stamp>> {
        for m in self.modules() {
            if let Some(s) = m.stamp(c, ws, id).map_err(|e| e.detail(format!("stamping in {}", m.name())))? {
                return Ok(Some(s));
            }
        }
        crate::shown::stamp_row(c, ws, id)
    }

    /// The first reason any module has why this message may not go now. See `Module::leave_alone`.
    pub fn leave_alone(&self, c: &Connection, ws: &str, m: &Writing) -> Result<Option<String>> {
        for x in self.modules() {
            if let Some(why) =
                x.leave_alone(c, ws, m).map_err(|e| e.detail(format!("asking {}", x.name())))?
            {
                return Ok(Some(why));
            }
        }
        Ok(None)
    }

    /// The first reason any module has why this exact message may not be let go. See `Module::withheld`.
    pub fn withheld(&self, c: &Connection, ws: &str, m: &Releasing) -> Result<Option<Withheld>> {
        for x in self.modules() {
            if let Some(why) = x.withheld(c, ws, m).map_err(|e| e.detail(format!("asking {}", x.name())))? {
                return Ok(Some(why));
            }
        }
        Ok(None)
    }

    pub fn check_record_stage(
        &self,
        tx: &crate::Tx,
        ws: &str,
        stage: &RecordStage<'_>,
    ) -> Result<serde_json::Map<String, Value>> {
        let mut fields = serde_json::Map::new();
        for check in &self.0.setup.stage_checks {
            fields.extend(check(tx, ws, stage)?);
        }
        Ok(fields)
    }

    /// Recover interrupted work, then start subscribers, modules and the job runner.
    pub async fn start(&self) -> Result<()> {
        if self.0.started.set(()).is_err() {
            return Ok(());
        }
        crate::mark::keep_writing(self.clone());
        let lost = self.db().write(crate::external::recover)?;
        if lost > 0 {
            tracing::warn!(lost, "external actions with unknown outcome after restart");
        }
        approval::recover(self)?;
        self.db().write(|tx| Ok(tx.execute("UPDATE jobs SET lease_until=0 WHERE state='running'", [])?))?;
        // A subscriber seen for the first time starts with what happens from now on. That point is set
        // here and not when its task gets its turn, or it would miss what happened in between.
        self.db().write(|tx| {
            let last: i64 = tx.query_row("SELECT coalesce(max(seq),0) FROM events", [], |r| r.get(0))?;
            for (name, _, _) in &self.0.setup.subscribers {
                tx.execute("INSERT OR IGNORE INTO event_cursors(name,seq) VALUES(?,?)", params![name, last])?;
            }
            Ok(())
        })?;
        for (name, topics, s) in &self.0.setup.subscribers {
            tokio::spawn(pump(self.clone(), name.clone(), topics.clone(), s.clone()));
        }
        for m in &self.0.modules {
            m.start(self).await.map_err(|e| e.detail(format!("starting {}", m.name())))?;
        }
        let (k, r) = (self.clone(), self.0.runner.clone());
        tokio::spawn(r.run(k));
        let k = self.clone();
        tokio::spawn(async move {
            // Wake the runner as soon as a job is queued instead of waiting for its poll.
            let mut rx = k.db().watch();
            loop {
                tokio::select! {
                    _ = k.0.stop.cancelled() => break,
                    r = rx.recv() => match r {
                        Ok(e) if e.topic == "jobs" => {
                            if e.data.get("to").and_then(Value::as_str) == Some("cancelled") { k.0.runner.stop_job(&e.entity_id); }
                            k.0.runner.poke();
                        }
                        Err(broadcast::error::RecvError::Closed) => break,
                        _ => {}
                    }
                }
            }
        });
        Ok(())
    }
    /// Ask everything to stop. In-flight jobs go back to the queue.
    pub async fn shutdown(&self) {
        self.0.stop.cancel();
        // How far the data has come, written before anything else can stop.
        if let Err(e) = crate::mark::write(self) {
            tracing::warn!(error = ?e, "could not write how far the data has come at stop");
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    pub fn stopping(&self) -> CancellationToken {
        self.0.stop.clone()
    }
    pub fn db(&self) -> &Db {
        &self.0.db
    }
    pub fn clock(&self) -> &Clock {
        &self.0.clock
    }
    pub fn now(&self) -> crate::clock::Ms {
        self.0.clock.now()
    }
    pub fn home(&self) -> &Home {
        &self.0.home
    }
    pub fn vault(&self) -> &Vault {
        &self.0.vault
    }
    pub fn ops(&self) -> &Registry {
        &self.0.setup.ops
    }
    pub fn machines(&self) -> Vec<MachineInfo> {
        self.0.setup.machines.values().cloned().collect()
    }
    pub fn ext<T: Send + Sync + 'static>(&self) -> Option<Arc<T>> {
        self.0.setup.ext.get(&TypeId::of::<T>()).cloned().and_then(|a| a.downcast::<T>().ok())
    }
    /// Live news about something in workspace `ws` (`None` only for news about the whole engine).
    pub fn signal(&self, ws: Option<&str>, channel: &str, kind: &str, data: Value) {
        let _ = self.0.signals.send(Arc::new(Signal {
            workspace_id: ws.map(str::to_string),
            channel: channel.into(),
            kind: kind.into(),
            data,
        }));
    }
    pub fn signals(&self) -> broadcast::Receiver<Arc<Signal>> {
        self.0.signals.subscribe()
    }
    pub(crate) fn people_fn(&self) -> Option<&crate::people::PeopleFn> {
        self.0.setup.people.as_ref()
    }
    pub(crate) fn ties(&self) -> &[crate::people::agents::TieFn] {
        &self.0.setup.ties
    }
    pub(crate) fn job_handler(&self, kind: &str) -> Option<Arc<dyn JobHandler>> {
        self.0.setup.jobs.get(kind).cloned()
    }
    pub(crate) fn job_kinds(&self) -> Vec<&str> {
        self.0.setup.jobs.keys().map(String::as_str).collect()
    }
    pub fn ctx(&self, actor: Actor, workspace: Option<&str>) -> Ctx {
        Ctx {
            k: self.clone(),
            paired: matches!(actor, Actor::Person { .. }),
            protected_device: None,
            authenticated_device: None,
            remote: false,
            local_script: false,
            model_request: None,
            desktop_question: None,
            direct_saved_signins: None,
            client_connection: None,
            actor,
            workspace: workspace.map(str::to_string),
            cancel: self.0.stop.child_token(),
            yes: None,
            agent_email_grant: None,
            call: None,
            approval_deadline: None,
            person_door: None,
            write_check: None,
            optional_fetch: OptionalFetch::Allowed,
            asked: Default::default(),
            held: Default::default(),
        }
    }
    pub(crate) fn ctx_for_job(&self, job: &Job) -> Ctx {
        self.ctx(Actor::system(&job.kind), job.workspace_id.as_deref())
    }
    /// Agent tools offered in this context, including run-time sources.
    pub async fn tools(&self, ctx: &Ctx) -> Result<Vec<ToolSpec>> {
        // The registry is immutable here, so predicates can do their own database reads.
        let mut out: Vec<ToolSpec> = self
            .ops()
            .iter()
            .filter(|o| {
                o.spec.agent && !crate::saved_signins::is_operation(&o.spec.name) && o.discoverable(ctx)
            })
            .map(|o| o.spec.clone())
            .collect();
        for (name, s) in &self.0.setup.sources {
            match s.tools(ctx).await {
                Ok(t) => out.extend(t.into_iter().filter(|t| !crate::saved_signins::is_operation(&t.name))),
                Err(e) => tracing::warn!(source = %name, error = ?e, "tool source unavailable"),
            }
        }
        Ok(out)
    }
}

fn no_tool(name: &str) -> Error {
    Error::new(Code::NotFound, format!("There is no tool called \"{name}\"."))
        .recovery("Use tools.search to find the right one.")
}

type WriteCheck = Arc<dyn Fn(&Connection) -> Result<()> + Send + Sync>;

#[derive(Clone, Copy)]
enum OptionalFetch {
    Allowed,
    Blocked,
    Running,
}

/// The transport's connection identity for operations that must end on disconnect.
#[derive(Clone)]
pub struct ClientConnection(Arc<CancellationToken>);

impl ClientConnection {
    pub fn new(closed: CancellationToken) -> Self {
        Self(Arc::new(closed))
    }

    pub fn is_open(&self) -> bool {
        !self.0.is_cancelled()
    }

    pub fn matches(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

/// Authority, workspace and cancellation for one line of work.
#[derive(Clone)]
pub struct Ctx {
    pub k: Kernel,
    pub actor: Actor,
    paired: bool,
    protected_device: Option<String>,
    authenticated_device: Option<String>,
    remote: bool,
    local_script: bool,
    /// The request bound by a text-only client transport, never by operation input.
    model_request: Option<String>,
    /// Set by the desktop dashboard operation after checking the installed grant.
    desktop_question: Option<String>,
    /// Only set in the context passed to a single saved sign-in handler.
    direct_saved_signins: Option<crate::saved_signins::Direct>,
    client_connection: Option<ClientConnection>,
    workspace: Option<String>,
    pub cancel: CancellationToken,
    yes: Option<String>,
    agent_email_grant: Option<policy::AgentEmailGrant>,
    /// The agent's tool call this is done for, kept with every receipt it leads to.
    call: Option<String>,
    /// A workflow step that waits for a decision may have an earlier cutoff.
    approval_deadline: Option<Ms>,
    /// Recheck the paired device’s grant and the records it named inside writes.
    person_door: Option<Arc<crate::people::Door>>,
    write_check: Option<WriteCheck>,
    optional_fetch: OptionalFetch,
    /// Set when the operation running asks for the caller's workspace (see `people`).
    asked: Arc<std::sync::atomic::AtomicBool>,
    /// Set once the records an approved call was tied to were found unchanged inside its first
    /// transaction (`Ctx::write`).
    held: Arc<std::sync::atomic::AtomicBool>,
}
impl Ctx {
    pub fn agent_email_grant(&self) -> Option<&policy::AgentEmailGrant> {
        self.agent_email_grant.as_ref()
    }

    pub fn with_client_connection(mut self, connection: ClientConnection) -> Self {
        self.client_connection.get_or_insert(connection);
        self
    }

    pub fn client_connection(&self) -> Option<&ClientConnection> {
        self.client_connection.as_ref().filter(|connection| connection.is_open())
    }

    pub fn with_desktop_question(mut self, key: String) -> Self {
        self.desktop_question = Some(key);
        self
    }

    pub fn desktop_question(&self) -> Option<&str> {
        self.desktop_question.as_deref()
    }

    pub fn with_model_request(mut self, request: String) -> Self {
        self.model_request = Some(request);
        self
    }

    pub fn model_request(&self) -> Option<&str> {
        self.model_request.as_deref()
    }

    /// Paired owners also use Actor::Owner. Retain their origin across nested calls
    /// so an operation reserved for the host can tell them apart.
    pub fn is_paired(&self) -> bool {
        self.paired
    }

    /// Set by authenticated transports, never from an operation's input.
    pub fn with_paired(mut self, paired: bool) -> Self {
        self.paired |= paired;
        self
    }

    /// Only the authenticated transport can supply this identity. A paired
    /// connection without direct loopback or TLS keeps no screen access.
    pub fn with_device(mut self, device: Option<&str>, protected: bool) -> Self {
        if let Some(id) = device {
            self.paired = true;
            self.authenticated_device.get_or_insert_with(|| id.to_owned());
            if protected && self.protected_device.is_none() {
                self.protected_device = Some(id.to_owned());
            }
        }
        self
    }

    /// The device authenticated by the transport, including a relayed owner device.
    pub fn authenticated_device(&self) -> Option<&str> {
        self.authenticated_device.as_deref()
    }

    pub fn protected_device(&self) -> Option<&str> {
        self.protected_device.as_deref()
    }

    /// A connection can lose host privileges, never gain them in a nested call.
    pub fn with_remote_origin(mut self, remote: bool) -> Self {
        self.remote |= remote;
        self
    }

    pub fn is_host_owner(&self) -> bool {
        matches!(self.actor, Actor::Owner) && !self.remote && !self.paired
    }

    /// Set by the local script transport after authenticating the host owner.
    pub fn with_local_script(mut self) -> Self {
        self.local_script = true;
        self
    }

    pub fn is_local_script(&self) -> bool {
        self.local_script && self.is_host_owner()
    }

    pub fn is_direct_saved_signins(&self) -> bool {
        self.saved_signins_session().is_some()
    }

    pub fn saved_signins_session(&self) -> Option<&crate::saved_signins::Session> {
        self.direct_saved_signins
            .as_ref()
            .filter(|direct| self.is_host_owner() && direct.session.live())
            .map(|direct| &direct.session)
    }

    pub fn saved_signins_access(&self) -> Option<&crate::saved_signins::Access> {
        self.direct_saved_signins.as_ref().map(|direct| &direct.access)
    }

    /// The dedicated authenticated desktop POST is the only transport allowed
    /// to call this. Normally a call can prepare facts, a preview or an approval.
    /// These handlers instead receive their input directly, once.
    pub async fn call_saved_signins(
        &self,
        session: &crate::saved_signins::Session,
        name: &str,
        input: Value,
    ) -> Result<Value> {
        self.call_saved_signins_rechecking(session, name, input, || Ok(())).await
    }

    /// Recheck the transport's admission before the final lease and reset checks.
    pub async fn call_saved_signins_rechecking(
        &self,
        session: &crate::saved_signins::Session,
        name: &str,
        input: Value,
        recheck: impl FnOnce() -> Result<()>,
    ) -> Result<Value> {
        use crate::saved_signins::{Direct, NAMES, denied, private_error};

        if !self.is_host_owner()
            || self.direct_saved_signins.is_some()
            || self.yes.is_some()
            || self.call.is_some()
            || self.model_request.is_some()
            || self.desktop_question.is_some()
            || !NAMES.contains(&name)
            || !session.live()
        {
            return Err(denied());
        }
        let scope = self.workspace.as_deref().zip(input.get("profile").and_then(Value::as_str));
        let access = self.k.db().saved_signin_access(scope);
        let op = self.k.ops().get(name).ok_or_else(|| private_error(Code::Unavailable))?;
        if op.spec.effect > Effect::Fetch
            && self.read(|c| self.held_back(c)).map_err(|e| private_error(e.code))?.is_some()
        {
            return Err(denied());
        }
        crate::shape::check(&op.spec.input_schema, &input).map_err(|e| private_error(e.code))?;
        let mut run = self.fresh();
        run.direct_saved_signins = Some(Direct { session: session.clone(), access: access.clone() });
        let work = (op.handler)(run, input);
        let result = tokio::select! {
            biased;
            _ = self.cancel.cancelled() => Err(private_error(Code::Cancelled)),
            answer = tokio::time::timeout(Duration::from_secs(op.spec.timeout_secs), work) =>
                answer.map_err(|_| private_error(Code::Timeout)).and_then(|result| result.map_err(|e| private_error(e.code))),
        };
        if self.cancel.is_cancelled() {
            session.close();
            return Err(private_error(Code::Cancelled));
        }
        if result.as_ref().is_err_and(|error| matches!(error.code, Code::Cancelled | Code::Timeout)) {
            session.close();
            return result;
        }
        if result.is_ok() {
            recheck()?;
        }
        let _attached = session
            .at_commit(|| access.current().then_some(()).ok_or_else(|| private_error(Code::NotAllowedNow)))?;
        result
    }

    /// How far this actor may go here without being asked.
    pub fn autonomy(&self) -> Result<Autonomy> {
        self.k.db().read(|db| self.autonomy_in(db))
    }

    fn autonomy_in(&self, db: &Connection) -> Result<Autonomy> {
        let own = match &self.k.0.setup.autonomy {
            Some(f) => f(db, &self.actor, self.workspace()?)?,
            None => Autonomy::default(),
        };
        Ok(self.actor.reach().map_or(own, |r| own.min(r.autonomy)))
    }
    /// The agents whose work this is: whoever acts, and everyone who wrote, changed or started what it
    /// is doing. Rules about any of them hold; permission counts only when it covers them all.
    pub fn hands(&self, c: &Connection) -> Result<Vec<String>> {
        let mut out = match (&self.actor, &self.k.0.setup.hands) {
            (Actor::Workflow { reach: Some(r), .. }, _) => r.agents.clone(),
            (a @ Actor::Agent { .. }, Some(f)) => f(c, a)?,
            _ => vec![],
        };
        if let Some(me) = self.actor.agent_id()
            && !out.iter().any(|a| a == me)
        {
            out.insert(0, me.into());
        }
        Ok(out)
    }
    /// The owner's yes this call is running under, if it needed one. An operation that only
    /// schedules something keeps it and hands it to [`Ctx::call_under`] when the time comes.
    pub fn approval(&self) -> Option<&str> {
        self.yes.as_deref()
    }
    /// The same context, telling afresh whether the next operation asks for the workspace.
    pub(crate) fn fresh(&self) -> Ctx {
        Ctx { asked: Default::default(), ..self.clone() }
    }
    /// Whether the operation run with this context asked for the caller's workspace.
    pub fn asked_for_workspace(&self) -> bool {
        self.asked.load(std::sync::atomic::Ordering::Relaxed)
    }
    pub(crate) fn under(mut self, approval_id: &str) -> Self {
        self.yes = Some(approval_id.into());
        self.held = Default::default();
        self
    }
    pub fn workspace(&self) -> Result<&str> {
        self.asked.store(true, std::sync::atomic::Ordering::Relaxed);
        self.workspace.as_deref().ok_or_else(|| Error::invalid("Choose a workspace first."))
    }
    pub fn workspace_opt(&self) -> Option<String> {
        self.asked.store(true, std::sync::atomic::Ordering::Relaxed);
        self.workspace.clone()
    }
    pub fn with_cancel(mut self, t: CancellationToken) -> Self {
        self.cancel = t;
        self
    }
    /// Set by the agents module to the call it has written down, never from an operation's input.
    pub fn with_tool_call(mut self, id: &str) -> Self {
        self.call = Some(id.into());
        self
    }
    /// Host-assigned receipt identity. Operation inputs cannot choose it.
    pub fn tool_call(&self) -> Option<&str> {
        self.call.as_deref()
    }
    /// Only the workflow runner sets this, never a tool argument.
    pub fn with_approval_wait(mut self, deadline: Option<Ms>) -> Self {
        self.approval_deadline = Some(deadline.unwrap_or(Ms::MAX));
        self
    }
    fn review_until(&self, tool: &str) -> Option<Ms> {
        // A side proposal remains available after the turn finishes. Other
        // synthetic actors (scheduled deliveries, etc.) have no waiting turn.
        if self.actor.agent_id().is_some()
            && (self.call.is_some() || tool == approval::native::TOOL)
            && tool != "messages.request_side_work"
        {
            return self.approval_deadline.or(Some(Ms::MAX));
        }
        self.approval_deadline
    }
    pub fn with_actor(mut self, a: Actor) -> Self {
        self.actor = a;
        self
    }
    pub fn read<T>(&self, f: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        self.k.db().read(f)
    }
    /// Apply the usual list visibility rules before a row takes up a place in a page.
    pub fn list_item_visible(&self, item: &impl serde::Serialize) -> Result<bool> {
        match &self.person_door {
            Some(door) => door.list_item_visible(&self.k, item),
            None => Ok(true),
        }
    }

    /// Keep a feature's authorization check inside the transaction of a delegated operation.
    pub fn with_write_check(
        mut self,
        check: impl Fn(&Connection) -> Result<()> + Send + Sync + 'static,
    ) -> Self {
        let prior = self.write_check.take();
        self.write_check = Some(Arc::new(move |db| {
            if let Some(prior) = &prior {
                prior(db)?;
            }
            check(db)
        }));
        self
    }
    /// A change in one transaction. Under the owner's yes, the first one first checks that every
    /// record the yes was tied to is as it was (`Ctx::hold_to_yes`), so nothing slips in between the
    /// last look and the act.
    pub fn write<T>(&self, f: impl FnOnce(&crate::db::Tx) -> Result<T>) -> Result<T> {
        self.write_guarded(f, || Ok(()))
    }

    /// Commit an operation wholly performed in this transaction together with its approved result.
    /// A restart can then distinguish a committed change from one that still needs to run.
    pub fn write_with_approval_result<T: serde::Serialize>(
        &self,
        tool: &str,
        f: impl FnOnce(&crate::db::Tx) -> Result<T>,
    ) -> Result<T> {
        self.write(|tx| {
            let result = f(tx)?;
            if let Some(id) = &self.yes
                && crate::approval::get(tx, id)?.tool == tool
            {
                crate::approval::complete(tx, id, &Ok(serde_json::to_value(&result)?))?;
            }
            Ok(result)
        })
    }

    /// Check an interactive write again after its rollback marks have reached disk.
    pub fn write_saved_signins<T>(
        &self,
        unlock_until: Option<std::time::Instant>,
        f: impl FnOnce(&crate::db::Tx) -> Result<T>,
    ) -> Result<T> {
        self.write_guarded(
            |tx| {
                self.saved_signins_guard(unlock_until).map(drop)?;
                f(tx)
            },
            || self.saved_signins_guard(unlock_until),
        )
    }

    /// Keep desktop detach on one side of a synchronous private browser dispatch.
    /// The caller holds the vault unlock and the workspace's write transaction.
    pub fn use_saved_signins<T>(
        &self,
        until: std::time::Instant,
        dispatch: impl FnOnce() -> Result<T>,
    ) -> Result<T> {
        let _attached = self.saved_signins_guard(Some(until))?;
        dispatch()
    }

    fn saved_signins_guard(
        &self,
        unlock_until: Option<std::time::Instant>,
    ) -> Result<std::sync::MutexGuard<'_, Option<std::time::Instant>>> {
        use crate::saved_signins::{denied, private_error};
        let direct =
            self.direct_saved_signins.as_ref().filter(|_| self.is_host_owner()).ok_or_else(denied)?;
        direct.session.at_commit(|| {
            if self.cancel.is_cancelled() || self.k.stopping().is_cancelled() {
                return Err(private_error(Code::Cancelled));
            }
            if !direct.access.current()
                || unlock_until.is_some_and(|until| std::time::Instant::now() >= until)
            {
                return Err(private_error(Code::NotAllowedNow));
            }
            Ok(())
        })
    }

    fn write_guarded<T, G>(
        &self,
        f: impl FnOnce(&crate::db::Tx) -> Result<T>,
        before_commit: impl FnOnce() -> Result<G>,
    ) -> Result<T> {
        use std::sync::atomic::Ordering;
        let needs_yes = self.yes.is_some() && !self.held.load(Ordering::Relaxed);
        let write = |tx: &crate::db::Tx| {
            self.check_write_access(tx)?;
            if needs_yes {
                self.hold_to_yes(tx)?;
            }
            f(tx)
        };
        let out = self.k.db().write_guarded(&self.actor.to_string(), write, before_commit);
        if needs_yes && out.is_ok() {
            self.held.store(true, Ordering::Relaxed);
        }
        out
    }

    fn check_write_access(&self, db: &Connection) -> Result<()> {
        if let Some(door) = &self.person_door {
            door.check_current(self, db)?;
        }
        if let Some(check) = &self.write_check {
            check(db)?;
        }
        Ok(())
    }

    /// Permission to act can change even after the first write spent an approval.
    /// Check each new action, leaving settlement of an existing receipt independent.
    pub(crate) fn check_action(&self, db: &Connection) -> Result<()> {
        self.check_write_access(db)?;
        if let Some(id) = self.approval() {
            approval::check_revoked(db, id)?;
        }
        if let Some(ws) = self.workspace.as_deref() {
            crate::hold::require_running(db, ws)?;
            if !matches!(self.actor, Actor::Owner | Actor::Person { .. }) && crate::hold::is_held(db, ws)? {
                return Err(crate::hold::asleep(ws));
            }
        }
        Ok(())
    }

    /// Right before an act outside Chausar's own data that is not [`Ctx::external`] (a click on a
    /// page, a key in a window, a command): every record the owner's yes was tied to is as it was,
    /// or nothing is done. After it, what the act changes no longer counts against the yes.
    pub fn before_acting(&self) -> Result<()> {
        if self.yes.is_some() {
            self.k.db().write_as(&self.actor.to_string(), |tx| {
                self.check_action(tx)?;
                self.hold_first(tx)
            })?;
        } else {
            self.read(|db| self.check_action(db))?;
        }
        self.acting();
        Ok(())
    }
    /// [`Ctx::hold_to_yes`], unless this call was held to its yes before.
    pub(crate) fn hold_first(&self, tx: &crate::db::Tx) -> Result<()> {
        if self.held.load(std::sync::atomic::Ordering::Relaxed) { Ok(()) } else { self.hold_to_yes(tx) }
    }
    /// The act begins: from now on the yes is spent, whatever the act changes.
    pub(crate) fn acting(&self) {
        self.held.store(true, std::sync::atomic::Ordering::Relaxed);
    }
    /// What the owner said yes to, when this call runs under their yes.
    pub fn agreed(&self) -> Result<Option<Facts>> {
        match &self.yes {
            Some(id) => Ok(Some(self.read(|c| crate::approval::get(c, id))?.facts)),
            None => Ok(None),
        }
    }
    /// Inside the transaction that acts: every record the owner's yes was tied to is as it was then,
    /// or nothing is done. Call it where a module reads a record and acts on it in a transaction of
    /// its own. Nothing to check outside a yes.
    pub fn hold_to_yes(&self, tx: &crate::db::Tx) -> Result<()> {
        let Some(id) = &self.yes else { return Ok(()) };
        approval::check_revoked(tx, id)?;
        let Ok(a) = crate::approval::get(tx, id) else { return Ok(()) };
        crate::shown::hold(&self.k, tx, &a.workspace_id, &a.facts)
    }

    async fn resolve(&self, name: &str) -> Result<(ToolSpec, Option<Arc<dyn ToolSource>>)> {
        if let Some(op) = self.k.ops().get(name) {
            return Ok((op.spec.clone(), None));
        }
        for (_, s) in &self.k.0.setup.sources {
            if let Some(t) = s.find(self, name).await? {
                return Ok((t, Some(s.clone())));
            }
        }
        Err(no_tool(name))
    }

    /// Look up tool metadata by name, respecting any discovery predicate.
    pub async fn tool(&self, name: &str) -> Result<ToolSpec> {
        crate::saved_signins::check_indirect(name, &Value::Null)?;
        if self.k.ops().get(name).is_some_and(|op| !op.discoverable(self)) {
            return Err(no_tool(name));
        }
        Ok(self.resolve(name).await?.0)
    }

    /// What one particular call would do, without doing it: for previews and dry runs. The effect in
    /// the facts is always set and already includes the tool's own.
    pub async fn facts(&self, name: &str, input: &Value) -> Result<(ToolSpec, Facts)> {
        crate::saved_signins::check_indirect(name, input)?;
        let (spec, source) = self.resolve(name).await?;
        crate::shape::check(&spec.input_schema, input)?;
        let facts = self.facts_of(&spec, &source, input).await;
        Ok((spec, facts))
    }

    async fn facts_of(&self, spec: &ToolSpec, source: &Option<Arc<dyn ToolSource>>, input: &Value) -> Facts {
        let name = spec.name.as_str();
        let mut facts = match source {
            Some(s) => s.facts_in(self, name, input).await,
            None => match self.k.ops().get(name) {
                Some(o) => o.facts_for(self, input).await,
                None => Facts::default(),
            },
        };
        facts.effect = Some(facts.effect.map_or(spec.effect, |e| e.max(spec.effect)));
        facts.summary.get_or_insert_with(|| spec.title.clone());
        // What a person reads is the operation's to say, never left to its facts; a tool from
        // elsewhere may say it in its facts, and otherwise its input is shown in words.
        facts.shown = match (source, self.k.ops().get(name)) {
            (None, Some(o)) => o.try_shown(self, input).await.unwrap_or_else(|e| {
                facts.unread = Some(e);
                vec![]
            }),
            _ if !facts.shown.is_empty() => std::mem::take(&mut facts.shown),
            _ => crate::shown::input_in_words(input),
        };
        crate::shown::mark_all(&mut facts.shown);
        facts.stamps.clear();
        facts.bound = None;
        facts
    }
    /// Ties `facts` to the call as it is now: stamps the records it names and sets `bound`.
    pub(crate) fn bind(
        &self,
        c: &Connection,
        ws: &str,
        tool: &str,
        input: &Value,
        facts: &mut Facts,
    ) -> Result<()> {
        let key = crate::shown::key(&self.k)?;
        crate::shown::bind(&self.k, &key, c, ws, tool, input, facts)
    }

    /// Call any operation or tool. Agents and workflows pass through policy, other people through
    /// their role; the owner does not. Neither does Chausar's own code, so `Actor::System` is only
    /// for fixed steps written here, never for an operation or input that came from data.
    pub async fn call(&self, name: &str, input: Value) -> Result<Value> {
        self.call_with(name, input, None).await
    }
    /// Restrict a context to saved results when a call offers optional discovery.
    pub fn without_optional_fetches(mut self) -> Self {
        self.optional_fetch = OptionalFetch::Blocked;
        self
    }
    /// Run a built-in, fixed-effect fetch through the usual policy and role checks without
    /// asking for approval. The caller can use saved results if the fetch is unavailable.
    pub async fn call_optional_fetch(&self, name: &str, input: Value) -> Result<()> {
        if !matches!(self.optional_fetch, OptionalFetch::Allowed)
            || (self.workspace.is_none()
                && matches!(self.actor, Actor::Agent { .. } | Actor::Workflow { .. }))
            || !self.k.ops().get(name).is_some_and(|op| {
                op.spec.effect == Effect::Fetch && !op.has_facts() && op.owners_yes.is_none()
            })
        {
            return Ok(());
        }
        let mut fetch = self.fresh();
        fetch.optional_fetch = OptionalFetch::Running;
        fetch.yes = None;
        fetch.held = Default::default();
        fetch.call(name, input).await.map(|_| ())
    }
    /// Whether this call was made through [`Ctx::call_optional_fetch`].
    pub fn is_optional_fetch(&self) -> bool {
        matches!(self.optional_fetch, OptionalFetch::Running)
    }
    /// The later half of something the owner already agreed to: a follow-up, a scheduled post. Their
    /// yes answers for this call once, if it is by the same actor and still reaches the same people
    /// with the same content, account and price. Otherwise it is decided like any other call. A
    /// refusal still refuses.
    pub async fn call_under(&self, approval_id: Option<&str>, name: &str, input: Value) -> Result<Value> {
        self.call_with(name, input, approval_id).await
    }
    /// A held workspace lets people look and change things; nothing else acts in it.
    fn awake(&self) -> Result<()> {
        if matches!(self.actor, Actor::Owner | Actor::Person { .. }) {
            return Ok(());
        }
        match self.workspace.as_deref() {
            Some(ws) if self.read(|c| crate::hold::is_held(c, ws))? => {
                self.read(|db| crate::hold::require_running(db, ws))?;
                Err(crate::hold::asleep(ws))
            }
            _ => Ok(()),
        }
    }
    // This exception belongs to a live grant, never to the member role or to a dynamic tool.
    pub(crate) fn delegated_team_access(&self, op: &crate::op::Operation, effect: Effect) -> bool {
        !op.spec.agent
            && effect == op.spec.effect
            && matches!(
                (op.spec.name.as_str(), effect),
                ("team_access.history" | "team_access.review", Effect::Read)
                    | ("team_access.limit", Effect::Admin)
            )
            && matches!(&self.actor, Actor::Person { device_id, role: Role::Member }
                if self.authenticated_device() == Some(device_id))
            && self.k.ext::<TeamAdmin>().is_some_and(|check| (check.0)(self, &op.spec.name))
    }

    async fn call_with(&self, name: &str, mut input: Value, yes: Option<&str>) -> Result<Value> {
        crate::saved_signins::check_indirect(name, &input)?;
        self.awake()?;
        let (spec, source) = self.resolve(name).await?;
        crate::shape::check(&spec.input_schema, &input)?;
        let reader_check = crate::people::readers::check(self, &input)?;
        let mut door = None;
        let mut agent_email_grant = None;
        if let Actor::Person { role, .. } = &self.actor {
            let refused = |allowed: bool| {
                if allowed {
                    Ok(())
                } else {
                    Err(Error::new(
                        Code::Denied,
                        format!("Your role on this Chausar does not allow \"{}\".", spec.title),
                    )
                    .recovery("Ask the owner to change your role."))
                }
            };
            // What is kept for the owner stays so, whatever the input.
            let allowed = |effect| match self.k.ops().get(name) {
                Some(o) => role.may_call_with_effect(o, effect) || self.delegated_team_access(o, effect),
                None => role.allows(effect),
            };
            refused(allowed(spec.effect))?;
            // Another workspace does not exist for them: nothing of it is looked up, not even to
            // work out what the call would do (`people`).
            let (d, i) = crate::people::door(self, name, input)?;
            (door, input) = (Some(d), i);
            // The rest goes by what this call would do, not only by its label.
            refused(self.facts_of(&spec, &source, &input).await.effect.is_none_or(allowed))?;
        }
        // Said first, before anything that would only matter if the call could run.
        self.may_change(&spec, &source, &input).await?;
        if matches!(self.actor, Actor::Agent { .. } | Actor::Workflow { .. }) {
            if !spec.agent {
                return Err(Error::new(
                    Code::Denied,
                    format!("\"{}\" is only available to the owner.", spec.title),
                ));
            }
            if let Some(tools) = self.actor.reach().and_then(|r| r.tools.as_ref())
                && !tools.iter().any(|t| policy::matches_tool(t, name))
            {
                return Err(Error::new(
                    Code::Denied,
                    format!("An agent that shaped this workflow may not use \"{}\".", spec.title),
                )
                .recovery("The owner can look at the workflow and save it as their own."));
            }
            let facts = self.facts_of(&spec, &source, &input).await;
            let effect = facts.effect.unwrap_or(spec.effect);
            if let Some(op) = self.k.ops().get(name)
                && let Some(why) = &op.owners_yes
            {
                op.ready(self, &input).await?;
                let ws = self.workspace()?.to_string();
                let yes = yes.filter(|_| !op.fixed_approval);
                self.ask_owner(&ws, &spec, effect, &facts, &input, yes, why)?;
            } else if effect > Effect::Fetch {
                // Nobody is asked to approve something that could not run now.
                match &source {
                    Some(s) => s.ready(self, name, &input).await?,
                    None => {
                        if let Some(o) = self.k.ops().get(name) {
                            o.ready(self, &input).await?;
                        }
                    }
                }
                let ws = self.workspace()?.to_string();
                agent_email_grant = self.authorise(&ws, &spec, &source, &facts, &input, yes).await?;
            } else if let Some(ws) = self.workspace_opt()
                && (effect == Effect::Fetch || self.read(|c| policy::reading_is_restricted(c, &ws))?)
            {
                // Reading is free unless a rule says otherwise; what reaches outside is kept on record.
                let _ = self.authorise(&ws, &spec, &source, &facts, &input, None).await?;
            }
        }
        let mut run = if door.is_some() { self.fresh() } else { self.clone() };
        run.agent_email_grant = agent_email_grant;
        if let Some(check) = reader_check {
            run = run.with_write_check(check);
        }
        let door = door.map(Arc::new);
        if door.is_some() {
            run.person_door = door.clone();
        }
        let out = run.dispatch(&spec, source, input, false).await;
        let out = match door {
            Some(door) => crate::people::answer(&run, name, &door, out),
            None => out,
        };
        let out = out?;
        crate::people::readers::answer(&run, out)
    }

    /// For an operation kept to the owner's yes (`Op::owners_yes`): a refusal by a rule still
    /// refuses, and anything else waits for the owner, unless they already said yes to this call.
    #[allow(clippy::too_many_arguments)]
    fn ask_owner(
        &self,
        ws: &str,
        spec: &ToolSpec,
        effect: Effect,
        facts: &Facts,
        input: &Value,
        yes: Option<&str>,
        why: &str,
    ) -> Result<()> {
        let key = crate::shown::key(&self.k)?;
        let tz = self.k.db().read(|c| {
            Ok(c.query_row("SELECT timezone FROM workspaces WHERE id=?", [ws], |r| r.get::<_, String>(0))
                .optional()?)
        })?;
        self.write(|tx| {
            // Nobody is asked about what cannot be done now.
            if effect > Effect::Fetch
                && let Some(why) = self.held_back(tx)?
            {
                return Ok(Err(why));
            }
            let hands = self.hands(tx)?;
            let q = Question {
                workspace_id: ws,
                agent_id: self.actor.agent_id(),
                workflow_id: self.actor.workflow_id(),
                authors: &hands,
                tool: &spec.name,
                usual: spec.effect,
                effect,
                facts,
                autonomy: self.autonomy_in(tx)?,
                timezone: tz.as_deref().unwrap_or("Asia/Kolkata"),
            };
            if self.review_until(&spec.name).is_some()
                && let Some(error) = approval::expired_call(tx, ws, &self.actor, &spec.name, input)?
            {
                return Ok(Err(error));
            }
            let d = policy::decide(tx, &q)?;
            let d = match d.rule {
                Rule::Deny => d,
                _ if yes.is_some_and(|id| {
                    approval::still_covers(tx, id, ws, &self.actor, effect, facts).unwrap_or(false)
                }) =>
                {
                    Decision { rule: Rule::Allow, policy_id: None, because: "You already said yes to this.".into() }
                }
                _ => Decision { rule: Rule::Ask, policy_id: None, because: why.to_string() },
            };
            tx.execute(
                "INSERT INTO decisions(workspace_id,actor,tool,effect,rule,policy_id,because,summary,at) VALUES(?,?,?,?,?,?,?,?,?)",
                params![ws, self.actor.to_string(), spec.name, crate::db::enum_str(&effect)?, crate::db::enum_str(&d.rule)?, d.policy_id, d.because, facts.summary, tx.now],
            )?;
            match d.rule {
                Rule::Allow => Ok(Ok(())),
                Rule::Deny => Ok(Err(Error::new(Code::Denied, d.because.clone())
                    .recovery("Do not try another route to the same result. Carry on with what is allowed, or explain what you need."))),
                Rule::Ask => {
                    let mut facts = facts.clone();
                    crate::shown::bind(&self.k, &key, tx, ws, &spec.name, input, &mut facts)?;
                    let facts = &facts;
                    let a = approval::ask(&self.k, tx, Ask {
                        fixed: self.k.ops().get(&spec.name).is_some_and(|op| op.fixed_approval),
                        ws, tool: &spec.name, title: &spec.title, effect, input, facts,
                        decision: &d, actor: &self.actor, agents: &hands, tool_call: self.tool_call(),
                        review_until: self.review_until(&spec.name),
                    })?;
                    Ok(Err(Error::new(Code::ApprovalRequired, format!("Waiting for the owner: {}", a.summary))
                        .recovery("The owner has been asked. If they agree it runs exactly as requested and you will be told. Do not repeat it; continue with anything that does not depend on it.")
                        .data(serde_json::json!({ "approval_id": a.id }))))
                }
            }
        })?
    }

    /// Why this actor may not change anything for now (`Setup::gate`).
    fn held_back(&self, c: &Connection) -> Result<Option<Error>> {
        self.k.0.setup.gate.as_ref().map_or(Ok(None), |gate| gate(c, &self.actor))
    }
    /// The door for a call by somebody held back. Looking is free.
    async fn may_change(
        &self,
        spec: &ToolSpec,
        source: &Option<Arc<dyn ToolSource>>,
        input: &Value,
    ) -> Result<()> {
        let Some(why) = self.read(|c| self.held_back(c))? else { return Ok(()) };
        match self.facts_of(spec, source, input).await.effect {
            Some(e) if e <= Effect::Fetch => Ok(()),
            _ => Err(why),
        }
    }

    /// Policy governs both sides of the asynchronous review. The final transaction alone can
    /// spend an allowance, create an approval or return permission to dispatch.
    async fn authorise(
        &self,
        ws: &str,
        spec: &ToolSpec,
        source: &Option<Arc<dyn ToolSource>>,
        facts: &Facts,
        input: &Value,
        yes: Option<&str>,
    ) -> Result<Option<policy::AgentEmailGrant>> {
        use crate::review::{self, Config, ReviewAudit, ReviewOutcome};

        let work = self.k.ops().get(&spec.name).filter(|_| source.is_none()).and_then(|op| op.review);
        let eligible = |facts: &Facts| {
            spec.effect == Effect::Write
                && facts.effect == Some(Effect::Write)
                && !facts.quoted
                && facts.everyone().next().is_none()
                && facts.amount.is_none()
                && facts.connector.is_none()
                && facts.account.is_none()
                && facts.place.is_none()
                && facts.unread.is_none()
        };
        let decide = |facts: &Facts, reviewed: Option<(&Config, ReviewAudit)>| -> Result<ReviewedCall> {
            let key = crate::shown::key(&self.k)?;
            let effect = facts.effect.unwrap_or(spec.effect);
            let tz = self.k.db().read(|c| {
                Ok(c.query_row("SELECT timezone FROM workspaces WHERE id=?", [ws], |r| r.get::<_, String>(0))
                    .optional()?)
            })?;
            self.write(|tx| {
                // Nobody is asked about what cannot be done now.
                if effect > Effect::Fetch
                    && let Some(why) = self.held_back(tx)?
                {
                    return Ok(ReviewedCall::Settled(Err(why)));
                }
                let hands = self.hands(tx)?;
                let q = Question {
                    workspace_id: ws,
                    agent_id: self.actor.agent_id(),
                    workflow_id: self.actor.workflow_id(),
                    authors: &hands,
                    tool: &spec.name,
                    usual: spec.effect,
                    effect,
                    facts,
                    autonomy: self.autonomy_in(tx)?,
                    timezone: tz.as_deref().unwrap_or("Asia/Kolkata"),
                };
                if self.review_until(&spec.name).is_some()
                    && let Some(error) = approval::expired_call(tx, ws, &self.actor, &spec.name, input)?
                {
                    return Ok(ReviewedCall::Settled(Err(error)));
                }
                let mut d = policy::preview(tx, &q)?;
                if self.is_optional_fetch() && d.rule != Rule::Allow {
                    return Ok(ReviewedCall::Settled(Err(Error::new(Code::Denied, d.because))));
                }
                if work.is_some()
                    && d.rule != Rule::Deny
                    && let Some(prior) = approval::already_reviewed(tx, ws, &self.actor, &spec.name, input)?
                {
                    return Ok(ReviewedCall::Settled(Err(prior)));
                }
                if d.rule == Rule::Ask
                    && let Some(id) = yes
                    && approval::still_covers(tx, id, ws, &self.actor, effect, facts)?
                {
                    d = Decision {
                        rule: Rule::Allow,
                        policy_id: None,
                        because: "You already said yes to this.".into(),
                    };
                    return self.finish_decision(tx, &q, spec, input, &key, &d, None);
                }
                let audit = if let Some((used, mut audit)) = reviewed {
                    if !eligible(facts) || &review::config(tx)? != used || d.rule != Rule::Allow {
                        audit.outcome = ReviewOutcome::Changed;
                    }
                    if d.rule == Rule::Allow {
                        if audit.outcome == ReviewOutcome::Allowed {
                            d.because = audit.reason().into();
                        } else {
                            d = Decision { rule: Rule::Ask, policy_id: None, because: audit.reason().into() };
                        }
                    }
                    Some(audit)
                } else {
                    if work.is_some() && eligible(facts) && d.rule == Rule::Allow {
                        let config = review::config(tx)?;
                        if config != Config::Off {
                            return Ok(ReviewedCall::Pending(config));
                        }
                    }
                    None
                };
                policy::count_allowance(tx, &q, &d)?;
                self.finish_decision(tx, &q, spec, input, &key, &d, audit.as_ref())
            })
        };
        let config = match decide(facts, None)? {
            ReviewedCall::Settled(result) => return result,
            ReviewedCall::Pending(config) => config,
        };
        let request = work.expect("only opted-in operations request a review").prepare(input);
        let mut audit = review::run(self, &config, request).await?;
        self.awake()?;
        if let Some(op) = self.k.ops().get(&spec.name) {
            op.ready(self, input).await?;
        }
        let refreshed = self.facts_of(spec, source, input).await;
        if self.cancel.is_cancelled() {
            return Err(Error::new(Code::Cancelled, "Stopped."));
        }
        if facts.shown != refreshed.shown
            || facts.changed(&refreshed).is_some()
            || refreshed.changed(facts).is_some()
        {
            audit.outcome = ReviewOutcome::Changed;
        }
        match decide(&refreshed, Some((&config, audit)))? {
            ReviewedCall::Settled(result) => result,
            ReviewedCall::Pending(_) => unreachable!("a review is never repeated"),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn finish_decision(
        &self,
        tx: &crate::Tx,
        q: &Question,
        spec: &ToolSpec,
        input: &Value,
        key: &str,
        d: &Decision,
        review: Option<&crate::review::ReviewAudit>,
    ) -> Result<ReviewedCall> {
        let (ws, effect, facts) = (q.workspace_id, q.effect, q.facts);
        if effect == Effect::Read && d.rule == Rule::Allow {
            return Ok(ReviewedCall::Settled(Ok(None)));
        }
        let summary = if review.is_some() { Some(spec.title.as_str()) } else { facts.summary.as_deref() };
        tx.execute(
            "INSERT INTO decisions(workspace_id,actor,tool,effect,rule,policy_id,because,summary,at) VALUES(?,?,?,?,?,?,?,?,?)",
            params![ws, self.actor.to_string(), spec.name, crate::db::enum_str(&effect)?, crate::db::enum_str(&d.rule)?, d.policy_id, d.because, summary, tx.now],
        )?;
        if let Some(review) = review {
            review.record(tx, ws, tx.last_insert_rowid())?;
        }
        Ok(ReviewedCall::Settled(match d.rule {
                Rule::Allow => policy::AgentEmailGrant::used(tx, q, &self.actor, d.policy_id.as_deref()),
                Rule::Deny => Err(Error::new(Code::Denied, d.because.clone())
                    .recovery("Do not try another route to the same result. Carry on with what is allowed, or explain what you need.")),
                Rule::Ask => {
                    let mut facts = facts.clone();
                    crate::shown::bind(&self.k, key, tx, ws, &spec.name, input, &mut facts)?;
                    let facts = &facts;
                    let a = approval::ask(&self.k, tx, Ask {
                        fixed: self.k.ops().get(&spec.name).is_some_and(|op| op.fixed_approval),
                        ws, tool: &spec.name, title: &spec.title, effect, input, facts,
                        decision: d, actor: &self.actor, agents: q.authors, tool_call: self.tool_call(),
                        review_until: self.review_until(&spec.name),
                    })?;
                    Err(Error::new(Code::ApprovalRequired, format!("Waiting for the owner: {}", a.summary))
                        .recovery("The owner has been asked. If they agree it runs exactly as requested and you will be told. Do not repeat it; continue with anything that does not depend on it.")
                        .data(serde_json::json!({ "approval_id": a.id })))
                }
            }))
    }

    /// Run a call whose authority was settled elsewhere (an approved request).
    pub(crate) async fn call_unchecked(&self, name: &str, input: Value) -> Result<Value> {
        crate::saved_signins::check_indirect(name, &input)?;
        self.awake()?;
        let (spec, source) = self.resolve(name).await?;
        self.dispatch(&spec, source, input, true).await
    }

    async fn dispatch(
        &self,
        spec: &ToolSpec,
        source: Option<Arc<dyn ToolSource>>,
        input: Value,
        approved_call: bool,
    ) -> Result<Value> {
        // Asked again at the last moment, for every way here: an approved call comes straight to
        // this, and looking things up for an ordinary one can take a while.
        self.may_change(spec, &source, &input).await?;
        // People can still review the workspace, manage access and resume it.
        // Refuse work before a handler can prepare inputs, then check again on write.
        let mut caller = self.clone();
        if let Some(ws) = self.workspace.as_ref()
            && crate::hold::guarded(spec)
        {
            self.read(|db| crate::hold::require_running(db, ws))?;
            let ws = ws.clone();
            caller = caller.with_write_check(move |db| crate::hold::require_running(db, &ws));
        }
        let work = async {
            if approved_call {
                approval::begin_dispatch(self, spec)?;
            }
            match source {
                Some(s) => s.call(&caller, &spec.name, input).await,
                None => {
                    let h = self
                        .k
                        .ops()
                        .get(&spec.name)
                        .map(|o| o.handler.clone())
                        .ok_or_else(|| Error::not_found("operation", &spec.name))?;
                    h(caller, input).await
                }
            }
        };
        tokio::select! {
            r = tokio::time::timeout(Duration::from_secs(spec.timeout_secs), work) => r.unwrap_or_else(|_| {
                if spec.effect.leaves_chausar() {
                    Err(Error::new(Code::Uncertain, format!("\"{}\" did not answer in time, so we can't tell if it happened.", spec.title))
                        .recovery("Check the receipt before doing anything else."))
                } else {
                    Err(Error::new(Code::Timeout, format!("\"{}\" took too long.", spec.title)))
                }
            }),
            _ = self.cancel.cancelled() => Err(Error::new(Code::Cancelled, "Stopped.")),
        }
    }
}

enum ReviewedCall {
    Pending(crate::review::Config),
    Settled(Result<Option<policy::AgentEmailGrant>>),
}

/// Deliver events to one subscriber in order, remembering how far it got.
async fn pump(k: Kernel, name: String, topics: Vec<String>, s: Arc<dyn Subscriber>) {
    let mut rx = k.db().watch();
    let load = k.db().read(|c| {
        Ok(c.query_row("SELECT seq FROM event_cursors WHERE name=?", [&name], |r| r.get::<_, i64>(0))?)
    });
    let mut cursor = match load {
        Ok(c) => c,
        Err(e) => return tracing::error!(subscriber = %name, error = ?e, "could not start"),
    };
    loop {
        // Events kept while their workspace slept, once it is awake, in order.
        let woken: Vec<i64> = k
            .db()
            .read(|c| {
                let mut q = c.prepare_cached("SELECT seq FROM held_events WHERE subscriber=? AND workspace_id NOT IN (SELECT workspace_id FROM holds) ORDER BY seq LIMIT 200")?;
                Ok(q.query_map([&name], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)
            })
            .unwrap_or_default();
        for seq in &woken {
            if let Ok(batch) = k.db().events_after(seq - 1, 1)
                && let Some(e) = batch.into_iter().find(|e| e.seq == *seq)
            {
                let mut tries = 0;
                while let Err(err) = s.on_event(&k, &e).await {
                    tries += 1;
                    tracing::warn!(subscriber = %name, seq = e.seq, tries, error = ?err, "event handler failed");
                    if k.stopping().is_cancelled() {
                        // Not handled yet: it stays kept, for the next start.
                        return;
                    }
                    if tries >= 5 {
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(200 * tries)).await;
                }
            }
            let _ = k.db().write(|tx| {
                Ok(tx.execute("DELETE FROM held_events WHERE subscriber=? AND seq=?", params![name, seq])?)
            });
        }
        match k.db().events_after(cursor, 200) {
            Ok(batch) if !batch.is_empty() => {
                for e in batch {
                    if k.stopping().is_cancelled() {
                        return;
                    }
                    if !topics.is_empty() && !topics.contains(&e.topic) {
                        cursor = e.seq;
                        continue;
                    }
                    let held = if let Some(ws) = e.workspace_id.as_deref().filter(|_| e.topic != "holds") {
                        use crate::hold::Delivery;
                        match k.db().read(|db| crate::hold::delivery(db, ws, e.seq)) {
                            Ok(Delivery::Now) => false,
                            Ok(Delivery::OnWake) => true,
                            Ok(Delivery::Discard) => {
                                cursor = e.seq;
                                continue;
                            }
                            Err(err) => {
                                tracing::error!(subscriber = %name, error = ?err, "could not check workspace hold");
                                if k.stopping().is_cancelled() {
                                    return;
                                }
                                tokio::time::sleep(Duration::from_millis(200)).await;
                                break;
                            }
                        }
                    } else {
                        false
                    };
                    if held {
                        // Kept until the workspace wakes (`hold`).
                        if let Err(err) = k.db().write(|tx| {
                            Ok(tx.execute(
                                "INSERT OR IGNORE INTO held_events(subscriber,seq,workspace_id) VALUES(?,?,?)",
                                params![name, e.seq, e.workspace_id],
                            )?)
                        }) {
                            tracing::error!(subscriber = %name, error = ?err, "could not keep an event for later");
                        }
                    } else {
                        let mut tries = 0;
                        while let Err(err) = s.on_event(&k, &e).await {
                            tries += 1;
                            tracing::warn!(subscriber = %name, seq = e.seq, tries, error = ?err, "event handler failed");
                            if tries >= 5 || k.stopping().is_cancelled() {
                                break;
                            }
                            tokio::time::sleep(Duration::from_millis(200 * tries)).await;
                        }
                    }
                    if k.stopping().is_cancelled() {
                        return;
                    }
                    cursor = e.seq;
                }
                if let Err(e) = k.db().write(|tx| {
                    Ok(tx.execute("UPDATE event_cursors SET seq=? WHERE name=?", params![cursor, name])?)
                }) {
                    tracing::error!(subscriber = %name, error = ?e, "could not save position");
                }
                continue;
            }
            Ok(_) => {}
            Err(e) => tracing::error!(subscriber = %name, error = ?e, "could not read events"),
        }
        tokio::select! {
            _ = k.0.stop.cancelled() => return,
            r = rx.recv() => if matches!(r, Err(broadcast::error::RecvError::Closed)) { return },
            _ = tokio::time::sleep(Duration::from_secs(30)) => {}
        }
    }
}
