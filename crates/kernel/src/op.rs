//! Operations: the single public surface of the engine.
//!
//! The UI, the CLI, remote clients, workflows and agents all call the same named operations with
//! the same typed inputs. An operation declares what it does to the world (`Effect`), and that is
//! what policy decides on.

use crate::error::{Code, Error, Result};
use crate::kernel::Ctx;
use crate::money::Money;
use crate::schema_ts::{Contracts, standalone};
use futures::future::BoxFuture;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;
use std::collections::BTreeMap;
use std::future::Future;
use std::sync::{Arc, Mutex, MutexGuard};

/// What a call does to the world, from harmless to consequential.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Effect {
    /// Reads Chausar's own data or authorised files.
    Read,
    /// Reads the outside world without changing it.
    Fetch,
    /// Changes Chausar's own data, reversibly.
    Write,
    /// Runs code, drives a browser or controls an app on this computer.
    Act,
    /// Removes something that cannot be restored from inside Chausar.
    Delete,
    /// Sends something to a person or another service.
    Send,
    /// Makes something public.
    Publish,
    /// Commits money or paid credits.
    Spend,
    /// Changes permissions, credentials, connections or standing rules.
    Admin,
}
impl Effect {
    /// Whether the outside world can notice, so the call must go through `Ctx::external`.
    pub fn leaves_chausar(self) -> bool {
        matches!(self, Effect::Send | Effect::Publish | Effect::Spend)
    }
}

/// What policy needs to know about one particular call.
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct Facts {
    /// The address it goes to and nothing else: permissions compare it, so a name or a note in here
    /// would switch them off. Leave it out when it is not known, and say why in `recipient_note`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recipient: Option<String>,
    /// Addresses of everyone else it reaches: copies, other guests.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recipients: Vec<String>,
    /// Who that is, only when exactly one record has the address.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recipient_name: Option<String>,
    /// What the owner should know about the address, such as "Not in your records".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recipient_note: Option<String>,
    /// The account it leaves from, in words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub amount: Option<Money>,
    /// A payment on somebody else's web page. What it costs is only what the page says, and a page
    /// can show a person more than any reading of it finds, so no permission ever covers it: it is
    /// asked every time, because only a person can tell what the page costs (safety finding 81).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub quoted: bool,
    /// Never accepted from input or a stored approval. Rebuilt from the actual paid order.
    #[serde(skip)]
    #[schemars(skip)]
    pub media_review: Option<crate::paid_media::MediaReview>,
    /// A checkout or paid connector can trigger a stricter account check.
    /// Never saved as a price that a standing permission can cover.
    #[serde(skip)]
    #[schemars(skip)]
    pub payment: Option<crate::policy::spending::Payment>,
    /// Customer or other business object the call is about.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub object_id: Option<String>,
    /// Other business records named by the exact input. The approval already binds that input.
    /// Use `content` to bind any record choices resolved from mutable data.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub object_ids: Vec<String>,
    /// For a press on a page or in an app, where nobody can be named: the control and where it is,
    /// in words (`"Send" on web.whatsapp.com`), with its key in `object_id`. The owner may allow it
    /// from then on, for whoever it reaches, so it is only ever worked out from the page itself.
    /// Never set for paying: the amount cannot be seen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connector: Option<String>,
    /// A hash of what will really leave or go live, when the input only points at it: a saved draft,
    /// a version, a folder of files. After a yes the call runs only if this is still the same.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content: Option<String>,
    /// One sentence for the owner, used in approvals and receipts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    /// Raise the effect for this call (for example a draft tool asked to send).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effect: Option<Effect>,
    /// What a person reads before saying yes, made by the operation (`Op::shows`) or, failing that,
    /// its input in words. Every screen that asks shows all of it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shown: Vec<crate::shown::Shown>,
    /// Set by the kernel when it asks: the records the input names, as they were.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stamps: Vec<crate::shown::Stamp>,
    /// Set by the kernel when it asks: what the yes is tied to (`shown::bind`). Never by a module.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bound: Option<String>,
    /// Why what a person would read cannot be read now. Kept off the wire: such a call is refused
    /// with it, never asked (`shown::bind`).
    #[serde(skip)]
    #[schemars(skip)]
    pub unread: Option<Error>,
    /// The installation resolved during review, rechecked when binding an approval.
    #[serde(skip)]
    #[schemars(skip)]
    pub approval_source: Option<String>,
}
impl Facts {
    /// What changed since the owner agreed to `self`: one fixed word for programs, and the words for
    /// people. `None` when `now` is the same call.
    pub(crate) fn changed(&self, now: &Facts) -> Option<(&'static str, &'static str)> {
        let all = |f: &Facts| f.everyone().map(str::to_string).collect::<std::collections::BTreeSet<_>>();
        // Older approvals name only the first invoice. Accept the added identifiers only for
        // the exact same bound input, display and record versions. Policy checks use the full list.
        let legacy_subject = self.object_ids.is_empty() && self.bound.is_some() && self.bound == now.bound;
        let different_objects = !legacy_subject && self.object_ids != now.object_ids;
        let dearer = match (&self.amount, &now.amount) {
            (Some(a), Some(b)) => a.currency != b.currency || b.minor > a.minor,
            (None, Some(b)) => b.minor > 0,
            _ => false,
        };
        match () {
            () if all(self) != all(now) => Some(("recipients", "who it goes to")),
            () if self.content != now.content => Some(("content", "what would be sent")),
            () if self.account != now.account || self.connector != now.connector => {
                Some(("account", "the account"))
            }
            () if self.object_id != now.object_id || different_objects || self.place != now.place => {
                Some(("subject", "what it is about"))
            }
            () if dearer => Some(("price", "the price")),
            () if now.effect > self.effect => Some(("effect", "what it would do")),
            () => None,
        }
    }
    /// Every address the call reaches.
    pub fn everyone(&self) -> impl Iterator<Item = &str> {
        self.recipient.iter().chain(&self.recipients).map(String::as_str).filter(|a| !a.trim().is_empty())
    }
}

/// How a tool is described to people and models.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ToolSpec {
    /// `area.verb`, such as `agents.create` or `gmail.send`.
    pub name: String,
    pub title: String,
    /// Written for a model deciding whether and how to call it.
    pub description: String,
    pub effect: Effect,
    /// Offered to agents. Screens-only operations stay out of the way.
    pub agent: bool,
    pub input_schema: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_schema: Option<Value>,
    /// Safe to repeat with the same input.
    #[serde(default)]
    pub idempotent: bool,
    #[serde(default = "default_timeout")]
    pub timeout_secs: u64,
}
fn default_timeout() -> u64 {
    120
}

type Handler = Arc<dyn Fn(Ctx, Value) -> BoxFuture<'static, Result<Value>> + Send + Sync>;
type FactsFn = Arc<dyn Fn(&Value) -> Facts + Send + Sync>;
/// Facts that need to look something up (a recipient's name, an account's label).
type FactsInFn = Arc<dyn Fn(Ctx, Value) -> futures::future::BoxFuture<'static, Facts> + Send + Sync>;
/// What a person reads before saying yes (`Op::shows`).
type ShowsFn = Arc<
    dyn Fn(Ctx, Value) -> futures::future::BoxFuture<'static, Result<Vec<crate::shown::Shown>>> + Send + Sync,
>;
/// Whether a call could run now (connected, signed in, one account to send from).
type ReadyFn = Arc<dyn Fn(Ctx, Value) -> futures::future::BoxFuture<'static, Result<()>> + Send + Sync>;

#[derive(Clone)]
pub struct Operation {
    pub spec: ToolSpec,
    pub(crate) handler: Handler,
    pub(crate) facts: Option<FactsFn>,
    pub(crate) facts_in: Option<FactsInFn>,
    pub(crate) ready: Option<ReadyFn>,
    discover: Option<fn(&Ctx) -> bool>,
    team: bool,
    owner_only: bool,
    /// Agents and workflows only with the owner's yes each time; why, in the owner's words.
    pub(crate) owners_yes: Option<String>,
    pub(crate) fixed_approval: bool,
    pub(crate) review: Option<crate::review::Work>,
    pub(crate) shows: Showing,
    ts_in: Value,
    ts_out: Value,
}
impl Operation {
    pub(crate) fn has_discovery_predicate(&self) -> bool {
        self.discover.is_some()
    }
    pub(crate) fn discoverable(&self, ctx: &Ctx) -> bool {
        // A predicate's workspace lookup must not count as one made by the enclosing operation.
        self.discover.is_none_or(|predicate| predicate(&ctx.fresh()))
    }
    /// Whether other people may use this operation. Even a read of the browser can show a
    /// signed-in session. This check is for people only. Agents have their own profile grants.
    pub fn owners_only(&self) -> bool {
        self.owner_only
            || self.spec.name.starts_with("browser.")
            || self.spec.name.starts_with("billing.")
            || self.spec.name.starts_with("computer.")
            || (!self.spec.agent && self.spec.effect > Effect::Fetch && !self.team)
    }
    pub fn facts(&self, input: &Value) -> Facts {
        self.facts.as_ref().map(|f| f(input)).unwrap_or_default()
    }
    /// How it says what a person reads before a yes.
    pub fn showing(&self) -> &Showing {
        &self.shows
    }
    /// Whether it works out its facts itself, and so may raise its effect for one call.
    pub fn has_facts(&self) -> bool {
        self.facts.is_some() || self.facts_in.is_some()
    }
    /// What a person reads before a yes to this call: its own words, else its input in words.
    pub async fn shown(&self, ctx: &Ctx, input: &Value) -> Vec<crate::shown::Shown> {
        self.try_shown(ctx, input).await.unwrap_or_default()
    }
    /// What a person reads, or why it cannot be read now (not found, not a draft any more). A call
    /// whose words cannot be read is refused with that reason, never asked with less.
    pub async fn try_shown(&self, ctx: &Ctx, input: &Value) -> Result<Vec<crate::shown::Shown>> {
        match &self.shows {
            Showing::Shows(f) => f(ctx.clone(), input.clone()).await,
            Showing::Input(_) => Ok(crate::shown::input_in_words(input)),
            Showing::Nothing => Ok(crate::shown::as_written(input)),
        }
    }
    /// Facts as the caller would see them: the looked-up kind when there is one.
    pub async fn facts_for(&self, ctx: &Ctx, input: &Value) -> Facts {
        match &self.facts_in {
            Some(f) => f(ctx.clone(), input.clone()).await,
            None => self.facts(input),
        }
    }
    /// Err when the call could not run now, so nobody is asked to approve it.
    pub async fn ready(&self, ctx: &Ctx, input: &Value) -> Result<()> {
        match &self.ready {
            Some(f) => f(ctx.clone(), input.clone()).await,
            None => Ok(()),
        }
    }
}

/// How an operation says what a person reads before a yes.
#[derive(Clone, Default)]
pub enum Showing {
    /// It says nothing: its input is shown in words, and the registry test fails.
    #[default]
    Nothing,
    /// Its own words (`Op::shows`, `Op::shows_in`).
    Shows(ShowsFn),
    /// Its input is everything a person needs, and why (`Op::input_says`).
    Input(String),
}
impl Showing {
    /// For the registry test: `None` when it says nothing, else how.
    pub fn how(&self) -> Option<&str> {
        match self {
            Showing::Nothing => None,
            Showing::Shows(_) => Some("its own words"),
            Showing::Input(why) => Some(why),
        }
    }
}

/// An operation that says it shows its own words and gives back none does not ask.
fn said(out: Vec<crate::shown::Shown>) -> Result<Vec<crate::shown::Shown>> {
    if out.is_empty() {
        return Err(crate::Error::new(
            crate::Code::NotAllowedNow,
            "What this would do could not be read, so nobody was asked.",
        )
        .recovery("Check that what it is about still exists and is as you expect, then try again."));
    }
    Ok(out)
}

/// Builder for one operation. `Op::write("notes.create", "Create a note").describe("...")`.
pub struct Op {
    spec: ToolSpec,
    facts: Option<FactsFn>,
    facts_in: Option<FactsInFn>,
    ready: Option<ReadyFn>,
    discover: Option<fn(&Ctx) -> bool>,
    team: bool,
    owner_only: bool,
    owners_yes: Option<String>,
    fixed_approval: bool,
    review: Option<crate::review::Work>,
    shows: Showing,
}
impl Op {
    pub fn new(effect: Effect, name: &str, title: &str) -> Self {
        Op {
            spec: ToolSpec {
                name: name.into(),
                title: title.into(),
                description: title.into(),
                effect,
                agent: true,
                input_schema: Value::Null,
                output_schema: None,
                idempotent: matches!(effect, Effect::Read | Effect::Fetch),
                timeout_secs: default_timeout(),
            },
            facts: None,
            facts_in: None,
            ready: None,
            discover: None,
            team: false,
            owner_only: false,
            owners_yes: None,
            fixed_approval: false,
            review: None,
            shows: Showing::Nothing,
        }
    }
    pub fn read(name: &str, title: &str) -> Self {
        Self::new(Effect::Read, name, title)
    }
    pub fn write(name: &str, title: &str) -> Self {
        Self::new(Effect::Write, name, title)
    }
    /// What a model needs to choose and use it well.
    pub fn describe(mut self, text: &str) -> Self {
        self.spec.description = text.into();
        self
    }
    /// Offer this operation in tool discovery only when the caller's context matches.
    /// The predicate may read local state. Keep it read-only and do not call operations or
    /// re-enter tool discovery from it. The operation's handler still checks access on each call.
    /// When `tools.call` asks for approval, it uses this operation's preview.
    pub fn discover_when(mut self, predicate: fn(&Ctx) -> bool) -> Self {
        self.discover = Some(predicate);
        self
    }
    /// Keep it off the agents' tool list (view state, pairing, raw exports). If it does something,
    /// that also makes it the owner's alone, unless it is `for_team`.
    pub fn ui_only(mut self) -> Self {
        self.spec.agent = false;
        self
    }
    /// Require the owner role even for a read.
    pub fn owner_only(mut self) -> Self {
        self.owner_only = true;
        self
    }
    /// A `ui_only` operation that a paired person with the member role may use as well: everyday work
    /// done under their own name. Never for settings, limits, terms or anything a check relies on.
    pub fn for_team(mut self) -> Self {
        self.team = true;
        self
    }
    /// An agent or a workflow may do it only when the owner says yes to that one call, whatever a
    /// standing rule allows. `why` is shown to the owner: what makes it more than it looks.
    pub fn owners_yes(mut self, why: &str) -> Self {
        self.owners_yes = Some(why.into());
        self
    }
    /// Approve the originally shown revision once, or decline. A changed request needs a new call.
    pub fn fixed_approval(mut self) -> Self {
        self.fixed_approval = true;
        self
    }
    /// A reversible local operation that can use the owner's additional model review.
    pub fn model_review(mut self, work: crate::review::Work) -> Self {
        self.review = Some(work);
        self
    }
    /// What a person reads before saying yes, from the input alone: the exact text that leaves,
    /// who it reaches, amounts with their lines, what changes from what to what. The yes is tied to
    /// all of it (`shown::bind`). Build it with the same function that builds what leaves.
    pub fn shows(mut self, f: impl Fn(&Value) -> Vec<crate::shown::Shown> + Send + Sync + 'static) -> Self {
        let f = Arc::new(f);
        self.shows = Showing::Shows(Arc::new(move |_, v| {
            let out = said(f(&v));
            Box::pin(async move { out })
        }));
        self
    }
    /// `shows` with a lookup: a draft's words, a record's name, an invoice's lines. Must not fail:
    /// say what could not be found in the words instead.
    pub fn shows_in<F, Fut>(mut self, f: F) -> Self
    where
        F: Fn(Ctx, Value) -> Fut + Send + Sync + 'static,
        Fut: std::future::Future<Output = Vec<crate::shown::Shown>> + Send + 'static,
    {
        let f = Arc::new(f);
        self.shows = Showing::Shows(Arc::new(move |c, v| {
            let f = f.clone();
            Box::pin(async move { said(f(c, v).await) })
        }));
        self
    }
    /// `shows_in` for a reader that can say why it cannot read: the record is gone, the draft was
    /// issued. The call is then refused with that reason.
    pub fn shows_or<F, Fut>(mut self, f: F) -> Self
    where
        F: Fn(Ctx, Value) -> Fut + Send + Sync + 'static,
        Fut: std::future::Future<Output = Result<Vec<crate::shown::Shown>>> + Send + 'static,
    {
        let f = Arc::new(f);
        self.shows = Showing::Shows(Arc::new(move |c, v| {
            let f = f.clone();
            Box::pin(async move { f(c, v).await.and_then(said) })
        }));
        self
    }
    /// Its input is everything a person needs to decide, and `why`; the kernel shows it in words.
    pub fn input_says(mut self, why: &str) -> Self {
        self.shows = Showing::Input(why.into());
        self
    }
    pub fn idempotent(mut self) -> Self {
        self.spec.idempotent = true;
        self
    }
    pub fn timeout(mut self, secs: u64) -> Self {
        self.spec.timeout_secs = secs;
        self
    }
    /// Facts that need a lookup, made with the caller's context. Must not fail: say what is not
    /// known in the facts instead. Used in place of `facts` wherever a context is at hand.
    pub fn facts_in<F, Fut>(mut self, f: F) -> Self
    where
        F: Fn(Ctx, Value) -> Fut + Send + Sync + 'static,
        Fut: std::future::Future<Output = Facts> + Send + 'static,
    {
        self.facts_in = Some(Arc::new(move |c, v| Box::pin(f(c, v))));
        self
    }
    /// Checked before policy for agents and workflows: an error here (not connected, expired,
    /// which account?) is returned as it is, and no approval is created for a call that cannot run.
    pub fn ready<F, Fut>(mut self, f: F) -> Self
    where
        F: Fn(Ctx, Value) -> Fut + Send + Sync + 'static,
        Fut: std::future::Future<Output = Result<()>> + Send + 'static,
    {
        self.ready = Some(Arc::new(move |c, v| Box::pin(f(c, v))));
        self
    }
    pub fn facts(mut self, f: impl Fn(&Value) -> Facts + Send + Sync + 'static) -> Self {
        self.facts = Some(Arc::new(f));
        self
    }
}

#[derive(Default)]
pub struct Registry {
    ops: BTreeMap<String, Operation>,
    /// Locked only because the generator is not `Sync`; used at registration and by `contracts`.
    contracts: Mutex<Contracts>,
}
impl Registry {
    fn contracts(&self) -> MutexGuard<'_, Contracts> {
        self.contracts.lock().unwrap_or_else(|p| p.into_inner())
    }
    pub fn add<I, O, F, Fut>(&mut self, op: Op, f: F)
    where
        I: DeserializeOwned + JsonSchema + Send + 'static,
        O: Serialize + JsonSchema + 'static,
        F: Fn(Ctx, I) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<O>> + Send + 'static,
    {
        let Op {
            mut spec,
            facts,
            facts_in,
            ready,
            discover,
            team,
            owner_only,
            owners_yes,
            fixed_approval,
            review,
            shows,
        } = op;
        assert!(!self.ops.contains_key(&spec.name), "operation {} registered twice", spec.name);
        spec.input_schema = standalone::<I>();
        spec.output_schema.get_or_insert_with(standalone::<O>);
        let f = Arc::new(f);
        let handler: Handler = Arc::new(move |ctx, v| {
            let f = f.clone();
            Box::pin(async move {
                let input: I = parse(v)?;
                Ok(serde_json::to_value(f(ctx, input).await?)?)
            })
        });
        let (ts_in, ts_out) = {
            let mut c = self.contracts();
            (c.add::<I>(), c.add::<O>())
        };
        self.ops.insert(
            spec.name.clone(),
            Operation {
                spec,
                handler,
                facts,
                facts_in,
                ready,
                discover,
                team,
                owner_only,
                owners_yes,
                fixed_approval,
                review,
                shows,
                ts_in,
                ts_out,
            },
        );
    }
    /// Include a type in the generated contracts that no operation mentions (signals, for example).
    pub fn export<T: JsonSchema>(&mut self) {
        self.contracts().add::<T>();
    }
    pub fn get(&self, name: &str) -> Option<&Operation> {
        self.ops.get(name)
    }
    /// Keep only the operations `keep` says yes to. For an engine that holds part of a module,
    /// such as the playbook check's, which keeps files but none of the terminals that come with them.
    pub fn retain(&mut self, keep: impl Fn(&str) -> bool) {
        self.ops.retain(|name, _| keep(name));
    }
    pub fn iter(&self) -> impl Iterator<Item = &Operation> {
        self.ops.values()
    }
    pub fn typescript(&self) -> String {
        let mut out =
            String::from("// Generated by `chausar contracts`. Do not edit.\n/* eslint-disable */\n\n");
        out += &crate::schema_ts::ts_definitions(&self.contracts().definitions());
        // Keep the desktop's approval choices in lockstep with approval::answer.
        out += "export const fixedApprovalTools: ReadonlySet<string> = new Set([\n";
        for op in self.iter().filter(|op| op.fixed_approval) {
            out += &format!("  {:?},\n", op.spec.name);
        }
        out += "]);\n";
        out += "export interface Ops {\n";
        for op in self.ops.values() {
            let input = match crate::schema_ts::ts_type(&op.ts_in, "  ") {
                t if t == "null"
                    || t == "Record<string, unknown>" && op.ts_in.get("properties").is_none() =>
                {
                    "Empty".into()
                }
                t => t,
            };
            out += &format!(
                "  /** {} ({}) */\n  {:?}: {{ input: {input}; output: {} }};\n",
                op.spec.title,
                crate::db::enum_str(&op.spec.effect).unwrap_or_default(),
                op.spec.name,
                crate::schema_ts::ts_type(&op.ts_out, "  ")
            );
        }
        out + "}\nexport type OpName = keyof Ops;\nexport type Input<N extends OpName> = Ops[N][\"input\"];\nexport type Output<N extends OpName> = Ops[N][\"output\"];\n"
    }
}

/// Deserialize with an error that names the field, so people and agents can fix the call.
pub fn parse<T: DeserializeOwned>(v: Value) -> Result<T> {
    let v = if v.is_null() { Value::Object(Default::default()) } else { v };
    serde_path_to_error::deserialize(v).map_err(|e| {
        let path = e.path().to_string();
        let place = if path == "." { String::new() } else { format!(" ({path})") };
        Error::new(Code::InvalidInput, format!("That request is not complete{place}."))
            .recovery(e.inner().to_string())
            .data(serde_json::json!({ "field": path }))
    })
}

/// Input of operations that take nothing.
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct Empty {}
/// Input of operations that only need to know which one.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ById {
    pub id: String,
}
/// Output of operations with nothing to say.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Done {
    pub ok: bool,
}
pub const DONE: Done = Done { ok: true };

/// Tools that are discovered at run time: connectors, MCP servers, installed skills.
#[async_trait::async_trait]
pub trait ToolSource: Send + Sync {
    /// Tool names from this source start with one of these prefixes plus a dot.
    async fn tools(&self, ctx: &Ctx) -> Result<Vec<ToolSpec>>;
    /// `None` when the name is not one of ours.
    async fn find(&self, ctx: &Ctx, name: &str) -> Result<Option<ToolSpec>> {
        Ok(self.tools(ctx).await?.into_iter().find(|t| t.name == name))
    }
    fn facts(&self, _name: &str, _input: &Value) -> Facts {
        Facts::default()
    }
    /// Facts with the caller's context, for lookups. Defaults to `facts`.
    async fn facts_in(&self, _ctx: &Ctx, name: &str, input: &Value) -> Facts {
        self.facts(name, input)
    }
    /// Err when the call could not run now (not connected, expired, which account?). Checked
    /// before an approval is created, so nobody approves something that cannot run.
    async fn ready(&self, _ctx: &Ctx, _name: &str, _input: &Value) -> Result<()> {
        Ok(())
    }
    async fn call(&self, ctx: &Ctx, name: &str, input: Value) -> Result<Value>;
}

#[cfg(test)]
mod tests {
    use super::Facts;

    #[test]
    fn the_reviewed_subject_includes_every_additional_record() {
        let first = Facts { object_id: Some("invoice-a".into()), ..Facts::default() };
        let both = Facts { object_ids: vec!["invoice-b".into()], ..first.clone() };
        let other = Facts { object_ids: vec!["invoice-c".into()], ..first.clone() };
        assert!(first.changed(&both).is_some());
        assert!(both.changed(&first).is_some());
        assert!(both.changed(&other).is_some());
        assert!(both.changed(&both).is_none());

        let old = Facts { bound: Some("same-input".into()), ..first };
        let refreshed = Facts { bound: old.bound.clone(), ..both };
        assert!(old.changed(&refreshed).is_none());
        assert!(old.changed(&Facts { bound: Some("edited".into()), ..refreshed }).is_some());
    }
}
