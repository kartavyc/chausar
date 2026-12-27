//! Enrich copies only. A provider deadline belongs to the agent's timer,
//! never to the workflow journal or its wake-up jobs.
use crate::engine::store::{Step, WaitKind};
use crate::machines::StepState;
use chausar_kernel::kernel::{AgentWait, AgentWaits};
use chausar_kernel::{Ctx, Result, rusqlite::Connection};
use std::collections::HashMap;

pub(super) struct AgentWork<'a> {
    ctx: &'a Ctx,
    db: &'a Connection,
    waits: Option<HashMap<String, AgentWait>>,
}

impl<'a> AgentWork<'a> {
    pub fn new(ctx: &'a Ctx, db: &'a Connection) -> Self {
        Self { ctx, db, waits: None }
    }

    pub fn explain(&mut self, step: &mut Step) -> Result<()> {
        if step.state != StepState::Waiting {
            return Ok(());
        }
        let tag = step.tag();
        let Some(w) = step.wait.as_mut().filter(|w| w.kind == WaitKind::Agent) else { return Ok(()) };
        let Some(read) = self.ctx.k.ext::<AgentWaits>() else { return Ok(()) };
        if self.waits.is_none() {
            self.waits = Some(read.0(self.ctx, self.db)?);
        }
        let current = w
            .key
            .strip_prefix("agent_run:")
            .filter(|id| w.data["agent_run"].as_str() == Some(*id))
            .and_then(|id| self.waits.as_ref()?.get(id))
            .filter(|a| {
                a.workflow_step
                    .as_ref()
                    .is_some_and(|(run, step_tag)| run == &step.run_id && step_tag == &tag)
            });
        if let Some(a) = current {
            w.because.clone_from(&a.because);
            w.until = a.until;
            w.reset_at = a.reset_at;
        }
        // The journal's owner question can contain private provider or task
        // text. A model only sees the permitted, fixed description.
        if w.asks.is_some()
            && matches!(
                self.ctx.actor,
                chausar_kernel::Actor::Agent { .. } | chausar_kernel::Actor::Workflow { .. }
            )
        {
            w.asks = current.filter(|a| a.until.is_none()).map(|a| a.because.clone());
        }
        Ok(())
    }
}
