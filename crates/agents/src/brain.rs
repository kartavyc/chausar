//! One piece of thinking by a model outside any conversation: reviewing, summarising, learning.
//! It sees only what it is given and has no tools unless some are passed.

use crate::plan::free::{Free, KILLED};
use crate::types::Provenance;
use chausar_kernel::{Autonomy, Code, Ctx, Error, Result, ToolSpec, new_id};
use chausar_providers::runtime::{Input, ToolHost, TurnEvent, TurnRequest};
use chausar_providers::{Choice, ProviderHub, Resolved, RunUsage};
use rusqlite::OptionalExtension;
use serde_json::Value;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::mpsc;

/// What a program gets to end in good order after it was told to stop.
const GRACE: Duration = Duration::from_secs(30);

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
    cost_micros: Option<u64>,
}

enum Mode {
    Ordinary,
    OneRequest,
    Background,
}

pub async fn think(c: &Ctx, t: Think) -> Result<Thought> {
    run(c, t, true, 2, None, Mode::Ordinary).await
}
/// A single sample cannot inherit local programs or tools from the source run.
pub(crate) async fn text_only(c: &Ctx, mut t: Think) -> Result<Thought> {
    t.tools = None;
    t.schema = None;
    run(c, t, false, 2, None, Mode::Ordinary).await
}
/// A text turn on the already selected client, including session-based programs.
pub(crate) async fn text_on(c: &Ctx, mut t: Think, client: Resolved) -> Result<Thought> {
    t.tools = None;
    t.schema = None;
    run(c, t, false, 1, Some(client), Mode::Ordinary).await
}
/// One harness turn for a structured answer, without inherited terminal or tools.
pub(crate) async fn review(c: &Ctx, mut t: Think) -> Result<Thought> {
    t.tools = None;
    run(c, t, false, 1, None, Mode::Ordinary).await
}
/// One explicit request on the account checked at dispatch. A completed
/// response that fails its schema returns no data and cannot be acted on.
pub(crate) async fn review_on(c: &Ctx, mut t: Think, client: Resolved) -> Result<Thought> {
    t.tools = None;
    run(c, t, false, 1, Some(client), Mode::OneRequest).await
}

/// Use exactly the client checked for this background request. Resolving a
/// default again after the check could send history to a different account.
pub(crate) async fn background(c: &Ctx, mut t: Think, client: Resolved) -> Result<(Thought, Option<u64>)> {
    t.tools = None;
    let answer = run(c, t, false, 1, Some(client), Mode::Background).await?;
    let cost = answer.cost_micros;
    Ok((answer, cost))
}
async fn run(
    c: &Ctx,
    t: Think,
    inherit: bool,
    attempts: u32,
    mut client: Option<Resolved>,
    mode: Mode,
) -> Result<Thought> {
    let hub =
        c.k.ext::<ProviderHub>().ok_or_else(|| Error::missing("provider", "No AI provider is set up."))?;
    // Thinking about work that may not use the runtime's own tools may not either.
    let may = inherit
        && c.read(|db| {
            let free = db.query_row("SELECT tools IS NULL FROM runs WHERE id=?", [&t.run_id], |r| r.get(0));
            Ok(free.optional()?.unwrap_or(true))
        })?;
    let mut prompt = t.prompt.clone();
    let mut last = String::new();
    let mut attempt = 0;
    let bounded = matches!(mode, Mode::Background);
    while attempt < attempts {
        let r = match client.take() {
            Some(r) => r,
            None => hub.resolve(&c.k, c.workspace()?, &t.choice)?,
        };
        // Work that may not change anything now is thought about without them too (`plan`).
        let agent = t.agent_id.as_deref().unwrap_or_default();
        let mut free = if may && r.runtime.capabilities().executes {
            Free::take(&c.k, agent, &t.run_id).await?
        } else {
            None
        };
        if may {
            let (allowed, working) = c.read(|db| {
                let run = crate::run::get(db, &t.run_id)?;
                Ok((
                    crate::agent::autonomy(db, agent, &run.id)? > Autonomy::Suggest,
                    run.state == crate::run::RunState::Checking,
                ))
            })?;
            if !working {
                return Err(Error::new(Code::Cancelled, "This work was stopped."));
            }
            if !allowed {
                free = None;
            }
        }
        let cancel = c.cancel.child_token();
        // An empty folder: whatever this runtime can do by itself, there is nothing here to touch.
        let cwd = c.k.home().dir("scratch")?.join(new_id("think"));
        std::fs::create_dir_all(&cwd)?;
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
            prompt_guard: None,
            cwd: cwd.clone(),
            extra_dirs: vec![],
            mcp: lease.as_ref().map(|l| l.address.clone()),
            tools,
            output_schema: t.schema.clone().filter(|_| native),
            network: false,
            own_tools: free.is_some(),
            cancel: cancel.clone(),
            steer,
        };
        let (mut again, mut killed) = (false, false);
        let out = {
            let work = tokio::time::timeout(Duration::from_secs(600), async {
                match mode {
                    Mode::Ordinary => r.runtime.turn(req, events).await,
                    Mode::OneRequest => r.runtime.turn_once(req, events).await,
                    Mode::Background => r.runtime.review_turn(req, events).await,
                }
            });
            tokio::pin!(work);
            let shut = async {
                match free.as_mut() {
                    Some(f) => f.over().await,
                    None => std::future::pending().await,
                }
            };
            tokio::select! {
                out = &mut work => {
                    killed = out.is_err();
                    out
                }
                _ = shut => {
                    again = true;
                    cancel.cancel();
                    match tokio::time::timeout(GRACE, &mut work).await {
                        Ok(out) => out,
                        Err(_) => {
                            killed = true;
                            Ok(Err(Error::new(Code::Cancelled, "This was stopped.")))
                        }
                    }
                }
            }
        };
        if free.is_some() && killed {
            tokio::time::sleep(KILLED).await; // it would not end by itself
        }
        drop(free); // the program is gone
        drain.abort();
        drop(lease);
        let _ = remove(cwd);
        let out = out.unwrap_or_else(|_| Err(Error::new(Code::Timeout, "The model took too long.")));
        let opened = opened.lock().unwrap_or_else(|p| p.into_inner()).take();
        if let Some(s) = out.as_ref().ok().and_then(|e| e.session.clone()).or(opened) {
            let ws = c.workspace()?;
            c.k.db().write(|tx| crate::session::leave(tx, ws, &r.provider_id, &s, None))?;
        }
        if again
            && out.is_err()
            && !c.cancel.is_cancelled()
            && c.read(|db| Ok(crate::run::get(db, &t.run_id)?.state == crate::run::RunState::Checking))?
        {
            continue; // the plan comes first now, so it thinks again without tools of its own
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
        let tokens = (e.usage.input_tokens, e.usage.output_tokens);
        let cost_micros = e.usage.cost_micros;
        let Some(schema) = &t.schema else {
            return Ok(Thought { text: e.text, data: None, by, tokens, cost_micros });
        };
        match crate::json::fit(e.data, &e.text, schema) {
            Ok(v) => return Ok(Thought { text: e.text, data: Some(v), by, tokens, cost_micros }),
            // The provider completed the single request. Its receipt is definitive
            // even if the response was unusable. The caller must validate data
            // before assigning work. Never resend the prompt for correction.
            Err(_) if matches!(mode, Mode::OneRequest) => {
                return Ok(Thought { text: String::new(), data: None, by, tokens, cost_micros });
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
fn remove(p: PathBuf) -> std::io::Result<()> {
    std::fs::remove_dir_all(p)
}
