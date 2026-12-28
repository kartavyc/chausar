//! Moving a run forward. Every method works inside one transaction: a result and everything that
//! follows from it are saved together, so a crash leaves either the step undone or its successors
//! already lined up, never something in between.

use super::store::{self, NewStep, Progress, Run, RunError, Step, Wait, WaitKind};
use super::{agent_approval, agent_review, data, perform};
use crate::compare;
use crate::def::*;
use crate::graph::{Next, Plan, Seen};
use crate::machines::{RunEvent, RunMachine, RunState, StepEvent, StepMachine, StepState};
use chausar_kernel::approval::{self, ApprovalState};
use chausar_kernel::event::NewEvent;
use chausar_kernel::external::{self, ReceiptState};
use chausar_kernel::rusqlite::{OptionalExtension, params};
use chausar_kernel::{Code, Error, MINUTE, Ms, NewJob, Result, Tx};
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

mod decide;
mod ending;
mod rounds;
mod settle;

/// Steps decided in one transaction before letting others write.
const BUDGET: u32 = 100;
const MAX_OUTPUT: usize = 4 * 1024 * 1024;
/// How a step ends, for now or for good.
pub enum Verdict {
    Done {
        output: Value,
        ports: Vec<String>,
    },
    Wait(Wait),
    Fail(Error),
    AgentReview {
        run_id: String,
        cost: i64,
        error: Error,
    },
    /// Start or go on with the rounds of a loop.
    Rounds,
}
impl Verdict {
    pub fn out(output: Value) -> Verdict {
        Verdict::Done { output, ports: vec![OUT.into()] }
    }
}
/// What a waiting step hears.
pub enum Signal {
    /// Its time is up.
    Timer,
    Event(Value),
    Answer(Answer),
    /// Whatever it waited for may have changed; look again.
    Look,
    Child(Result<Value, Error>),
}
#[derive(Debug, Clone)]
pub struct Answer {
    pub choice: Option<String>,
    pub values: Map<String, Value>,
    pub note: Option<String>,
    pub by: String,
}

/// Steps that need nothing but the database are decided in place; the others get a job.
pub fn inline(kind: Kind) -> bool {
    use Kind::*;
    matches!(kind, Trigger | Condition | Switch | Each | Wait | Human | Transform | Workflow | End)
}

pub struct Flow<'a, 't> {
    pub tx: &'a Tx<'t>,
    pub run: Run,
    pub plan: Arc<Plan>,
    only: Option<HashSet<usize>>,
    /// Loops whose rounds are being started right now, higher up the call stack.
    starting: HashSet<String>,
}

impl<'a, 't> Flow<'a, 't> {
    pub fn open(tx: &'a Tx<'t>, run_id: &str) -> Result<Flow<'a, 't>> {
        let run = store::run(tx, run_id)?;
        let plan = store::plan(tx, &run.hash)?;
        let only = run.options.until_node.as_ref().and_then(|id| plan.find(id)).map(|i| {
            let mut keep = plan.before(i);
            keep.insert(i);
            // Loops that finish before it need their insides too.
            let around = plan.around(i);
            let whole: Vec<usize> = keep.iter().copied().filter(|l| !around.contains(l)).collect();
            for l in whole {
                keep.extend(plan.body(l));
            }
            if plan.node(i).kind == Kind::Each {
                keep.extend(plan.body(i));
            }
            keep
        });
        Ok(Flow { tx, run, plan, only, starting: HashSet::new() })
    }
    fn active(&self) -> bool {
        matches!(self.run.state, RunState::Running | RunState::Waiting)
    }
    fn advance_run(&mut self, e: RunEvent, why: Option<&str>) -> Result<()> {
        self.run.state = self.tx.advance::<RunMachine>(&self.run.id, e, why)?;
        Ok(())
    }
    fn advance_step(&self, s: &mut Step, e: StepEvent, why: Option<&str>) -> Result<()> {
        s.state = self.tx.advance::<StepMachine>(&s.id, e, why)?;
        Ok(())
    }
    fn node(&self, id: &str) -> Result<usize> {
        self.plan.find(id).ok_or_else(|| Error::internal(format!("step {id} is not in this version")))
    }

    // ---- starting -------------------------------------------------------------------------

    /// Restore completed results and the deadlines of verified unfinished waits.
    pub(super) fn keep_results(&self, kept: &[Step]) -> Result<()> {
        for old in kept {
            let mut step = self.place(self.node(&old.node_id)?, &old.iter)?;
            if old.state == StepState::Skipped {
                self.close(&mut step, StepEvent::Skip, None)?;
            } else if old.state == StepState::Stopped {
                step.resume.clone_from(&old.resume);
                store::put_step(self.tx, &step)?;
            } else {
                if old.kind == Kind::Each {
                    self.keep_rounds(&mut step, old)?;
                }
                step.output.clone_from(&old.output);
                step.ports.clone_from(&old.ports);
                step.pinned = true;
                // A pass with several completed endings still uses their original finish order.
                step.started_at = old.started_at;
                step.finished_at = old.finished_at;
                store::put_step(self.tx, &step)?;
                self.advance_step(&mut step, StepEvent::Finish, None)?;
            }
        }
        Ok(())
    }

    /// Queued to running: the start is marked done and whatever follows it is lined up.
    pub fn begin(&mut self) -> Result<()> {
        self.advance_run(RunEvent::Start, None)?;
        self.tx
            .execute("UPDATE workflow_runs SET started_at=? WHERE id=?", params![self.tx.now, self.run.id])?;
        self.run.started_at = Some(self.tx.now);
        if let Some(m) = self.plan.def.settings.timeout_minutes.filter(|m| *m > 0) {
            self.tx.enqueue(
                NewJob::new(&self.run.workspace_id, "workflows.expire", json!({"id": self.run.id}))
                    .at(self.tx.now + Ms::from(m) * MINUTE),
            )?;
        }
        let triggers: Vec<usize> = self.plan.triggers().collect();
        let chosen =
            self.run.trigger_node.as_deref().and_then(|id| self.plan.find(id)).or(triggers.first().copied());
        for t in triggers {
            let mut s = self.place(t, "")?;
            if Some(t) == chosen && !self.plan.node(t).paused {
                s.output = Some(self.run.input.clone());
                s.ports = vec![OUT.into()];
                self.close(&mut s, StepEvent::Finish, None)?;
            } else {
                self.close(&mut s, StepEvent::Skip, None)?;
            }
        }
        if let Some(from) = self.run.options.from_node.clone() {
            self.prefill(&from, chosen)?;
        }
        self.moved("")?;
        if self.run.options.retry_of.is_some() {
            self.resume_kept_passes()?;
        }
        self.pump()
    }
    /// Where a run that starts in the middle really starts: a step inside a loop needs its loop.
    pub fn entry(plan: &Plan, node: usize) -> usize {
        plan.around(node).first().copied().unwrap_or(node)
    }
    /// Copy what came before `from` out of the earlier run or the pins.
    fn prefill(&mut self, from: &str, trigger: Option<usize>) -> Result<()> {
        let from = Self::entry(&self.plan, self.node(from)?);
        let blocked = self.plan.paused_paths(trigger);
        let skip = blocked.contains(&from) || trigger.is_some_and(|i| self.plan.node(i).paused);
        let mut fresh = self.plan.after(from);
        fresh.insert(from);
        let mut old: HashMap<String, Step> = HashMap::new();
        if let Some(r) = &self.run.options.from_run {
            old = store::steps(self.tx, r)?
                .into_iter()
                .filter(|s| s.iter.is_empty())
                .map(|s| (s.node_id.clone(), s))
                .collect();
        }
        for i in self.plan.members(None).collect::<Vec<_>>() {
            let id = self.plan.node(i).id.clone();
            if (!skip && fresh.contains(&i)) || self.plan.node(i).kind == Kind::Trigger {
                continue;
            }
            let mut s = self.place(i, "")?;
            if skip || blocked.contains(&i) {
                self.close(&mut s, StepEvent::Skip, None)?;
                continue;
            }
            let pinned = self.run.options.pins.get(&id).cloned();
            let (output, ports) = match (pinned, old.get(&id)) {
                (Some(v), _) => {
                    let p = self.ports_for(i, &v);
                    (Some(v), p)
                }
                (None, Some(o)) if !o.ports.is_empty() => (o.output.clone(), o.ports.clone()),
                _ => (None, vec![]),
            };
            if ports.is_empty() {
                self.close(&mut s, StepEvent::Skip, None)?;
            } else {
                (s.output, s.ports, s.pinned) = (output, ports, true);
                self.close(&mut s, StepEvent::Finish, None)?;
            }
        }
        if !skip {
            let mut s = self.place(from, "")?;
            self.line_up(&mut s)?;
        }
        Ok(())
    }
    /// The way out that goes with a given result.
    fn ports_for(&self, i: usize, output: &Value) -> Vec<String> {
        let text = |k: &str| output.get(k).and_then(Value::as_str).map(String::from);
        match self.plan.node(i).kind {
            Kind::Condition => {
                vec![if output.get("result") == Some(&json!(true)) { "yes" } else { "no" }.into()]
            }
            Kind::Switch => vec![text("path").unwrap_or_else(|| "other".into())],
            Kind::Each => vec!["done".into(), OUT.into()],
            Kind::Human => text("choice").into_iter().chain([OUT.to_string()]).collect(),
            _ => vec![OUT.into()],
        }
    }

    // ---- lining up ------------------------------------------------------------------------

    fn place(&self, i: usize, iter: &str) -> Result<Step> {
        let n = self.plan.node(i);
        store::add_step(
            self.tx,
            &self.run,
            NewStep { node_id: &n.id, iter, kind: n.kind, inline: inline(n.kind) },
        )
    }
    /// Give a ready step its job, unless `pump` will decide it in place.
    fn line_up(&self, s: &mut Step) -> Result<()> {
        if !inline(s.kind) {
            let job = NewJob::new(
                &self.run.workspace_id,
                "workflows.step",
                json!({"step_id": s.id, "turn": s.turn}),
            );
            s.job_id = Some(self.tx.enqueue(job.attempts(10))?);
        }
        store::put_step(self.tx, s)
    }
    /// Save a step that is over and free what it held.
    fn close(&self, s: &mut Step, e: StepEvent, why: Option<&str>) -> Result<()> {
        s.wait = None;
        if e != StepEvent::Fail || !agent_review::linked(s) {
            s.resume = None;
        }
        s.finished_at = Some(self.tx.now);
        s.started_at = s.started_at.or(Some(self.tx.now));
        store::put_step(self.tx, s)?;
        self.advance_step(s, e, why)
    }
    /// The loop a round belongs to: `a:1/b:0` is round 0 of `b`.
    fn scope_of(&self, iter: &str) -> Result<Option<usize>> {
        match iter.rsplit('/').next() {
            None | Some("") => Ok(None),
            Some(last) => Ok(Some(self.node(last.split(':').next().unwrap_or(last))?)),
        }
    }
    fn seen(&self, iter: &str) -> Result<HashMap<usize, Seen>> {
        let mut q = self
            .tx
            .prepare_cached("SELECT node_id, state, ports FROM workflow_steps WHERE run_id=? AND iter=?")?;
        let rows = q.query_map([&self.run.id, iter], |r| {
            Ok((
                r.get::<_, String>(0)?,
                chausar_kernel::enum_col::<StepState>(r, "state")?,
                chausar_kernel::json_col::<Vec<String>>(r, "ports")?,
            ))
        })?;
        let mut out = HashMap::new();
        for row in rows {
            let (id, state, ports) = row?;
            let seen = match state {
                StepState::Done => Seen::Left(ports),
                StepState::Failed if !ports.is_empty() => Seen::Left(ports),
                StepState::Skipped => Seen::Dead,
                _ => Seen::Open,
            };
            out.insert(self.node(&id)?, seen);
        }
        Ok(out)
    }
    /// Something in this round settled: line up what that allows, and close the round if that was
    /// the last of it.
    fn moved(&mut self, iter: &str) -> Result<()> {
        if !self.active() {
            return Ok(());
        }
        let scope = self.scope_of(iter)?;
        let mut seen = self.seen(iter)?;
        loop {
            let next = self.plan.next(scope, &seen, self.only.as_ref());
            if next.is_empty() {
                break;
            }
            for n in next {
                let (Next::Run(i) | Next::Skip(i)) = n;
                let mut s = self.place(i, iter)?;
                let pin = self.run.options.pins.get(&s.node_id).cloned();
                let now = match (n, pin) {
                    (Next::Skip(_), _) => {
                        self.close(&mut s, StepEvent::Skip, None)?;
                        Seen::Dead
                    }
                    (_, Some(v)) => {
                        (s.ports, s.output, s.pinned) = (self.ports_for(i, &v), Some(v), true);
                        self.close(&mut s, StepEvent::Finish, Some("given result"))?;
                        Seen::Left(s.ports)
                    }
                    _ => {
                        self.line_up(&mut s)?;
                        Seen::Open
                    }
                };
                seen.insert(i, now);
            }
        }
        if self.plan.finished(scope, &seen, self.only.as_ref()) {
            match scope {
                None => self.finish()?,
                Some(_) => self.round_over(iter, None)?,
            }
        }
        Ok(())
    }
    /// Decide every step that needs only the database, then say whether the run is busy or waiting.
    pub fn pump(&mut self) -> Result<()> {
        for left in (0..BUDGET).rev() {
            if !self.active() {
                return Ok(());
            }
            let next = self
                .tx
                .prepare_cached("SELECT * FROM workflow_steps WHERE run_id=? AND state='ready' AND inline=1 ORDER BY rowid LIMIT 1")?
                .query_row([&self.run.id], store::load_step)
                .optional()?;
            let Some(mut s) = next else { break };
            s.attempt += 1;
            s.started_at = s.started_at.or(Some(self.tx.now));
            let v = self.decide(&mut s).unwrap_or_else(Verdict::Fail);
            self.settle(s, v)?;
            if left == 0 {
                self.tx.enqueue(
                    NewJob::new(&self.run.workspace_id, "workflows.advance", json!({"id": self.run.id}))
                        .attempts(10),
                )?;
            }
        }
        self.rest()
    }
    fn rest(&mut self) -> Result<()> {
        if !self.active() {
            return Ok(());
        }
        let (busy, waiting): (i64, i64) = self.tx.prepare_cached(
            "SELECT coalesce(sum(state IN ('ready','running')),0), coalesce(sum(state='waiting' AND wait_kind<>'loop'),0) FROM workflow_steps WHERE run_id=? AND state IN ('ready','running','waiting')",
        )?.query_row([&self.run.id], |r| Ok((r.get(0)?, r.get(1)?)))?;
        match (busy > 0, waiting > 0, self.run.state) {
            (true, _, RunState::Waiting) => self.advance_run(RunEvent::Resume, None),
            (false, true, RunState::Running) => self.advance_run(RunEvent::Rest, None),
            (false, false, _) => {
                // Cannot happen while the rule in `graph` holds; better a clear stop than a run that hangs.
                self.fail_run(
                    None,
                    "",
                    Error::internal(format!(
                        "run {} has nothing left to do but is not finished",
                        self.run.id
                    )),
                )
            }
            _ => Ok(()),
        }
    }
}
