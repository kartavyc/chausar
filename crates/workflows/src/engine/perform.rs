//! Doing one step that reaches beyond the database: a tool, a web call, code or a model.
//!
//! A step is claimed in one transaction and recorded in another. In between, the process may die.
//! `recover` is what happens then: look things up again, trust the receipt, or ask the owner.

use super::agent_review;
use super::data;
use super::flow::{Flow, Verdict};
use super::store::{self, Mode, Preview, Run, Step, Wait, WaitKind};
use crate::def::*;
use crate::expr;
use crate::graph::Plan;
use crate::machines::{StepEvent, StepMachine, StepState};
use crate::shape::{self, Shape};
use crate::validate::keyed;
use chausar_kernel::external::{self, ReceiptState};
use chausar_kernel::job::{Job, JobCtx, JobHandler, Outcome};
use chausar_kernel::kernel::AnswerForm;
use chausar_kernel::rusqlite::{Connection, OptionalExtension};
use chausar_kernel::{
    Actor, Code, Effect, Error, HOUR, Kernel, MINUTE, Ms, Reach, Result, SECOND, ToolSpec, Tx,
};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::time::Duration;
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone, Deserialize)]
pub struct Turn {
    pub step_id: String,
    pub turn: u32,
}

/// Everything needed to do the step without reading the journal again.
#[derive(Clone)]
struct Work {
    run: Run,
    step: Step,
    node: Node,
    /// False when an earlier attempt was cut off in the middle.
    fresh: bool,
    /// When this turn was first claimed.
    since: Ms,
    approval_deadline: Option<Ms>,
    /// How far it may go, worked out when the step begins.
    reach: Option<Reach>,
}
impl Work {
    fn context(&self, k: &Kernel) -> chausar_kernel::Ctx {
        let actor = self.run.actor(&self.step.tag(), self.reach.clone());
        k.ctx(actor, Some(&self.run.workspace_id)).with_approval_wait(self.approval_deadline)
    }
    fn resume(&self, key: &str) -> Option<&Value> {
        self.step.resume.as_ref()?.get(key)
    }
}
/// What came of it.
struct Report {
    verdict: Verdict,
    preview: Option<Preview>,
    cost: Option<i64>,
}
impl From<Verdict> for Report {
    fn from(verdict: Verdict) -> Report {
        Report { verdict, preview: None, cost: None }
    }
}

pub struct StepJob;
#[async_trait::async_trait]
impl JobHandler for StepJob {
    async fn run(&self, job: JobCtx) -> Result<Outcome> {
        let t: Turn = job.payload()?;
        let claimed = job.k.db().write_as("system:workflows", |tx| claim(tx, &t));
        let mut work = match claimed {
            Ok(Some(w)) => w,
            Ok(None) => return Outcome::done(),
            Err(e) if e.code == Code::NotFound => return Outcome::done(), // the run was deleted
            Err(e) => return Err(e),
        };
        work.reach = crate::hands::reach(&job.k, &work.run.workspace_id, &work.run.hands);
        // The work goes on in its own task: if this job is cancelled while something is being sent,
        // its outcome is still recorded. Whatever can safely be cut off listens to `light`.
        let light = job.k.stopping().child_token();
        let task = tokio::spawn({
            let (k, light) = (job.k.clone(), light.clone());
            async move {
                let report = perform(&k, &work, &light).await;
                record(&k, &work, report).await
            }
        });
        tokio::select! {
            r = task => r??,
            _ = job.cancel.cancelled() => {
                light.cancel();
                return Err(Error::new(Code::Cancelled, "Stopped."));
            }
        }
        Outcome::done()
    }
    async fn gave_up(&self, k: &Kernel, job: &Job, e: &Error) {
        let Ok(t) = serde_json::from_value::<Turn>(job.payload.clone()) else { return };
        let r =
            k.db().write_as("system:workflows", |tx| settle(tx, &t, Report::from(Verdict::Fail(e.clone()))));
        if let Err(e) = r {
            tracing::error!(step = %t.step_id, error = ?e, "could not record a failed step");
        }
    }
}

/// Take the step for this turn. A step claimed before and never finished comes back as not fresh.
fn claim(tx: &Tx, t: &Turn) -> Result<Option<Work>> {
    let mut step = store::step(tx, &t.step_id)?;
    if step.turn != t.turn {
        return Ok(None);
    }
    let fresh = match step.state {
        StepState::Ready => true,
        StepState::Running => false,
        _ => return Ok(None),
    };
    let since = if fresh { tx.now } else { step.updated_at };
    let run = store::run(tx, &step.run_id)?;
    // A queued step can win the race with the cutoff job after restart.
    let routine = if run.parent_step_id.is_some() {
        tx.query_row("SELECT routine_id FROM workflow_runs WHERE id=?", [&run.root_run_id], |row| {
            row.get::<_, Option<String>>(0)
        })?
    } else {
        run.routine_id.clone()
    };
    if let Some(id) = routine
        && crate::routines::deadline::expire(tx, &crate::routines::get_row(tx, &id)?)?
    {
        return Ok(None);
    }
    let plan = store::plan(tx, &run.hash)?;
    let node = plan.find(&step.node_id).map(|i| plan.node(i).clone());
    let node =
        node.ok_or_else(|| Error::internal(format!("step {} is not in this version", step.node_id)))?;
    if fresh {
        step.attempt += 1;
        step.started_at = step.started_at.or(Some(tx.now));
        if step.input.is_none() {
            match prepare(tx, &run, &plan, &node, &step.iter) {
                Ok(v) => step.input = Some(v),
                Err(e) => {
                    store::put_step(tx, &step)?;
                    step.state = tx.advance::<StepMachine>(&step.id, StepEvent::Start, None)?;
                    settle(tx, t, Report::from(Verdict::Fail(e)))?;
                    return Ok(None);
                }
            }
        }
        store::put_step(tx, &step)?;
        step.state = tx.advance::<StepMachine>(&step.id, StepEvent::Start, None)?;
    }
    let run_limit = plan
        .def
        .settings
        .timeout_minutes
        .filter(|m| *m > 0)
        .zip(run.started_at)
        .map(|(m, at)| at + Ms::from(m) * MINUTE);
    let step_limit = node.timeout_secs.filter(|s| *s > 0).map(|s| since + Ms::from(s) * SECOND);
    let approval_deadline = run_limit.into_iter().chain(step_limit).min();
    Ok(Some(Work { run, step, node, fresh, since, reach: None, approval_deadline }))
}

/// Fill in the step's settings. The result is saved, so every later try does exactly the same.
fn prepare(tx: &Tx, run: &Run, plan: &Plan, node: &Node, iter: &str) -> Result<Value> {
    let bad = |e: ConfigError| Error::invalid("One of this step's settings cannot be read.").recovery(e.0);
    // A version saved before this was checked: what it reaches must still be written in it.
    crate::fixed::check(node, &plan.def.settings.values)?;
    let wanted = data::wanted(&Value::Object(node.config.clone()));
    let v = data::values(tx, run, plan, iter, &wanted, tx.now)?;
    let ctx = expr::context(&v);
    let text = |t: &str| expr::fill(t, &ctx).map(|v| expr::text(&v));
    let some = |t: &Option<String>| t.as_deref().map(text).transpose();
    Ok(match node.kind {
        k if k.is_tool() => {
            let c: ToolConfig = node.config().map_err(bad)?;
            let (mut tool, mut input) =
                (text(&c.tool)?.trim().to_string(), Value::Object(expr::fill_map(&c.input, &ctx)?));
            // Look through the generic door, so what is behind it is judged and not the door.
            while tool == "tools.call" {
                tool = input["name"].as_str().unwrap_or_default().to_string();
                input = input["input"].take();
            }
            chausar_kernel::saved_signins::check_indirect(&tool, &input)?;
            json!({"tool": tool, "input": if input.is_null() { json!({}) } else { input }})
        }
        Kind::Http => {
            let c: HttpConfig = node.config().map_err(bad)?;
            json!({
                "method": c.method, "url": text(&c.url)?, "query": expr::fill_map(&c.query, &ctx)?,
                "headers": expr::fill_map(&c.headers, &ctx)?, "secrets": c.secrets, "body": expr::fill_all(&c.body, &ctx)?,
            })
        }
        Kind::Code => {
            let c: CodeConfig = node.config().map_err(bad)?;
            json!({"input": expr::fill_all(&c.input, &ctx)?})
        }
        Kind::Agent | Kind::Model => {
            let c: AgentConfig = node.config().map_err(bad)?;
            // A prompt that is nothing but the owner's own words from the start form stays theirs.
            let own = run.cause.by == "owner"
                && run.cause.source == store::Source::Manual
                && expr::plain_path(&c.prompt).is_some_and(|p| p.starts_with("trigger."));
            let prompt = if own { text(&c.prompt)? } else { expr::prompt(&c.prompt, &ctx)? };
            let context = c.context.as_ref().map(|x| expr::fill_all(x, &ctx)).transpose()?;
            let mut input = json!({
                "prompt": prompt, "context": context, "agent_id": some(&c.agent_id)?,
                "conversation_id": some(&c.conversation_id)?, "budget_micros": c.budget_micros,
            });
            if crate::routines::task_review::occurrence(tx, run)? {
                input["tools"] = json!([]);
            }
            input
        }
        other => return Err(Error::internal(format!("{} has no work of its own", other.as_str()))),
    })
}

/// Save the result and line up what follows, trying again if the disk is briefly busy.
async fn record(k: &Kernel, w: &Work, report: Report) -> Result<()> {
    if let Verdict::Fail(e) = &report.verdict {
        // Chausar is closing. The step is picked up again at the next start.
        if e.code == Code::Cancelled && k.stopping().is_cancelled() {
            return Err(e.clone());
        }
    }
    let asked = match &report.verdict {
        Verdict::Wait(x) if x.kind == WaitKind::Agent => x.key.split_once(':').map(|k| k.1.to_string()),
        _ => None,
    };
    let t = Turn { step_id: w.step.id.clone(), turn: w.step.turn };
    let mut report = Some(report);
    let mut pause = 50;
    loop {
        let r = k.db().write_as("system:workflows", |tx| {
            let report = report.take().ok_or_else(|| Error::internal("nothing left to record"))?;
            settle(tx, &t, report)
        });
        match r {
            Ok(()) => break,
            // The report is consumed by a try that got as far as using it; only a busy database
            // refuses before that.
            Err(_) if report.is_some() && pause < 5_000 => {
                tokio::time::sleep(Duration::from_millis(pause)).await;
                pause *= 4;
            }
            Err(e) => return Err(e),
        }
    }
    // The agent may have finished, or got stuck, while the wait was being written.
    if let Some(id) = asked {
        if agent_settled(k, &w.run.workspace_id, &id).await {
            super::jobs::heard(k, &format!("agent_run:{id}"))?;
        } else {
            super::jobs::agent_asks(k, &w.run.workspace_id, &id).await?;
        }
    }
    Ok(())
}
fn settle(tx: &Tx, t: &Turn, r: Report) -> Result<()> {
    let mut s = store::step(tx, &t.step_id)?;
    if s.turn != t.turn || s.state != StepState::Running {
        // A stop may have raced the policy request. Withdraw only this step's
        // own pending request, never an approval from another pass.
        if let Verdict::Wait(wait) = &r.verdict
            && wait.kind == WaitKind::Approval
            && let Some(id) = wait.key.strip_prefix("approval:")
            && let run = store::run(tx, &s.run_id)?
            && run.state == crate::machines::RunState::Cancelled
        {
            super::agent_approval::withdraw_call(tx, &run, &s, Some(id))?;
        }
        // A routine can end between agents.ask and recording the wait.
        // The normal cancellation path could not see that agent yet.
        if let Verdict::Wait(wait) = &r.verdict
            && wait.kind == WaitKind::Agent
            && let Some(id) = wait.key.strip_prefix("agent_run:")
            && let run = store::run(tx, &s.run_id)?
            && run.state == crate::machines::RunState::Cancelled
        {
            super::agent_approval::stop_agent(tx, &run.workspace_id, id)?;
        }
        return Ok(()); // stopped meanwhile
    }
    s.preview = r.preview;
    if let Some(c) = r.cost.filter(|c| *c > 0) {
        s.cost_micros = Some(s.cost_micros.unwrap_or(0) + c);
    }
    let mut flow = Flow::open(tx, &s.run_id)?;
    flow.settle(s, r.verdict)?;
    flow.pump()
}

async fn perform(k: &Kernel, w: &Work, light: &CancellationToken) -> Report {
    let input = w.step.input.clone().unwrap_or(Value::Null);
    match w.node.kind {
        Kind::Agent | Kind::Model => think(k, w, &input).await,
        Kind::Http => call(k, w, "workflows.http", input, light).await,
        Kind::Code => code(w, &input).await.into(),
        _ => {
            let name = input["tool"].as_str().unwrap_or_default().to_string();
            call(k, w, &name, input["input"].clone(), light).await
        }
    }
}

async fn code(w: &Work, input: &Value) -> Verdict {
    let Ok(c) = w.node.config::<CodeConfig>() else {
        return Verdict::Fail(Error::invalid("There is no code to run."));
    };
    let input = input["input"].clone();
    match tokio::task::spawn_blocking(move || crate::code::run(&c.code, &input)).await {
        Ok(Ok(o)) => Verdict::out(json!({"result": o.result, "logs": o.logs})),
        Ok(Err(e)) => Verdict::Fail(e),
        Err(e) => Verdict::Fail(e.into()),
    }
}

// ---- tools --------------------------------------------------------------------------------------

/// What we know about a call before making it.
struct Call {
    spec: ToolSpec,
    effect: Effect,
    /// Cutting it off or repeating it does no harm.
    harmless: bool,
    /// The tool recognises a repeat by a key that we give it.
    keyed: bool,
}

async fn call(k: &Kernel, w: &Work, name: &str, mut input: Value, light: &CancellationToken) -> Report {
    // A policy decision survives a crash between asking and journalling the wait.
    // Look before probing a connector that may no longer be installed. Even a read
    // or an idempotent operation can require approval and already have a result.
    if !w.fresh {
        match k.db().read(|db| super::agent_approval::for_call(db, &w.run, &w.step, name)) {
            Ok(Some(a)) => {
                return Verdict::Wait(Wait::new(WaitKind::Approval, format!("approval:{}", a.id), a.summary))
                    .into();
            }
            Ok(None) => {}
            Err(e) => return Verdict::Fail(e).into(),
        }
    }
    if name == "workflows.http" && (!w.fresh || w.step.turn > 0) {
        match k.db().read(|db| confirmed_without_reply(db, &w.run, &w.step, None)) {
            Ok(true) => return Verdict::out(Value::Null).into(),
            Ok(false) => {}
            Err(e) => return Verdict::Fail(e).into(),
        }
    }
    let ctx = w.context(k);
    let probe = ctx.clone().with_cancel(light.clone());
    if let Ok(spec) = probe.tool(name).await {
        Shape::new(spec.input_schema, true).fit(&mut input);
    }
    let (spec, facts) = match probe.facts(name, &input).await {
        Ok(x) => x,
        Err(e) => return absent(k, w, name, e).await.into(),
    };
    let effect = facts.effect.unwrap_or(spec.effect);
    let c = Call { harmless: effect <= Effect::Fetch || spec.idempotent, keyed: keyed(&spec), effect, spec };
    if c.keyed
        && input.get("key").and_then(Value::as_str).is_none_or(|s| s.trim().is_empty())
        && let Some(o) = input.as_object_mut()
    {
        // The same step of the same run is the same action, however often it is tried.
        o.insert("key".into(), json!(format!("wf:{}:{}", w.run.id, w.step.tag())));
    }
    if w.run.mode == Mode::Dry && effect > Effect::Fetch {
        let output = c.spec.output_schema.clone().map_or(json!({}), |s| Shape::new(s, true).sample());
        return Report {
            verdict: Verdict::out(output),
            preview: Some(Preview {
                tool: name.into(),
                title: c.spec.title.clone(),
                effect,
                summary: facts.summary.unwrap_or_else(|| c.spec.title.clone()),
            }),
            cost: None,
        };
    }
    if !w.fresh && !c.harmless {
        match recover(k, w, &c, facts.summary.as_deref()) {
            Ok(Some(v)) => return v.into(),
            Ok(None) => {}
            Err(e) => return Verdict::Fail(e).into(),
        }
    }
    let limit = w.node.timeout_secs.filter(|t| *t > 0 && c.harmless).map(|t| Duration::from_secs(t.into()));
    let r = match limit {
        Some(t) => tokio::time::timeout(t, probe.call(name, input)).await.unwrap_or_else(|_| {
            Err(Error::new(
                Code::Timeout,
                format!("\"{}\" took longer than {} seconds.", c.spec.title, t.as_secs()),
            )
            .recovery("Allow it more time, or try again."))
        }),
        None if c.harmless => probe.call(name, input).await,
        None => ctx.call(name, input).await,
    };
    match r {
        Ok(v) => Verdict::out(v).into(),
        Err(e) => troubled(k, w, &c, e).into(),
    }
}

/// The last attempt was cut off and we do not know how far it got. `None` means it is safe to make
/// the call again.
fn recover(k: &Kernel, w: &Work, c: &Call, summary: Option<&str>) -> Result<Option<Verdict>> {
    let tag = w.step.tag();
    k.db().read(|db| {
        if c.effect.leaves_chausar() {
            let receipts: Vec<_> = external::of_run(db, &w.run.id)?
                .into_iter()
                .filter(|r| r.step.as_deref() == Some(tag.as_str()) && r.updated_at >= w.since)
                .collect();
            if let Some(r) =
                receipts.iter().find(|r| matches!(r.state, ReceiptState::Uncertain | ReceiptState::Sending))
            {
                return Ok(Some(unclear(&r.id, &r.summary)));
            }
            if let Some(out) = receipts.iter().rev().find_map(|r| github_result(&w.run, &w.step, r)) {
                return Ok(Some(Verdict::out(out)));
            }
            // Asking again with the same key only returns what is already known. Without a key, the
            // receipt is the answer.
            if !c.keyed
                && let Some(r) = receipts.iter().rev().find(|r| r.state == ReceiptState::Confirmed)
            {
                return Ok(Some(Verdict::out(r.response.clone().unwrap_or(Value::Null))));
            }
            return Ok(None);
        }
        Ok((!c.keyed).then(|| check(summary.unwrap_or(&c.spec.title))))
    })
}

/// A checked GitHub receipt is the result of this one connector step. A yes
/// without a provider reply carries no invented issue number or comment ID.
/// Never borrow an answer from a different run or another pass with a shared key.
pub(super) fn github_result(run: &Run, step: &Step, r: &external::Receipt) -> Option<Value> {
    let call = step.input.as_ref()?;
    if r.state != ReceiptState::Confirmed
        || !step.kind.is_tool()
        || !matches!(
            r.tool.as_str(),
            "github.comment"
                | "github.create_issue"
                | "github.review"
                | "github.add_labels"
                | "github.remove_label"
        )
        || call["tool"] != r.tool
        || r.workspace_id.as_ref() != Some(&run.workspace_id)
        || r.run_id.as_ref() != Some(&run.id)
        || r.step.as_deref() != Some(&step.tag())
    {
        return None;
    }
    let mut input = call["input"].clone();
    if input["key"].as_str().is_none_or(|s| s.trim().is_empty()) {
        input["key"] = json!(format!("wf:{}:{}", run.id, step.tag()));
    }
    if r.key != format!("{}:{}", r.tool, input["key"].as_str()?) {
        return None;
    }
    let mut saved = r.request.clone();
    let fields = saved.as_object_mut()?;
    fields.remove("github");
    if !input["connection_id"].is_string() {
        fields.remove("connection_id");
    }
    if saved != input {
        return None;
    }
    let mut out = r.response.clone().unwrap_or_else(|| json!({"result": null}));
    out.as_object_mut()?.insert("receipt_id".into(), json!(r.id));
    Some(out)
}

/// A confirmed HTTP write with no response was checked by the owner. The receipt
/// can predate the current turn (an older worker may even have failed to decode
/// the absent response). A shared action key alone never identifies a pass.
pub(super) fn confirmed_without_reply(
    db: &Connection,
    run: &Run,
    step: &Step,
    receipt: Option<&str>,
) -> Result<bool> {
    let Some(input) = &step.input else { return Ok(false) };
    let call = if step.kind == Kind::Http {
        input
    } else if step.kind.is_tool() && input["tool"] == "workflows.http" {
        &input["input"]
    } else {
        return Ok(false);
    };
    let Ok(call) = serde_json::from_value::<crate::http::WebCall>(call.clone()) else {
        return Ok(false);
    };
    let tag = step.tag();
    let key = call
        .key
        .as_deref()
        .filter(|k| !k.trim().is_empty())
        .map_or_else(|| format!("http:wf:{}:{tag}", run.id), |k| format!("http:{k}"));
    let request: Option<Value> = db
        .prepare_cached(
            "SELECT request FROM receipts WHERE workspace_id=?1 AND run_id=?2 AND step=?3
         AND tool='workflows.http' AND key=?4 AND state='confirmed' AND response IS NULL
         AND (?5 IS NULL OR id=?5)",
        )?
        .query_row(chausar_kernel::rusqlite::params![run.workspace_id, run.id, tag, key, receipt], |row| {
            chausar_kernel::json_col(row, "request")
        })
        .optional()?;
    Ok(request.is_some_and(|v| v == call.receipt_request()))
}

fn unclear(receipt: &str, summary: &str) -> Verdict {
    Verdict::Wait(Wait::new(
        WaitKind::Receipt,
        format!("receipt:{receipt}"),
        format!("We can't tell whether this happened: {summary}. Check, then say so."),
    ))
}
/// Ask the owner whether it was done. Nothing else can know.
fn check(summary: &str) -> Verdict {
    Verdict::Wait(
        Wait::new(
            WaitKind::Check,
            "check",
            format!("Chausar stopped in the middle of this and can't tell whether it was done: {summary}."),
        )
        .data(json!({
            "details": "Look at what it should have changed, then choose.",
            "choices": [{"id": "done", "label": "It was done"}, {"id": "again", "label": "Do it again"}],
            "fields": [],
        })),
    )
}

/// The tool is not there. If it belongs to an app that is not connected, wait for the app.
async fn absent(k: &Kernel, w: &Work, name: &str, e: Error) -> Verdict {
    if e.code != Code::NotFound {
        return trouble(k.now(), w, true, e);
    }
    let area = name.split('.').next().unwrap_or_default();
    let house = k.ctx(Actor::system("workflows"), Some(&w.run.workspace_id));
    let known = match k.ops().get("connectors.list") {
        Some(_) => house.call("connectors.list", json!({})).await.unwrap_or_default(),
        None => Value::Null,
    };
    let card = known["connectors"].as_array().into_iter().flatten().find(|c| c["id"] == area).cloned();
    match card {
        Some(c) if c["connected"] != json!(true) => {
            let title = c["name"].as_str().unwrap_or(area).to_string();
            connection(w, area, &format!("{title} is not connected."))
        }
        _ => Verdict::Fail(
            Error::new(Code::NotFound, format!("There is no tool called \"{name}\" any more."))
                .recovery("Choose another tool for this step."),
        ),
    }
}
/// Wait until an app or a model provider is there again. Between quiet attempts the pause grows
/// from a minute to an hour, in case nobody tells us.
fn connection(w: &Work, key: &str, because: &str) -> Verdict {
    let knocks = w.resume("knocks").and_then(Value::as_u64).unwrap_or(0);
    let key = if key.contains(':') { key.to_string() } else { format!("connection:{key}") };
    Verdict::Wait(Wait::new(WaitKind::Connection, key, because).data(json!({"knocks": knocks})))
}

fn troubled(k: &Kernel, w: &Work, c: &Call, e: Error) -> Verdict {
    if e.code == Code::Uncertain {
        return k
            .db()
            .read(|db| Ok(uncertain_call(db, &w.run, &w.step, &e, &c.spec.title)))
            .unwrap_or_else(|_| check(&c.spec.title));
    }
    // Cut off in the middle of a change to our own data: it may have gone through.
    let repeatable = c.harmless || c.keyed || c.effect.leaves_chausar();
    trouble(k.now(), w, repeatable, e)
}

pub(super) fn uncertain_call(db: &Connection, run: &Run, step: &Step, e: &Error, title: &str) -> Verdict {
    let named = e.data.as_ref().and_then(|d| d["receipt_id"].as_str());
    let here = |r: &external::Receipt| r.workspace_id.as_deref() == Some(run.workspace_id.as_str());
    let receipt = named.and_then(|id| external::get(db, id).ok()).filter(here).or_else(|| {
        // A call that ran out of time does not name its receipt.
        let tag = step.tag();
        external::of_run(db, &run.id).ok()?.into_iter().filter(here).rfind(|r| {
            r.step.as_deref() == Some(tag.as_str())
                && matches!(r.state, ReceiptState::Uncertain | ReceiptState::Sending)
        })
    });
    match receipt {
        Some(r) => unclear(&r.id, &r.summary),
        None => check(title),
    }
}

/// Turn an error into waiting, another try, or failure.
fn trouble(now: Ms, w: &Work, repeatable: bool, e: Error) -> Verdict {
    let named = |key: &str| e.data.as_ref().and_then(|d| d[key].as_str()).map(str::to_string);
    match e.code {
        Code::ApprovalRequired => {
            if let Some(id) = named("approval_id") {
                return Verdict::Wait(Wait::new(WaitKind::Approval, format!("approval:{id}"), e.message));
            }
        }
        Code::AuthRequired | Code::Missing => {
            if let Some(c) = named("connector") {
                return connection(w, &c, &e.message);
            }
            if let Some(p) = named("provider").or_else(|| named("need").filter(|n| n == "provider")) {
                return connection(w, &format!("provider:{p}"), &e.message);
            }
        }
        _ => {}
    }
    // A routine that opted out of waiting must not start a fresh attempt
    // through the workflow's transient-error retry either.
    if crate::routines::limits::skips_limits(&w.run) && crate::routines::limits::temporary_limit(&e, now) {
        return Verdict::Fail(e);
    }
    let asked_for = w.node.retry.is_some();
    let tries = w.node.retry.map_or(3, |r| r.attempts.clamp(1, 10));
    let worth_it = e.code.is_transient() || (asked_for && matches!(e.code, Code::Internal | Code::Conflict));
    let safe = repeatable || e.code == Code::RateLimited;
    if !worth_it || !safe || w.step.attempt >= tries {
        return Verdict::Fail(e);
    }
    let first = w.node.retry.and_then(|r| r.delay_secs).unwrap_or(5).max(1);
    let pause =
        (Ms::from(first) * SECOND).saturating_mul(1 << w.step.attempt.saturating_sub(1).min(10)).min(HOUR);
    let told = e.data.as_ref().and_then(|d| d["retry_after"].as_i64()).unwrap_or(0).clamp(0, 86_400) * SECOND;
    let mut wait = Wait::new(WaitKind::Retry, "retry", format!("{} Trying again shortly.", e.message))
        .data(json!({"error": e, "tries": tries}));
    wait.until = Some(now + pause.max(told));
    Verdict::Wait(wait)
}

// ---- thinking -----------------------------------------------------------------------------------

/// Only model and agent nodes have an answer form. An ordinary tool step may
/// also call agents.ask, but its schema belongs to the caller.
pub(crate) fn form(db: &Connection, ws: &str, actor: &Actor) -> Result<Option<AnswerForm>> {
    let Actor::Workflow { run_id, step: Some(tag), .. } = actor else { return Ok(None) };
    let hash: Option<String> = db
        .query_row(
            "SELECT hash FROM workflow_runs WHERE id=? AND workspace_id=?",
            [run_id.as_str(), ws],
            |r| r.get(0),
        )
        .optional()?;
    let Some(hash) = hash else { return Ok(None) };
    let plan = store::plan(db, &hash)?;
    let id = tag.split_once('@').map_or(tag.as_str(), |(id, _)| id);
    let Some(node) = plan.find(id).map(|i| plan.node(i)) else { return Ok(None) };
    if !matches!(node.kind, Kind::Model | Kind::Agent) {
        return Ok(None);
    }
    let cfg: AgentConfig = node.config().map_err(|e| Error::internal(e.0))?;
    if cfg.answer.is_empty() {
        return Ok(None);
    }
    Ok(Some(AnswerForm {
        check: Box::new(move |v| answer(&cfg.answer, v).map(|_| ())),
        recovery: "Make the instructions clearer, or make that field optional.",
    }))
}

fn answer(fields: &[Field], data: &Value) -> std::result::Result<Value, String> {
    let empty = Map::new();
    shape::check_fields(fields, data.as_object().unwrap_or(&empty))
        .map(Value::Object)
        .map_err(|bad| bad.into_iter().map(|b| b.1).collect::<Vec<_>>().join(" "))
}

async fn think(k: &Kernel, w: &Work, input: &Value) -> Report {
    let cfg: AgentConfig = match w.node.config() {
        Ok(c) => c,
        Err(e) => {
            return Verdict::Fail(Error::invalid("This step's instructions cannot be read.").recovery(e.0))
                .into();
        }
    };
    if w.run.mode == Mode::Dry && w.node.kind == Kind::Agent {
        // An agent can act, so a trial does not let it. A plain model only thinks and runs for real.
        let mut output = json!({"text": "", "run_id": ""});
        if !cfg.answer.is_empty() {
            output["data"] = Shape::new(shape::fields_schema(&cfg.answer), true).sample();
        }
        let summary = format!("Would ask an agent: {}", brief(input["prompt"].as_str().unwrap_or_default()));
        return Report {
            verdict: Verdict::out(output),
            preview: Some(Preview {
                tool: "agents.ask".into(),
                title: w.node.label().into(),
                effect: Effect::Act,
                summary,
            }),
            cost: None,
        };
    }
    let id = match w.resume("agent_run").and_then(Value::as_str) {
        Some(id) => id.to_string(),
        None => {
            let request = ask_input(&w.run, &w.step, &w.node, &cfg, input);
            if !w.fresh {
                match k.db().read(|db| super::agent_approval::find(db, &w.run, &w.step, &request)) {
                    Ok(Some(a)) => {
                        return Verdict::Wait(Wait::new(
                            WaitKind::Approval,
                            format!("approval:{}", a.id),
                            a.summary,
                        ))
                        .into();
                    }
                    Ok(None) => {}
                    Err(e) => return Verdict::Fail(e).into(),
                }
            }
            match ask(k, w, request).await {
                Ok(id) => id,
                Err(e) => return trouble(k.now(), w, true, e).into(),
            }
        }
    };
    let prior = agent_review::accounted(w.step.resume.as_ref());
    let house = k.ctx(Actor::system("workflows"), Some(&w.run.workspace_id));
    let run = match house.call("runs.get", json!({"id": id})).await {
        Ok(r) => r,
        Err(e) => {
            return Verdict::AgentReview {
                run_id: id,
                cost: prior.unwrap_or_default(),
                error: Error::new(Code::Uncertain, "The agent's result could not be checked.")
                    .detail(e.to_string()),
            }
            .into();
        }
    };
    let state = run["state"].as_str().unwrap_or_default();
    if !settled(state) {
        return waiting(&id, prior).into();
    }
    let total = run.pointer("/used/cost_micros").and_then(Value::as_i64).unwrap_or_default();
    let cost = Some(total.saturating_sub(prior.unwrap_or_default()));
    let report = |verdict| Report { verdict, preview: None, cost };
    if state != "done" {
        let error = ended(&run);
        return if error.code == Code::Uncertain || prior.is_some() {
            report(Verdict::AgentReview { run_id: id, cost: total, error })
        } else {
            report(trouble(k.now(), w, true, error))
        };
    }
    let mut output = json!({"text": run["result"].as_str().unwrap_or_default(), "run_id": id});
    if let Some(routine) = &w.run.routine_id
        && w.node.id == "work"
        && run["actor"]["kind"] == "workflow"
        && run["actor"]["workflow_id"] == *routine
        && run["actor"]["run_id"] == w.run.id
        && run["actor"]["step"] == w.node.id
    {
        match run["data"]["routine_outcome"].as_str() {
            Some("quiet") => {
                output["nothing_new"] = json!(true);
                return report(Verdict::out(output));
            }
            Some("failed") if w.node.kind == Kind::Agent => {
                if let Some(reason) = run["data"]["reason"].as_str() {
                    return report(Verdict::Fail(Error::conflict(reason).data(json!({
                        "agent_run_id": id,
                        "agent_id": run["agent_id"],
                    }))));
                }
            }
            _ => {}
        }
    }
    if !cfg.answer.is_empty() {
        // The agent has already had its chance to correct the answer. Check
        // and normalize it here too, but never start another agent run for it.
        match answer(&cfg.answer, &run["data"]) {
            Ok(v) => output["data"] = v,
            Err(problems) => {
                return report(Verdict::Fail(
                    Error::conflict(format!("The answer did not fit the form. {problems}"))
                        .recovery("Make the instructions clearer, or make that field optional."),
                ));
            }
        }
    }
    report(Verdict::out(output))
}
fn waiting(id: &str, prior: Option<i64>) -> Verdict {
    Verdict::Wait(
        Wait::new(WaitKind::Agent, format!("agent_run:{id}"), "An agent is working on it.")
            .data(prior.map_or_else(|| json!({"agent_run": id}), |cost| agent_review::link(id, cost))),
    )
}
pub(super) fn ask_input(run: &Run, step: &Step, node: &Node, cfg: &AgentConfig, input: &Value) -> Value {
    let mut i = Map::new();
    i.insert("prompt".into(), json!(input["prompt"].as_str().unwrap_or_default()));
    for key in ["context", "agent_id", "conversation_id", "budget_micros"] {
        if !input[key].is_null() {
            i.insert(key.into(), input[key].clone());
        }
    }
    // So that what is asked about a person goes when they are forgotten. A conversation of its own.
    if let Some(a) = about(run).filter(|_| input["conversation_id"].is_null()) {
        i.insert("about".into(), a);
    }
    // Keep the selection visible in an approval and in the keyed request.
    // The check-in resolver rechecks the reviewed version when the turn starts.
    if node.kind == Kind::Agent
        && let Some(pick) = &cfg.step_ai
    {
        i.insert("choice".into(), json!(pick));
    }
    if !cfg.answer.is_empty() {
        i.insert("output_schema".into(), shape::fields_schema(&cfg.answer));
    }
    // A model only thinks. An agent has its own tools, which must be said: left out means none.
    let tools = if node.kind == Kind::Model || input["tools"].is_array() { json!([]) } else { json!(["*"]) };
    i.insert("tools".into(), tools);
    i.insert("title".into(), json!(format!("{}: {}", run.title, node.label())));
    i.insert("background".into(), json!(true));
    // The turn makes a second go after a failure a new piece of work; a crash keeps it the same.
    // Keep the original first-attempt key for steps already in progress.
    i.insert("key".into(), json!(format!("wf:{}:{}:{}:0", run.id, step.tag(), step.turn)));
    Value::Object(i)
}
async fn ask(k: &Kernel, w: &Work, request: Value) -> Result<String> {
    let id = w.step.id.clone();
    let turn = w.step.turn;
    // agents.ask also accepts names. If the agent was archived after dispatch,
    // never let another agent whose name matches that ID inherit the mail.
    let target = (w.run.cause.source == store::Source::Message
        && w.run.cause.key.as_deref().is_some_and(|key| key.starts_with("mail:"))
        && w.node.kind == Kind::Agent)
        .then(|| {
            let agent = request["agent_id"].as_str().unwrap_or_default().to_owned();
            (k.ext::<chausar_server::RoutineScriptAgent>(), w.run.workspace_id.clone(), agent)
        });
    let ctx = w.context(k).with_write_check(move |db| {
        let step = store::step(db, &id)?;
        if step.turn != turn || step.state != StepState::Running {
            return Err(Error::new(Code::Cancelled, "Stopped."));
        }
        if let Some((resolver, ws, expected)) = &target {
            let Some(resolve) = resolver else {
                return Err(Error::internal("missing agent resolver for mail"));
            };
            if expected.is_empty() || (resolve.0)(db, ws, Some(expected))? != *expected {
                return Err(Error::invalid("The agent chosen here is no longer there.")
                    .recovery("Choose another agent."));
            }
        }
        Ok(())
    });
    let out = ctx.call("agents.ask", request).await?;
    out["run_id"].as_str().map(str::to_string).ok_or_else(|| Error::internal("agents.ask gave no run"))
}
/// The one record a run is about, when a record or a message from a person started it.
pub(crate) fn about(run: &Run) -> Option<Value> {
    let text = |v: &Value| v.as_str().filter(|s| !s.is_empty()).map(str::to_string);
    let (kind, id) = match run.cause.source {
        store::Source::Object => (text(&run.input["object"]["type"])?, text(&run.input["object"]["id"])?),
        store::Source::Message => ("person".to_string(), text(&run.input["person_id"])?),
        _ => return None,
    };
    Some(json!({"type": kind, "id": id}))
}
/// Why an agent's run came to nothing.
pub(crate) fn ended(run: &Value) -> Error {
    let told: Option<Error> = run.get("error").and_then(|e| serde_json::from_value(e.clone()).ok());
    told.unwrap_or_else(|| {
        let state = run["state"].as_str().unwrap_or_default();
        let code = if state == "over_budget" { Code::BudgetExceeded } else { Code::Conflict };
        let m = run["stuck"].as_str().unwrap_or(match state {
            "over_budget" => "The agent reached its limit before it finished.",
            "stopped" => "The agent was stopped.",
            _ => "The agent could not finish this.",
        });
        Error::new(code, m).recovery("Open the agent's work to see how far it got, then continue the run.")
    })
}
/// Whether an agent's run will not move by itself any more.
pub(crate) fn settled(state: &str) -> bool {
    matches!(state, "done" | "failed" | "stopped" | "blocked" | "over_budget")
}
pub async fn agent_settled(k: &Kernel, ws: &str, id: &str) -> bool {
    let house = k.ctx(Actor::system("workflows"), Some(ws));
    house.call("runs.get", json!({"id": id})).await.is_ok_and(|r| r["state"].as_str().is_some_and(settled))
}
pub fn brief(text: &str) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match line.char_indices().nth(140) {
        Some((i, _)) => format!("{}…", &line[..i]),
        None => line,
    }
}

/// How long a step waiting for a connection sleeps before it quietly tries again.
pub fn knock_after(knocks: u64) -> Ms {
    (MINUTE * 4_i64.pow(knocks.min(3) as u32)).min(HOUR)
}
