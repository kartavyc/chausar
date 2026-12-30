//! One piece of thinking by a model outside any conversation: reviewing, summarising, learning.
//! It sees only what it is given and has no tools unless some are passed.

use crate::types::Provenance;
use chausar_kernel::{Code, Ctx, Error, Result, ToolSpec};
use chausar_providers::runtime::{Input, PromptGuard, ToolHost, TurnEvent, TurnRequest};
use chausar_providers::{Choice, ProviderHub, Resolved, RunUsage};
use serde_json::Value;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::mpsc;

mod scratch;
#[cfg(unix)]
pub(crate) use scratch::{Rechecks, register as register_scratch};

pub struct NoTools;
#[async_trait::async_trait]
impl ToolHost for NoTools {
    async fn tools(&self) -> Result<Vec<ToolSpec>> {
        Ok(vec![])
    }
    async fn call(&self, name: &str, _: Value) -> Result<Value> {
        Err(Error::not_found("tool", name))
    }
}

pub struct Think {
    /// Whose usage this is.
    pub run_id: String,
    pub agent_id: Option<String>,
    /// Keeps this call's usage apart from the run's own turns.
    pub turn: u32,
    pub choice: Choice,
    pub system: String,
    pub prompt: String,
    pub schema: Option<Value>,
    pub tools: Option<Arc<dyn ToolHost>>,
}
pub struct Thought {
    pub text: String,
    pub data: Option<Value>,
    pub by: Provenance,
    pub tokens: (u64, u64),
    pub(crate) cached_tokens: u64,
    cost_micros: Option<u64>,
}

enum Mode {
    Ordinary,
    RunSummary,
    GoalReview,
    OneRequest,
    Background,
}

/// A goal review can be replayed, so it only gets the supplied read-only tool host.
pub(crate) async fn review_goal(c: &Ctx, t: Think, worker_turn: u32) -> Result<Thought> {
    let (ctx, id) = (c.clone(), t.run_id.clone());
    let guard: PromptGuard = Arc::new(move || crate::toolbox::check_review(&ctx, &id, worker_turn));
    run(c, t, Some(guard), 2, None, Mode::GoalReview).await
}
/// A single sample cannot inherit local programs or tools from the source run.
pub(crate) async fn text_only(
    c: &Ctx,
    mut t: Think,
    client: Resolved,
    guard: PromptGuard,
) -> Result<Thought> {
    t.tools = None;
    t.schema = None;
    run(c, t, Some(guard), 1, Some(client), Mode::OneRequest).await
}
/// Count an automatic summary against the run that requested it, even if
/// the history changes and its result has to be discarded.
pub(crate) async fn run_summary(c: &Ctx, mut t: Think, client: Resolved) -> Result<Thought> {
    t.tools = None;
    t.schema = None;
    run(c, t, None, 1, Some(client), Mode::RunSummary).await
}
/// A text turn on the already selected client, including session-based programs.
pub(crate) async fn text_on(c: &Ctx, t: Think, client: Resolved) -> Result<Thought> {
    text_on_guarded(c, t, client, None).await
}

pub(crate) async fn text_on_guarded(
    c: &Ctx,
    mut t: Think,
    client: Resolved,
    guard: Option<PromptGuard>,
) -> Result<Thought> {
    t.tools = None;
    t.schema = None;
    run(c, t, guard, 1, Some(client), Mode::Ordinary).await
}
/// One harness turn for a structured answer, without inherited terminal or tools.
pub(crate) async fn review(c: &Ctx, mut t: Think) -> Result<Thought> {
    t.tools = None;
    run(c, t, None, 1, None, Mode::Ordinary).await
}
/// One explicit request on the account checked at dispatch. A completed
/// response that fails its schema returns no data and cannot be acted on.
pub(crate) async fn review_on(c: &Ctx, mut t: Think, client: Resolved) -> Result<Thought> {
    t.tools = None;
    run(c, t, None, 1, Some(client), Mode::OneRequest).await
}

/// Use exactly the client checked for this background request. Resolving a
/// default again after the check could send history to a different account.
pub(crate) async fn background(c: &Ctx, t: Think, client: Resolved) -> Result<(Thought, Option<u64>)> {
    background_guarded(c, t, client, None).await
}
pub(crate) async fn background_guarded(
    c: &Ctx,
    mut t: Think,
    client: Resolved,
    guard: Option<PromptGuard>,
) -> Result<(Thought, Option<u64>)> {
    t.tools = None;
    let answer = run(c, t, guard, 1, Some(client), Mode::Background).await?;
    let cost = answer.cost_micros;
    Ok((answer, cost))
}
async fn run(
    c: &Ctx,
    t: Think,
    prompt_guard: Option<PromptGuard>,
    attempts: u32,
    mut client: Option<Resolved>,
    mode: Mode,
) -> Result<Thought> {
    let hub =
        c.k.ext::<ProviderHub>().ok_or_else(|| Error::missing("provider", "No AI provider is set up."))?;
    let mut prompt = t.prompt.clone();
    let mut last = String::new();
    let mut attempt = 0;
    let bounded = matches!(mode, Mode::Background);
    while attempt < attempts {
        if let Some(check) = &prompt_guard {
            check()?;
        }
        let ws = c.workspace()?;
        let rule = c.read(|db| crate::agent::required_ai::read(db, ws))?;
        let r = match (client.take(), &rule) {
            // Checked for this request before the owner chose another AI for every agent.
            (Some(r), Some(rule))
                if rule.provider_id.as_ref() != Some(&r.provider_id) || rule.model != r.model =>
            {
                return Err(crate::agent::required_ai::refused());
            }
            (Some(r), _) => r,
            (None, rule) => hub.resolve(&c.k, ws, rule.as_ref().unwrap_or(&t.choice))?,
        };
        let cancel = c.cancel.child_token();
        // A review has its own empty folder, away from the worker's workspace.
        let scratch = scratch::Scratch::new(c, t.agent_id.as_deref())?;
        let native = !bounded && r.runtime.capabilities().structured;
        let ask = match &t.schema {
            Some(s) if !native && !bounded => format!(
                "{prompt}\n\nAnswer with one JSON object and nothing else. It must match this schema:\n{s}"
            ),
            _ => prompt.clone(),
        };
        let tools: Arc<dyn ToolHost> = t.tools.clone().unwrap_or_else(|| Arc::new(NoTools));
        let lease = match &t.tools {
            Some(h) => Some(crate::mcp::lend(&c.k, h.clone()).await?),
            None => None,
        };
        let (events, mut seen) = mpsc::channel::<TurnEvent>(64);
        let (_steer, steer) = mpsc::channel(1);
        // A question on its own leaves nothing behind, whether or not it was answered.
        let opened = Arc::new(Mutex::new(None));
        let note = opened.clone();
        let drain = tokio::spawn(async move {
            while let Some(e) = seen.recv().await {
                if let TurnEvent::Started { session: Some(s), .. } = e {
                    *note.lock().unwrap_or_else(|p| p.into_inner()) = Some(s);
                }
            }
        });
        let req = TurnRequest {
            run_id: t.run_id.clone(),
            model: r.model.clone(),
            effort: r.effort,
            system: t.system.clone(),
            input: vec![Input::Text { text: ask }],
            history: vec![],
            session: None,
            reopen: None,
            prompt_guard: prompt_guard.clone(),
            cwd: scratch.path().to_owned(),
            extra_dirs: vec![],
            mcp: lease.as_ref().map(|l| l.address.clone()),
            tools,
            output_schema: t.schema.clone().filter(|_| native),
            network: false,
            own_tools: false,
            cancel,
            steer,
        };
        let origin = c.read(|db| crate::session::Origin::capture(db, &r, None))?;
        let started = std::time::Instant::now();
        let out = tokio::time::timeout(Duration::from_secs(600), async {
            match mode {
                Mode::Ordinary | Mode::RunSummary => r.runtime.turn(req, events).await,
                Mode::GoalReview => r.runtime.goal_review_turn(req, events).await,
                Mode::OneRequest => r.runtime.turn_once(req, events).await,
                Mode::Background => r.runtime.review_turn(req, events).await,
            }
        })
        .await;
        drain.abort();
        drop(lease);
        drop(scratch);
        let out = out.unwrap_or_else(|_| Err(Error::new(Code::Timeout, "The model took too long.")));
        let opened = opened.lock().unwrap_or_else(|p| p.into_inner()).take();
        if let Some(s) = out.as_ref().ok().and_then(|e| e.session.clone()).or(opened) {
            let ws = c.workspace()?;
            c.k.db().write(|tx| origin.leave(tx, ws, &s, None))?;
        }
        // Meter a completed bounded request even if consent was withdrawn
        // while it ran. The memory writer checks again before using the result.
        if !bounded && let Some(check) = &prompt_guard {
            check()?;
        }
        // A local denial must neither trigger another review attempt nor
        // mark the provider account as out of credit.
        if matches!(mode, Mode::GoalReview)
            && out.is_err()
            && let Some(host) = &t.tools
        {
            host.check_usage(&Default::default())?;
        }
        hub.report_turn(&c.k, &r, out.as_ref().err())?;
        let e = out?;
        let by =
            Provenance { provider: Some(r.provider_id.clone()), model: e.model.clone().or(r.model.clone()) };
        hub.record(
            &c.k,
            RunUsage {
                workspace_id: c.workspace()?.to_string(),
                run_id: t.run_id.clone(),
                turn: t.turn + attempt,
                agent_id: t.agent_id.clone(),
                provider_id: r.provider_id,
                model: by.model.clone(),
                usage: e.usage.clone(),
            },
        )?;
        if matches!(mode, Mode::RunSummary | Mode::GoalReview) {
            let charge = crate::types::Used::model(&e.usage, started.elapsed());
            c.k.db().write(|tx| {
                let mut used = crate::run::get(tx, &t.run_id)?.used;
                used.add(&charge);
                crate::run::flow::set_json(tx, &t.run_id, "used", &used)
            })?;
        }
        if matches!(mode, Mode::GoalReview)
            && let Some(host) = &t.tools
        {
            host.check_usage(&Default::default())?;
        }
        let tokens = (e.usage.input_tokens, e.usage.output_tokens);
        let cached_tokens = e.usage.cached_tokens.min(tokens.0);
        let cost_micros = e.usage.cost_micros;
        let Some(schema) = &t.schema else {
            return Ok(Thought { text: e.text, data: None, by, tokens, cached_tokens, cost_micros });
        };
        match crate::json::fit(e.data, &e.text, schema) {
            Ok(v) => {
                return Ok(Thought { text: e.text, data: Some(v), by, tokens, cached_tokens, cost_micros });
            }
            // The provider completed the single request. Its receipt is definitive
            // even if the response was unusable. The caller must validate data
            // before assigning work. Never resend the prompt for correction.
            Err(_) if matches!(mode, Mode::OneRequest) => {
                return Ok(Thought {
                    text: String::new(),
                    data: None,
                    by,
                    tokens,
                    cached_tokens,
                    cost_micros,
                });
            }
            Err(why) => {
                last = why;
                prompt = format!("{}\n\nYour last answer did not fit: {last}. Answer again.", t.prompt);
                attempt += 1;
            }
        }
    }
    Err(Error::new(Code::Unavailable, "The model did not give a usable answer.").detail(last))
}
