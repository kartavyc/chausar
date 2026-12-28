//! Fence open turns when an agent loses autonomy, then wait for the programs to stop.

use super::{Run, drive, live::Live, many, native, write};
use crate::agent::Agent;
use crate::plan::free::Bar;
use chausar_kernel::{Autonomy, Code, Error, Kernel, NewEvent, Result, Tx};
use chausar_providers::{Choice, ProviderHub};
use rusqlite::params;
use serde_json::json;
use std::collections::BTreeSet;

pub(crate) struct Revocation {
    k: Kernel,
    bar: Bar,
}

impl Revocation {
    pub(crate) fn reserve(k: &Kernel, agent: &str, autonomy: Option<Autonomy>) -> Result<Option<Self>> {
        autonomy.map(|_| Ok(Self { k: k.clone(), bar: Bar::reserve(k, agent)? })).transpose()
    }

    pub(crate) fn apply(&self, tx: &Tx, before: &Agent, after: &Agent) -> Result<BTreeSet<String>> {
        let leases = self.bar.runs();
        let mut stopped = if after.profile.plan_first && !before.profile.plan_first {
            // A combined settings edit also has to drain the plan-first leases.
            leases.clone()
        } else {
            BTreeSet::new()
        };
        if after.profile.autonomy >= before.profile.autonomy {
            return Ok(stopped);
        }
        let live = self.k.ext::<Live>().ok_or_else(|| Error::internal("agents module is not registered"))?;
        let hub = self.k.ext::<ProviderHub>();
        let runs = many(tx,
            "id IN (
                WITH RECURSIVE ancestry(run, agent, parent) AS (
                    SELECT id, agent_id, parent_run_id FROM runs
                      WHERE workspace_id=?1 AND (state='checking' OR (state='working' AND turn_open=1))
                    UNION SELECT a.run, r.agent_id, r.parent_run_id FROM ancestry a JOIN runs r ON r.id=a.parent
                      WHERE r.workspace_id=?1
                ) SELECT run FROM ancestry WHERE agent=?2
            )", params![after.workspace_id, after.id])?;
        for run in runs {
            let dispatched = run.turn_open && native::dispatched(tx, &run)?;
            if !dispatched && !leases.contains(&run.id) && (!run.turn_open || run.tools.is_some()) {
                continue;
            }
            let acp = if run.turn_open { native::opened_provider(tx, &run)? } else { None };
            let provider = acp.clone().or_else(|| live.provider(&run));
            let choice =
                provider.as_ref().map(|id| Choice { provider_id: Some(id.clone()), ..Default::default() });
            // A lease may already be in use before the live writer is registered. The current
            // default is not evidence of which program that lease was granted to.
            let choice = choice.as_ref().or_else(|| {
                (!leases.contains(&run.id) && run.choice.provider_id.is_some()).then_some(&run.choice)
            });
            if !dispatched
                && acp.is_none()
                && hub
                    .as_deref()
                    .zip(choice)
                    .is_some_and(|(hub, choice)| !can_execute(tx, hub, choice, &run, before.profile.autonomy))
            {
                continue;
            }
            let calls = tx
                .prepare_cached("SELECT 1 FROM run_calls WHERE run_id=? AND turn=?")?
                .exists(params![run.id, run.turn])?;
            // ACP records permission before releasing it. Other native programs may act without
            // reporting a tool step, so absence of a step does not prove it is safe to replay.
            let uncertain = dispatched || acp.is_none() || calls || super::reopen::routine(&run);
            cut(tx, &run, after, provider.as_deref(), uncertain)?;
            stopped.insert(run.id);
        }
        Ok(stopped)
    }

    pub(crate) async fn finish(self, stopped: BTreeSet<String>) -> Result<()> {
        if stopped.is_empty() {
            return Ok(());
        }
        // Keep admission closed even if the settings caller disconnects after the commit.
        tokio::spawn(async move { self.bar.stop(Some(&stopped)).await })
            .await
            .map_err(|e| Error::internal(e.to_string()))?
            .map_err(|_| {
                Error::new(Code::Timeout, "The agent settings were saved. A program is still stopping.")
                    .recovery("Open the interrupted run to review what happened.")
            })
    }
}

fn can_execute(tx: &Tx, hub: &ProviderHub, choice: &Choice, run: &Run, before: Autonomy) -> bool {
    // If the original runtime is no longer available, treat its outstanding work as native.
    hub.resolve_in(tx, &run.workspace_id, choice).map_or(true, |r| {
        let reviewed = before.min(run.autonomy) == Autonomy::Suggest
            && (hub.is_codex(&r.provider_id) || r.provider_id == chausar_providers::claude::ID);
        !reviewed && (r.runtime.capabilities().executes || r.runtime.unattributed_tool_steps())
    })
}

fn cut(tx: &Tx, run: &Run, changed: &Agent, provider: Option<&str>, uncertain: bool) -> Result<()> {
    let error = if uncertain {
        crate::queue::after_stop(tx, &run.workspace_id, &run.conversation_id)?;
        Error::new(Code::Uncertain, "A tool may have acted before the agent’s autonomy was lowered.")
            .recovery(
            "Check what the tool did, then add a note explaining what still needs to be done before continuing.",
        )
    } else {
        Error::new(Code::Cancelled, "This turn stopped because the agent’s autonomy was lowered.")
            .recovery("Continue the run when you are ready.")
    }.data(json!({"review_run": run.id}));
    crate::session::drop_all(tx, &run.conversation_id, Some(&run.agent_id), provider)?;
    crate::permit::abandoned(tx, &run.id)?;
    write::close_broken(tx, &run.id, &error.message)?;
    crate::toolbox::lose_turn(tx, &run.id, run.turn)?;
    drive::fail(tx, run, &error)?;
    drive::turn_interrupted(tx, run)?;
    tx.emit(NewEvent::new(
        &run.workspace_id,
        "runs",
        "native_tools_revoked",
        &run.id,
        json!({
            "turn": run.turn,
            "agent_id": changed.id,
            "autonomy": changed.profile.autonomy,
            "review_required": uncertain,
        }),
    ))?;
    Ok(())
}
