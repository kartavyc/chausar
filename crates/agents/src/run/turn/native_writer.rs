//! Authorize program writes at the pipe and record possible native effects.

use super::TurnTools;
use crate::run::{get, holds, native};
use chausar_kernel::{Code, Error, Facts, Result, Tx};
use chausar_providers::ProviderHub;
use chausar_providers::runtime::{DispatchGuard, OwnAct};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

impl TurnTools {
    pub(super) fn native_prompt(&self, writable: bool) -> Result<DispatchGuard> {
        let check = self.native_authorization(writable, None, true)?;
        let db = self.ctx.k.db().clone();
        let actor = self.ctx.actor.to_string();
        let (run, provider) = (self.run.clone(), self.provider.provider_id.clone());
        let acp = self.provider.runtime.unattributed_tool_steps();
        let recorded = AtomicBool::new(false);
        Ok(Arc::new(move |write| {
            if writable && !recorded.load(Ordering::Relaxed) {
                // Commit evidence before the first pipe poll, even if the engine dies while writing.
                db.write_as(&actor, |tx| {
                    check(tx)?;
                    native::prompt_dispatching(tx, &run, &provider, acp)
                })?;
                recorded.store(true, Ordering::Relaxed);
            }
            db.write_as(&actor, |tx| {
                check(tx)?;
                write();
                Ok(())
            })
        }))
    }

    pub(super) fn native_action(
        &self,
        act: Option<&OwnAct>,
        approval_id: Option<&str>,
    ) -> Result<DispatchGuard> {
        let request_id = act
            .map(|act| act.request_id.as_deref().filter(|id| !id.is_empty()).ok_or_else(stopped))
            .transpose()?;
        let check = self.native_authorization(true, act.map(crate::permit::act_facts), false)?;
        let db = self.ctx.k.db().clone();
        let actor = self.ctx.actor.to_string();
        db.write_as(&actor, |tx| {
            check(tx)?;
            if let Some(id) = request_id
                && !self.native_replies.lock().map_err(|_| stopped())?.insert(id.to_string())
            {
                return Err(stopped());
            }
            native::dispatching(tx, &self.run, &self.provider.provider_id, approval_id)
        })?;
        // Recheck current permissions on each attempt, including after pipe backpressure.
        Ok(Arc::new(move |write| {
            db.write_as(&actor, |tx| {
                check(tx)?;
                write();
                Ok(())
            })
        }))
    }

    fn native_authorization(
        &self,
        writable: bool,
        facts: Option<Facts>,
        prompt: bool,
    ) -> Result<impl Fn(&Tx) -> Result<()> + use<>> {
        let ctx = self.ctx.clone();
        let hub = ctx.k.ext::<ProviderHub>().ok_or_else(stopped)?;
        let (run, provider, cancel) = (self.run.clone(), self.provider.clone(), self.cancel.clone());
        let native_ceiling = self.native_ceiling;
        Ok(move |tx: &Tx| {
            if cancel.is_cancelled()
                || ctx.k.stopping().is_cancelled()
                || !holds(tx, &run.id, run.turn)?
                || chausar_kernel::hold::is_held(tx, &run.workspace_id)?
                || !crate::access::run_is_allowed(tx, &get(tx, &run.id)?)?
                || hub.taken_away(tx, &run.workspace_id, &provider)?.is_some()
            {
                return Err(stopped());
            }
            crate::run::pool::check(tx, &hub, &run, &provider, prompt)?;
            if writable
                && (!native_ceiling
                    || !crate::toolbox::native_tools(tx, &run)?
                    || crate::plan::closed(tx, &run.agent_id, &run.id)?
                    || crate::agent::autonomy(tx, &run.agent_id, &run.id)? < run.autonomy)
            {
                return Err(stopped());
            }
            if let Some(facts) = &facts
                && let Some(refusal) =
                    chausar_kernel::approval::policy_denial(&ctx, tx, crate::permit::OP, facts, &[])?
            {
                return Err(refusal);
            }
            Ok(())
        })
    }
}

fn stopped() -> Error {
    Error::new(Code::Cancelled, "This work was stopped.")
}
