//! Steps that end, wait, hear back or are answered.

use super::*;

impl Flow<'_, '_> {
    // ---- settling -------------------------------------------------------------------------

    /// Record how a step ended and what follows. The step must be ready, running or waiting.
    pub fn settle(&mut self, mut s: Step, v: Verdict) -> Result<()> {
        match v {
            Verdict::Done { output, ports } => {
                if output.to_string().len() > MAX_OUTPUT {
                    let e = Error::invalid("The result of this step is too big to pass on.")
                        .recovery("Ask for less, or save it as a file and pass the file on.");
                    return self.failed(s, e);
                }
                (s.output, s.ports, s.error) = (Some(output), ports, None);
                self.close(&mut s, StepEvent::Finish, None)?;
                self.moved(&s.iter)
            }
            Verdict::Fail(e) => self.failed(s, e),
            Verdict::AgentReview { run_id, cost, error } => {
                s.resume = Some(agent_review::link(&run_id, cost));
                self.failed(s, error)
            }
            Verdict::Wait(w) => self.wait(s, w),
            Verdict::Rounds => {
                let w = Wait::new(WaitKind::Loop, format!("loop:{}", s.id), "Working through the list.");
                self.wait(s.clone(), w)?;
                self.rounds(&s.id)
            }
        }
    }
    pub(super) fn wait(&mut self, mut s: Step, w: Wait) -> Result<()> {
        s.turn += 1;
        let payload = json!({"step_id": s.id, "turn": s.turn});
        let ws = &self.run.workspace_id;
        match (w.kind, w.until) {
            (WaitKind::Connection, _) => {
                self.tx.enqueue(NewJob::new(ws, "workflows.knock", payload).attempts(10))?;
                // Say it once, not at every quiet attempt.
                if w.data["knocks"].as_u64().unwrap_or(0) == 0 {
                    self.tx.emit(NewEvent::new(ws, "workflow_runs", "needs_connection", &self.run.id, json!({"title": self.run.title, "step_id": s.id, "connector": w.key.split(':').nth(1), "because": w.because})))?;
                }
            }
            (_, Some(t)) => {
                self.tx.enqueue(NewJob::new(ws, "workflows.wake", payload).at(t).attempts(10))?;
            }
            _ => {}
        }
        if matches!(w.kind, WaitKind::Person | WaitKind::Check) {
            self.tx.emit(NewEvent::new(ws, "questions", "asked", &s.id, json!({"run_id": self.run.id, "workflow_id": self.run.workflow_id, "title": self.run.title, "question": w.because, "until": w.until})))?;
        }
        let (kind, key) = (w.kind, w.key.clone());
        s.wait = Some(w);
        s.resume = None;
        store::put_step(self.tx, &s)?;
        // An approved dispatch can change the question to receipt review. The
        // step stays waiting, with a new key and turn, and has no new job.
        if s.state == StepState::Waiting {
            self.tx.emit(NewEvent::new(ws, "workflow_steps", "asks", &s.id, json!({"run_id": s.run_id})))?;
        } else {
            self.advance_step(&mut s, StepEvent::Wait, None)?;
        }
        // It may have been answered while we were getting here.
        let id = key.split_once(':').map_or("", |k| k.1);
        let already = match kind {
            WaitKind::Approval => {
                !matches!(approval::get(self.tx, id)?.state, ApprovalState::Pending | ApprovalState::Approved)
            }
            WaitKind::Receipt => {
                !matches!(external::get(self.tx, id)?.state, ReceiptState::Uncertain | ReceiptState::Sending)
            }
            _ => false,
        };
        if already { self.hear(s, Signal::Look) } else { Ok(()) }
    }

    /// A waiting step hears something. Anything that does not fit what it waits for is ignored.
    pub fn hear(&mut self, s: Step, signal: Signal) -> Result<()> {
        let Some(w) = s.wait.clone().filter(|_| s.state == StepState::Waiting) else { return Ok(()) };
        let when = || Value::String(data::local(self.tx, &self.run, &self.plan, self.tx.now));
        let i = self.node(&s.node_id)?;
        match (w.kind, signal) {
            (WaitKind::Time, Signal::Timer) => self.settle(s, Verdict::out(json!({"at": when()}))),
            (WaitKind::Event, Signal::Event(e)) => {
                self.settle(s, Verdict::out(json!({"at": when(), "event": e})))
            }
            (WaitKind::Event, Signal::Timer) => {
                let v = self.timed_out(
                    i,
                    json!({"at": when(), "event": null}),
                    "What it was waiting for did not happen in time.",
                );
                self.settle(s, v)
            }
            (WaitKind::Person, Signal::Answer(a)) => {
                let ports = a.choice.iter().cloned().chain([OUT.to_string()]).collect();
                self.answered(&s, &a)?;
                let output =
                    json!({"choice": a.choice, "values": a.values, "note": a.note, "by": a.by, "at": when()});
                self.settle(s, Verdict::Done { output, ports })
            }
            (WaitKind::Person, Signal::Timer) => {
                self.tx.emit(NewEvent::new(
                    &self.run.workspace_id,
                    "questions",
                    "expired",
                    &s.id,
                    json!({"run_id": self.run.id}),
                ))?;
                let v = self.timed_out(
                    i,
                    json!({"choice": null, "values": {}, "note": null, "by": "nobody", "at": when()}),
                    "Nobody answered in time.",
                );
                self.settle(s, v)
            }
            (WaitKind::Check, Signal::Answer(a)) => {
                self.answered(&s, &a)?;
                if a.choice.as_deref() == Some("again") {
                    return self.put_back(s, json!({"again": true}));
                }
                self.settle(s, Verdict::out(Value::Null))
            }
            (WaitKind::Approval, Signal::Look) => {
                let a = approval::get(self.tx, w.key.split_once(':').map_or("", |k| k.1))?;
                let mut s = s;
                // The owner may have changed the call before agreeing to it.
                let agent = a.tool == "agents.ask" && matches!(s.kind, Kind::Agent | Kind::Model);
                s.input = Some(if agent || s.kind == Kind::Http {
                    a.input
                } else {
                    json!({"tool": a.tool, "input": a.input})
                });
                let v = match a.state {
                    ApprovalState::Pending | ApprovalState::Approved => return Ok(()),
                    // Approval starts the background run. Follow that same run
                    // through to its answer without calling agents.ask again.
                    ApprovalState::Done if agent => {
                        let Some(id) = a.result.as_ref().and_then(|v| v["run_id"].as_str()) else {
                            return self.settle(s, Verdict::Fail(Error::internal("agents.ask gave no run")));
                        };
                        return self.put_back(s, json!({"agent_run": id}));
                    }
                    ApprovalState::Done => Verdict::out(a.result.unwrap_or(Value::Null)),
                    ApprovalState::Failed => {
                        let e = a
                            .result
                            .and_then(|v| serde_json::from_value(v).ok())
                            .unwrap_or_else(|| Error::internal("approved call failed without a reason"));
                        if e.code == Code::Uncertain && a.effect.leaves_chausar() {
                            perform::uncertain_call(self.tx, &self.run, &s, &e, &a.title)
                        } else if e.code == Code::Internal
                            && perform::confirmed_without_reply(self.tx, &self.run, &s, None)?
                        {
                            // The owner settled from Activity before the interrupted
                            // approval worker returned to decode the HTTP response.
                            Verdict::out(Value::Null)
                        } else {
                            Verdict::Fail(e)
                        }
                    }
                    ApprovalState::Declined => {
                        let e = Error::new(Code::Denied, format!("You said no to: {}", a.summary));
                        Verdict::Fail(match a.answer_note {
                            Some(n) => e.recovery(format!("Your note: {n}")),
                            None => e.recovery("Change the step, or give it another path for when it fails."),
                        })
                    }
                    ApprovalState::Expired => Verdict::Fail(
                        Error::new(Code::Denied, format!("Nobody agreed in time to: {}", a.summary))
                            .recovery("Change the step, or give it another path for when it fails."),
                    ),
                    ApprovalState::Withdrawn => Verdict::Fail(match a.answer_note {
                        // Taken back for a reason of its own: it would not be asked again.
                        Some(why) => Error::new(Code::Denied, why),
                        None => Error::new(Code::Denied, format!("Nobody agreed in time to: {}", a.summary))
                            .recovery("Continue the run to be asked again."),
                    }),
                };
                self.settle(s, v)
            }
            (WaitKind::Workflow, Signal::Child(r)) => {
                let v = match r {
                    Ok(output) => Verdict::out(output),
                    Err(e) => Verdict::Fail(e),
                };
                self.settle(s, v)
            }
            (WaitKind::Retry, Signal::Timer) => self.put_back(s, Value::Null),
            (WaitKind::Receipt, Signal::Look) => {
                let id = w.key.split_once(':').map_or("", |k| k.1);
                let receipt = external::get(self.tx, id)?;
                if let Some(out) = perform::github_result(&self.run, &s, &receipt) {
                    return self.settle(s, Verdict::out(out));
                }
                match receipt.state {
                    ReceiptState::Uncertain | ReceiptState::Sending => Ok(()),
                    // The owner can confirm the write, but cannot restore a lost HTTP
                    // reply. Keep that result null instead of requesting another send.
                    ReceiptState::Confirmed
                        if perform::confirmed_without_reply(self.tx, &self.run, &s, Some(id))? =>
                    {
                        self.settle(s, Verdict::out(Value::Null))
                    }
                    // Reviewing a receipt after a sibling failed is not a request
                    // to restart the run. Leave any new dispatch for an explicit retry.
                    _ if !self.active() => self.drop_step(s, StepEvent::Stop),
                    _ => self.put_back(s, json!({"again": true})),
                }
            }
            (WaitKind::Connection, Signal::Look | Signal::Timer) => {
                let knocks = w.data["knocks"].as_u64().unwrap_or(0) + 1;
                self.put_back(s, json!({"knocks": knocks}))
            }
            (WaitKind::Agent, Signal::Look) => self.put_back(s, w.data),
            _ => Ok(()),
        }
    }
    pub(super) fn answered(&self, s: &Step, a: &Answer) -> Result<()> {
        self.tx.emit(NewEvent::new(
            &self.run.workspace_id,
            "questions",
            "answered",
            &s.id,
            json!({"run_id": self.run.id, "choice": a.choice, "by": a.by}),
        ))?;
        Ok(())
    }
    /// Take the `timeout` path when there is one, else fail.
    pub(super) fn timed_out(&self, i: usize, output: Value, why: &str) -> Verdict {
        if self.plan.edges_out(i).any(|(p, _)| p == "timeout") {
            return Verdict::Done { output, ports: vec!["timeout".into()] };
        }
        Verdict::Fail(
            Error::new(Code::Timeout, why)
                .recovery("Continue the run to wait again, or draw a path for when nothing comes."),
        )
    }
    pub(super) fn put_back(&mut self, mut s: Step, resume: Value) -> Result<()> {
        // Only failures count as tries; waiting for something else does not.
        if s.wait.as_ref().is_some_and(|w| w.kind != WaitKind::Retry) {
            s.attempt = 0;
        }
        s.wait = None;
        s.resume = Some(resume);
        s.turn += 1;
        store::put_step(self.tx, &s)?;
        self.advance_step(&mut s, StepEvent::Wake, None)?;
        self.line_up(&mut s)?;
        self.rest()
    }
}
