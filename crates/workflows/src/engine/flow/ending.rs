//! A step or a run that fails, is cancelled, expires or is tried again; and a run that ends.

use super::*;

impl Flow<'_, '_> {
    // ---- failing --------------------------------------------------------------------------

    pub(super) fn failed(&mut self, mut s: Step, e: Error) -> Result<()> {
        let i = self.node(&s.node_id)?;
        tracing::debug!(run = %self.run.id, step = %s.tag(), error = ?e, "step failed");
        let review = agent_review::linked(&s) || (s.kind == Kind::Workflow && e.code == Code::Uncertain);
        s.ports = match (review, self.plan.node(i).on_error()) {
            (true, _) | (_, OnError::Stop) => vec![],
            (_, OnError::Branch) => vec!["error".into()],
            (_, OnError::Continue) => match s.kind {
                Kind::Condition => vec!["no".into()],
                Kind::Switch => vec!["other".into()],
                Kind::Each => vec!["done".into(), OUT.into()],
                _ => vec![OUT.into()],
            },
        };
        s.output = (!s.ports.is_empty()).then(|| json!({"error": {"code": e.code, "message": e.message}}));
        let why = e.message.clone();
        s.error = Some(e.clone());
        self.close(&mut s, StepEvent::Fail, Some(&why))?;
        if !s.ports.is_empty() {
            return self.moved(&s.iter);
        }
        if !self.active() {
            return Ok(());
        }
        if review {
            return self.fail_run(Some(&s.node_id), &s.iter, e);
        }
        // The innermost loop that tolerates failures gives up on this round only.
        let mut round = s.iter.as_str();
        while !round.is_empty() {
            let each = self.scope_of(round)?.map(|l| self.plan.node(l).config::<EachConfig>());
            if let Some(Ok(c)) = each
                && c.on_item_error == Some(OnItemError::Continue)
            {
                let round = round.to_string();
                for x in store::open_steps(self.tx, &self.run.id, &round)? {
                    self.drop_step(x, StepEvent::Skip)?;
                }
                return self.round_over(&round, Some(e));
            }
            round = round.rsplit_once('/').map_or("", |r| r.0);
        }
        self.fail_run(Some(&s.node_id), &s.iter, e)
    }
    /// Let go of a step that will not go on: stop its job, take back its question, stop its children.
    pub(super) fn drop_step(&mut self, mut s: Step, how: StepEvent) -> Result<()> {
        if let (StepState::Ready | StepState::Running, Some(j)) = (s.state, &s.job_id) {
            // Already finished jobs refuse; that is fine.
            let _ = self.tx.cancel_job(j, "the step is no longer needed");
        }
        if self.run.state == RunState::Cancelled && matches!(s.kind, Kind::Agent | Kind::Model) {
            if let Some(id) = s.resume.as_ref().and_then(|v| v["agent_run"].as_str()) {
                agent_approval::stop_agent(self.tx, &self.run.workspace_id, id)?;
            } else if s.state == StepState::Running
                && let Some(input) = &s.input
            {
                let node = self.plan.node(self.node(&s.node_id)?);
                if let Ok(cfg) = node.config::<AgentConfig>() {
                    let request = perform::ask_input(&self.run, &s, node, &cfg, input);
                    if let Some(a) = agent_approval::find(self.tx, &self.run, &s, &request)? {
                        agent_approval::stop(self.tx, &a)?;
                    }
                }
            }
        }
        if self.run.state == RunState::Cancelled
            && s.state == StepState::Running
            && (s.kind.is_tool() || s.kind == Kind::Http)
        {
            agent_approval::withdraw_call(self.tx, &self.run, &s, None)?;
        }
        if let Some(w) = &s.wait {
            let id = w.key.split_once(':').map_or("", |k| k.1);
            match w.kind {
                WaitKind::Approval => {
                    let a = approval::get(self.tx, id)?;
                    if a.state == ApprovalState::Pending
                        || self.run.state == RunState::Cancelled
                            && a.tool == "agents.ask"
                            && matches!(s.kind, Kind::Agent | Kind::Model)
                    {
                        agent_approval::stop(self.tx, &a)?;
                    }
                }
                WaitKind::Agent => {
                    agent_approval::stop_agent(self.tx, &self.run.workspace_id, id)?;
                }
                WaitKind::Workflow => {
                    Flow::open(self.tx, id)?.cancel("The workflow that started it stopped.")?
                }
                WaitKind::Person | WaitKind::Check => {
                    self.tx.emit(NewEvent::new(
                        &self.run.workspace_id,
                        "questions",
                        "withdrawn",
                        &s.id,
                        json!({"run_id": self.run.id}),
                    ))?;
                }
                _ => {}
            }
        }
        // Keep the wait on a step that may continue later, so its deadline is not reset.
        let wait = s.wait.take().filter(|_| how == StepEvent::Stop);
        s.turn += 1;
        if how != StepEvent::Stop || !s.resume.as_ref().is_some_and(|r| r["agent_run"].is_string()) {
            s.resume = wait.and_then(|w| Some(json!({"until": w.until?})));
        }
        if how != StepEvent::Stop {
            s.finished_at = Some(self.tx.now);
        }
        store::put_step(self.tx, &s)?;
        self.advance_step(&mut s, how, None)
    }
    pub(super) fn fail_run(&mut self, node: Option<&str>, iter: &str, e: Error) -> Result<()> {
        for s in store::open_steps(self.tx, &self.run.id, "")? {
            // What is already under way finishes and is recorded, so continuing does not repeat it.
            let under_way = s.state == StepState::Running
                || s.wait.as_ref().is_some_and(|w| {
                    matches!(
                        w.kind,
                        WaitKind::Loop | WaitKind::Agent | WaitKind::Workflow | WaitKind::Receipt
                    )
                });
            let approved = if let Some(id) = s.wait.as_ref().and_then(|w| w.key.strip_prefix("approval:")) {
                matches!(
                    approval::get(self.tx, id)?.state,
                    ApprovalState::Approved | ApprovalState::Done | ApprovalState::Failed
                )
            } else {
                false
            };
            if !under_way && !approved {
                self.drop_step(s, StepEvent::Stop)?;
            }
        }
        let why = e.message.clone();
        let err = RunError { node_id: node.map(String::from), iter: iter.into(), error: e };
        self.tx.execute(
            "UPDATE workflow_runs SET error=?, finished_at=? WHERE id=?",
            params![serde_json::to_string(&err)?, self.tx.now, self.run.id],
        )?;
        self.run.error = Some(err);
        self.advance_run(RunEvent::Fail, Some(&why))?;
        crate::engine::start::ended(self.tx, &self.run.id)
    }
    /// Give up on the whole run because it took too long.
    pub fn expire(&mut self) -> Result<()> {
        if !self.active() {
            return Ok(());
        }
        let m = self.plan.def.settings.timeout_minutes.unwrap_or_default();
        self.fail_run(
            None,
            "",
            Error::new(Code::Timeout, format!("The run took longer than {m} minutes and was stopped."))
                .recovery("Raise the limit in the workflow's settings, then continue the run."),
        )
    }
    pub fn cancel(&mut self, reason: &str) -> Result<()> {
        if matches!(self.run.state, RunState::Done | RunState::Cancelled) {
            return Ok(());
        }
        self.advance_run(RunEvent::Cancel, Some(reason))?;
        for s in store::open_steps(self.tx, &self.run.id, "")? {
            self.drop_step(s, StepEvent::Stop)?;
        }
        self.tx.execute(
            "UPDATE workflow_runs SET finished_at=? WHERE id=?",
            params![self.tx.now, self.run.id],
        )?;
        crate::engine::start::ended(self.tx, &self.run.id)
    }
    /// Continue a failed run: everything finished stays, everything else is put back to work.
    pub fn retry(&mut self) -> Result<()> {
        // Otherwise a later "did not happen" answer could dispatch the stopped
        // branch without a fresh decision to continue the failed run.
        if store::receipt_pending(self.tx, &self.run)? {
            return Err(Error::conflict("Work from the earlier run still needs to settle."));
        }
        if let agent_review::Review::Pending(pending) = agent_review::status(self.tx, &self.run)? {
            return Err(pending.error());
        }
        self.advance_run(RunEvent::Retry, None)?;
        self.tx
            .execute("UPDATE workflow_runs SET error=NULL, finished_at=NULL WHERE id=?", [&self.run.id])?;
        self.run.error = None;
        let all = store::steps(self.tx, &self.run.id)?;
        let mut rounds: Vec<String> = all.iter().map(|s| s.iter.clone()).collect();
        for mut s in all {
            if s.state == StepState::Stopped || (s.state == StepState::Failed && s.ports.is_empty()) {
                if agent_review::requires_review(&s)
                    && !agent_review::linked(&s)
                    && let Some(id) = agent_review::target(self.tx, &self.run.workspace_id, &s)?
                {
                    s.resume = Some(agent_review::link(&id, s.cost_micros.unwrap_or_default()));
                }
                s.turn += 1;
                (s.attempt, s.error, s.output, s.finished_at) = (0, None, None, None);
                store::put_step(self.tx, &s)?;
                self.advance_step(&mut s, StepEvent::Retry, None)?;
                self.line_up(&mut s)?;
            }
        }
        // Results that came in after the run had failed were only recorded. Follow them up now,
        // innermost rounds first.
        rounds.sort_by_key(|r| std::cmp::Reverse(r.matches(':').count()));
        rounds.dedup();
        let mut done = HashSet::new();
        for r in rounds {
            if done.insert(r.clone()) {
                self.moved(&r)?;
            }
        }
        self.pump()
    }

    // ---- finishing ------------------------------------------------------------------------

    /// What a round, or the whole run, hands on: the result of its last step, or of all of them by
    /// name when there are several.
    pub(super) fn result(&self, iter: &str, scope: Option<usize>) -> Result<Value> {
        let leaves: Vec<String> = match &self.only {
            // A trial that stops early hands on the step it stopped at.
            Some(_) if scope.is_none() => self.run.options.until_node.iter().cloned().collect(),
            _ => self.plan.leaves(scope).into_iter().map(|i| self.plan.node(i).id.clone()).collect(),
        };
        let mut q = self.tx.prepare_cached("SELECT * FROM workflow_steps WHERE run_id=? AND iter=? AND ports<>'[]' ORDER BY finished_at, rowid")?;
        let left: Vec<Step> = q
            .query_map([&self.run.id, iter], store::load_step)?
            .collect::<chausar_kernel::rusqlite::Result<_>>()?;
        if let Some(end) = left.iter().rev().find(|s| s.kind == Kind::End) {
            return Ok(end.output.clone().unwrap_or(Value::Null));
        }
        let mut found: Vec<(&String, Value)> = left
            .iter()
            .filter(|s| leaves.contains(&s.node_id) && s.kind != Kind::Trigger)
            .map(|s| (&s.node_id, s.output.clone().unwrap_or(Value::Null)))
            .collect();
        Ok(match found.len() {
            0 => Value::Null,
            1 => found.remove(0).1,
            _ => Value::Object(found.into_iter().map(|(k, v)| (k.clone(), v)).collect()),
        })
    }
    pub(super) fn finish(&mut self) -> Result<()> {
        let output = self.result("", None)?;
        self.tx.execute(
            "UPDATE workflow_runs SET output=?, finished_at=? WHERE id=?",
            params![output.to_string(), self.tx.now, self.run.id],
        )?;
        self.run.output = Some(output);
        self.advance_run(RunEvent::Finish, None)?;
        crate::engine::start::ended(self.tx, &self.run.id)
    }
}
