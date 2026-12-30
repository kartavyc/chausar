//! A runtime that follows a script, for tests in this crate and every crate above it.
//!
//! ```ignore
//! let brain = Scripted::new([say("Looking."), call("objects.query", json!({"type": "lead"})), answer("Two leads.")]);
//! let k = kernel(vec![Box::new(testkit::module(brain.clone())), Box::new(Agents)]).await;
//! ```
//! It behaves like a real one: text streams in pieces, tools go through the same `ToolHost`,
//! cancelling stops it, and steering reaches it while it runs. What it was asked is in `seen()`.

mod account;
pub use account::Account;

use crate::hub::ProviderHub;
use crate::runtime::*;
use async_trait::async_trait;
use chausar_kernel::{Code, Error, Module, Result, Setup};
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use tokio::sync::mpsc;

/// The id the scripted provider is registered under.
pub const PROVIDER: &str = "scripted";
pub const MODEL: &str = "scripted-1";

#[derive(Debug, Clone)]
pub enum Step {
    /// Send this event as it is.
    Emit(TurnEvent),
    /// Stream a piece of commentary, then complete it.
    Say(String),
    /// Use one of Chausar's tools. A refusal or failure is reported like any runtime would and the
    /// script carries on; look at `Seen::results`.
    Call {
        name: String,
        input: Value,
    },
    /// Several tool calls at once.
    CallAll(Vec<(String, Value)>),
    /// Ask to use tools of its own, all at once, as a program with its own tools does, and wait up
    /// to `wait` for each answer. Each answer goes to `Seen::results` as "yes", "no" or "no answer",
    /// in the order asked.
    Ask {
        acts: Vec<OwnAct>,
        wait: Duration,
    },
    Pause(Duration),
    /// Hold until more input arrives while running.
    AwaitSteer,
    /// Read a correction but return it without a receipt, as a rejected steer would.
    RejectSteer,
    /// Hold until cancelled.
    Hang,
    /// End the turn with this error.
    Fail(Error),
    /// Stream the answer and end the turn.
    Answer(String),
    /// End the turn with a structured answer.
    AnswerData(Value),
}
pub fn say(text: &str) -> Step {
    Step::Say(text.into())
}
pub fn call(name: &str, input: Value) -> Step {
    Step::Call { name: name.into(), input }
}
pub fn answer(text: &str) -> Step {
    Step::Answer(text.into())
}
pub fn data(value: Value) -> Step {
    Step::AnswerData(value)
}
pub fn fail(code: Code, message: &str) -> Step {
    Step::Fail(Error::new(code, message))
}

/// What one turn was given, and what came back from its tools.
#[derive(Debug, Clone, Default)]
pub struct Seen {
    pub run_id: String,
    pub model: Option<String>,
    pub effort: Option<Effort>,
    pub system: String,
    pub input: Vec<Input>,
    pub history: Vec<Past>,
    pub session: Option<String>,
    pub output_schema: Option<Value>,
    pub cwd: PathBuf,
    pub extra_dirs: Vec<PathBuf>,
    pub network: bool,
    pub own_tools: bool,
    pub had_mcp: bool,
    pub tools: Vec<String>,
    pub steered: Vec<Input>,
    pub results: Vec<Result<Value>>,
}
impl Seen {
    /// All text input joined, which is what most tests want to look at.
    pub fn text(&self) -> String {
        text_of(&self.input)
    }
}
fn text_of(input: &[Input]) -> String {
    let parts: Vec<&str> = input
        .iter()
        .filter_map(|i| match i {
            Input::Text { text } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    parts.join("\n")
}

type Reply = Arc<dyn Fn(&Seen) -> Vec<Step> + Send + Sync>;

struct State {
    script: VecDeque<Vec<Step>>,
    reply: Option<Reply>,
    seen: Vec<Seen>,
    compacted: usize,
    compact_error: Option<Error>,
    forgotten: Vec<String>,
    usage: Usage,
    review_prices: std::collections::BTreeMap<String, u64>,
    capabilities: Capabilities,
    unattributed_tool_steps: bool,
}
pub struct Scripted(Mutex<State>);

impl Scripted {
    /// One turn. Add more with `then`. A turn without a script fails loudly.
    pub fn new(steps: impl IntoIterator<Item = Step>) -> Arc<Self> {
        let s = Self::build(None);
        s.then(steps);
        s
    }
    /// Decide the steps from what the turn was given. Used once any fixed turns run out.
    pub fn replying(f: impl Fn(&Seen) -> Vec<Step> + Send + Sync + 'static) -> Arc<Self> {
        Self::build(Some(Arc::new(f)))
    }
    /// Answers every turn with "You said: ...".
    pub fn echo() -> Arc<Self> {
        Self::replying(|s| vec![answer(&format!("You said: {}", s.text()))])
    }
    fn build(reply: Option<Reply>) -> Arc<Self> {
        Arc::new(Scripted(Mutex::new(State {
            script: VecDeque::new(),
            reply,
            seen: Vec::new(),
            compacted: 0,
            compact_error: None,
            forgotten: vec![],
            review_prices: [(MODEL.into(), 10_000)].into(),
            usage: Usage {
                input_tokens: 100,
                cached_tokens: 0,
                output_tokens: 20,
                context_tokens: Some(120),
                context_window: Some(100_000),
                cost_micros: Some(50),
            },
            capabilities: Capabilities {
                tools: true,
                images: true,
                files: true,
                audio: false,
                reasoning: true,
                steer: true,
                sessions: true,
                compact: true,
                structured: true,
                executes: false,
            },
            unattributed_tool_steps: false,
        })))
    }
    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(|p| p.into_inner())
    }
    /// Script the next turn after those already scripted.
    pub fn then(&self, steps: impl IntoIterator<Item = Step>) -> &Self {
        self.state().script.push_back(steps.into_iter().collect());
        self
    }
    /// What every turn reports having used.
    pub fn uses(&self, usage: Usage) -> &Self {
        self.state().usage = usage;
        self
    }
    /// Simulate a change to the models with known review bounds, in millionths of USD.
    pub fn review_prices(&self, prices: &[(&str, u64)]) {
        self.state().review_prices = prices.iter().map(|(id, price)| (id.to_string(), *price)).collect();
    }
    pub fn can(&self, capabilities: Capabilities) -> &Self {
        self.state().capabilities = capabilities;
        self
    }
    /// Keep scripted observations separate from host dispatches, like an ACP program.
    /// Use `Step::Emit` for any reported tool steps.
    pub fn with_unattributed_tool_steps(&self) -> &Self {
        self.state().unattributed_tool_steps = true;
        self
    }
    /// Every turn so far, oldest first.
    pub fn seen(&self) -> Vec<Seen> {
        self.state().seen.clone()
    }
    pub fn last(&self) -> Option<Seen> {
        self.state().seen.last().cloned()
    }
    pub fn fail_next_compaction(&self, error: Error) {
        self.state().compact_error = Some(error);
    }
    pub fn compactions(&self) -> usize {
        self.state().compacted
    }
    /// Sessions the harness asked to delete.
    pub fn forgotten(&self) -> Vec<String> {
        self.state().forgotten.clone()
    }
    fn note(&self, at: usize, f: impl FnOnce(&mut Seen)) {
        if let Some(s) = self.state().seen.get_mut(at) {
            f(s);
        }
    }

    async fn use_tools(
        &self,
        at: usize,
        calls: Vec<(String, Value)>,
        n: &mut usize,
        tools: &Arc<dyn ToolHost>,
        events: &mpsc::Sender<TurnEvent>,
    ) {
        let report_steps = !self.unattributed_tool_steps();
        let mut running = Vec::new();
        for (name, input) in calls {
            *n += 1;
            let id = format!("call_{n}");
            if report_steps {
                let _ = events
                    .send(TurnEvent::ToolStarted {
                        call: id.clone(),
                        name: name.clone(),
                        title: name.clone(),
                        input: input.clone(),
                    })
                    .await;
            }
            running.push(async move { (id, tools.call(&name, input).await) });
        }
        for (id, result) in futures::future::join_all(running).await {
            let end = report_steps.then(|| {
                let output = match &result {
                    Ok(v) => v.clone(),
                    Err(e) => {
                        json!({ "error": { "code": e.code, "message": e.message, "recovery": e.recovery } })
                    }
                };
                TurnEvent::ToolEnded { call: id, ok: result.is_ok(), output }
            });
            self.note(at, |s| s.results.push(result));
            if let Some(event) = end {
                let _ = events.send(event).await;
            }
        }
    }
}

async fn stream(text: &str, item: &str, last: bool, events: &mpsc::Sender<TurnEvent>) {
    for piece in text.split_inclusive(' ') {
        let _ = events.send(TurnEvent::TextDelta { item: item.into(), text: piece.into() }).await;
    }
    let _ = events.send(TurnEvent::Text { item: item.into(), text: text.into(), last }).await;
}

#[async_trait]
impl Runtime for Scripted {
    fn capabilities(&self) -> Capabilities {
        self.state().capabilities.clone()
    }
    fn unattributed_tool_steps(&self) -> bool {
        self.state().unattributed_tool_steps
    }
    fn supports_one_request(&self) -> bool {
        true
    }
    async fn turn_once(&self, req: TurnRequest, events: mpsc::Sender<TurnEvent>) -> Result<Ended> {
        self.turn(req, events).await
    }
    fn review_cost_bound(&self, model: &str, _: usize, _: chausar_kernel::Ms) -> Option<u64> {
        self.state().review_prices.get(model).copied()
    }
    async fn review_turn(&self, req: TurnRequest, events: mpsc::Sender<TurnEvent>) -> Result<Ended> {
        self.turn(req, events).await
    }
    async fn models(&self) -> Result<Vec<ModelInfo>> {
        Ok(vec![ModelInfo {
            id: MODEL.into(),
            name: "Scripted".into(),
            description: Some("Follows a test script.".into()),
            context_window: Some(100_000),
            max_output: None,
            efforts: vec![Effort::Low, Effort::Medium, Effort::High],
            hosted: None,
            is_default: true,
            capabilities: self.capabilities(),
        }])
    }
    async fn turn(&self, req: TurnRequest, events: mpsc::Sender<TurnEvent>) -> Result<Ended> {
        self.turn_tracked(req, events, &mut None).await
    }
    async fn turn_tracked(
        &self,
        mut req: TurnRequest,
        events: mpsc::Sender<TurnEvent>,
        receipts: &mut Option<Steering>,
    ) -> Result<Ended> {
        let receipts = Steering::begin(receipts);
        let tools = req.tools.tools().await?.into_iter().map(|t| t.name).collect();
        if let Some(guard) = &req.prompt_guard {
            guard()?;
        }
        let seen = Seen {
            run_id: req.run_id.clone(),
            model: req.model.clone(),
            effort: req.effort,
            system: req.system.clone(),
            input: req.input.clone(),
            history: req.history.clone(),
            session: req.session.clone(),
            output_schema: req.output_schema.clone(),
            cwd: req.cwd.clone(),
            extra_dirs: req.extra_dirs.clone(),
            network: req.network,
            own_tools: req.own_tools,
            had_mcp: req.mcp.is_some(),
            tools,
            steered: vec![],
            results: vec![],
        };
        let (at, steps, usage) = {
            let mut s = self.state();
            let steps = match (s.script.pop_front(), &s.reply) {
                (Some(steps), _) => steps,
                (None, Some(f)) => f(&seen),
                (None, None) => {
                    return Err(Error::internal(format!(
                        "the scripted runtime has no turn left for: {}",
                        seen.text()
                    )));
                }
            };
            s.seen.push(seen);
            (s.seen.len() - 1, steps, s.usage.clone())
        };
        let session = req.session.clone().or_else(|| Some(format!("scripted_{at}")));
        let model = req.model.clone().or_else(|| Some(MODEL.into()));
        let _ = events.send(TurnEvent::Started { session: session.clone(), model: model.clone() }).await;
        let cancel = req.cancel.clone();
        let (mut said, mut calls) = (0, 0);
        let end = |text: String, data: Option<Value>| Ended {
            session: session.clone(),
            model: model.clone(),
            text,
            data,
            usage: usage.clone(),
            leftover: vec![],
        };
        let mut rejected = Vec::new();
        let play = async {
            for step in steps {
                said += 1;
                let item = format!("item_{said}");
                match step {
                    Step::Emit(e) => drop(events.send(e).await),
                    Step::Say(t) => stream(&t, &item, false, &events).await,
                    Step::Call { name, input } => {
                        self.use_tools(at, vec![(name, input)], &mut calls, &req.tools, &events).await
                    }
                    Step::CallAll(all) => self.use_tools(at, all, &mut calls, &req.tools, &events).await,
                    Step::Ask { acts, wait } => {
                        let asks = acts.iter().map(|a| tokio::time::timeout(wait, req.tools.permit(a)));
                        for got in futures::future::join_all(asks).await {
                            let said = match got {
                                Ok(Ok(Permit::Yes | Permit::Reviewed(_))) => "yes",
                                Ok(Ok(Permit::No)) => "no",
                                Ok(Err(_)) => "error",
                                Err(_) => "no answer",
                            };
                            self.note(at, |s| s.results.push(Ok(json!(said))));
                        }
                    }
                    Step::Pause(d) => tokio::time::sleep(d).await,
                    Step::AwaitSteer | Step::RejectSteer => match req.steer.recv().await {
                        Some(more) => {
                            let ticket = receipts.received();
                            if matches!(step, Step::RejectSteer) {
                                rejected.extend(more);
                            } else {
                                receipts.confirm(ticket);
                                self.note(at, |s| s.steered.extend(more));
                            }
                        }
                        None => std::future::pending().await,
                    },
                    Step::Hang => std::future::pending().await,
                    Step::Fail(e) => return Err(e),
                    Step::Answer(t) => {
                        stream(&t, &item, true, &events).await;
                        let _ = events.send(TurnEvent::Usage(usage.clone())).await;
                        let data = req.output_schema.as_ref().and_then(|_| serde_json::from_str(&t).ok());
                        return Ok(end(t, data));
                    }
                    Step::AnswerData(v) => {
                        let t = v.to_string();
                        stream(&t, &item, true, &events).await;
                        let _ = events.send(TurnEvent::Usage(usage.clone())).await;
                        return Ok(end(t, Some(v)));
                    }
                }
            }
            Ok(end(String::new(), None))
        };
        let ended = tokio::select! {
            r = play => r,
            _ = cancel.cancelled() => Err(Error::new(Code::Cancelled, "Stopped.")),
        };
        ended.map(|e| {
            rejected.extend(leftover(&mut req.steer));
            Ended { leftover: rejected, ..e }
        })
    }
    async fn compact(&self, session: &str) -> Result<Option<String>> {
        let mut state = self.state();
        state.compacted += 1;
        if let Some(error) = state.compact_error.take() {
            return Err(error);
        }
        Ok(Some(session.to_string()))
    }
    async fn forget(&self, session: &str) -> Result<bool> {
        self.state().forgotten.push(session.into());
        Ok(true)
    }
}

/// Tools for a turn, as closures. For tests that have no engine behind them.
#[derive(Default)]
pub struct Tools(Vec<(chausar_kernel::ToolSpec, ToolFn)>);
type ToolFn = Arc<dyn Fn(Value) -> Result<Value> + Send + Sync>;
impl Tools {
    pub fn none() -> Arc<dyn ToolHost> {
        Arc::new(Self::default())
    }
    pub fn with(
        mut self,
        name: &str,
        description: &str,
        input_schema: Value,
        f: impl Fn(Value) -> Result<Value> + Send + Sync + 'static,
    ) -> Self {
        self.0.push((
            chausar_kernel::ToolSpec {
                name: name.into(),
                title: name.into(),
                description: description.into(),
                effect: chausar_kernel::Effect::Read,
                agent: true,
                input_schema,
                output_schema: None,
                idempotent: true,
                timeout_secs: 30,
            },
            Arc::new(f),
        ));
        self
    }
}
#[async_trait]
impl ToolHost for Tools {
    async fn tools(&self) -> Result<Vec<chausar_kernel::ToolSpec>> {
        Ok(self.0.iter().map(|t| t.0.clone()).collect())
    }
    async fn call(&self, name: &str, input: Value) -> Result<Value> {
        match self.0.iter().find(|t| t.0.name == name) {
            Some((_, f)) => f(input),
            None => Err(Error::not_found("tool", name)),
        }
    }
}

/// A turn with nothing special about it. Keep the sender to steer.
pub fn request(
    text: &str,
    cwd: &std::path::Path,
    tools: Arc<dyn ToolHost>,
) -> (TurnRequest, mpsc::Sender<Vec<Input>>) {
    let (steer_tx, steer) = mpsc::channel(8);
    let req = TurnRequest {
        run_id: chausar_kernel::new_id("run"),
        model: None,
        effort: Some(Effort::Low),
        system: "You are a test assistant. Be brief.".into(),
        input: vec![Input::Text { text: text.into() }],
        history: vec![],
        session: None,
        reopen: None,
        prompt_guard: None,
        cwd: cwd.to_path_buf(),
        extra_dirs: vec![],
        mcp: None,
        tools,
        output_schema: None,
        network: false,
        own_tools: true,
        cancel: Default::default(),
        steer,
    };
    (req, steer_tx)
}

/// The providers module with only `runtime` in it: connected, ready and the default. Nothing is
/// looked for on this computer and nothing leaves it.
pub fn module(runtime: Arc<Scripted>) -> impl Module {
    struct Only(Arc<ProviderHub>);
    #[async_trait]
    impl Module for Only {
        fn name(&self) -> &'static str {
            "providers"
        }
        fn register(&self, s: &mut Setup) {
            s.provide(self.0.clone());
        }
    }
    let hub = ProviderHub::empty();
    hub.add(PROVIDER, "Scripted", runtime);
    Only(Arc::new(hub))
}

/// The environment variable naming the folder of a Codex signed in through Chausar, for live tests.
pub const LIVE_CODEX_HOME: &str = "CHAUSAR_LIVE_CODEX_HOME";

/// Codex for a live test, in the folder named by `CHAUSAR_LIVE_CODEX_HOME`: one the owner signed in
/// to through Chausar. Without it the test is skipped and says so. Never the owner's own `~/.codex`,
/// whose conversations their Codex app lists.
pub fn live_codex() -> Option<crate::codex::Codex> {
    let Some(home) = std::env::var_os(LIVE_CODEX_HOME).map(std::path::PathBuf::from) else {
        println!(
            "skipped: name a Codex folder signed in through Chausar in {LIVE_CODEX_HOME}. Live tests never use ~/.codex."
        );
        return None;
    };
    let owners = std::env::var_os("HOME").map(|h| std::path::Path::new(&h).join(".codex"));
    assert!(
        home.file_name().is_none_or(|n| n != ".codex") && Some(&home) != owners.as_ref(),
        "{LIVE_CODEX_HOME} names the owner's own Codex folder; name Chausar's instead"
    );
    Some(crate::codex::Codex::at(None, home))
}
