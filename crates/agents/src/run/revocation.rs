//! Fence open turns when an agent loses native tools, then wait for the programs to stop.

mod approvals;
pub(crate) use approvals::revoke_script_approvals;

use super::{Run, RunState, drive, live::Live, many, native, write};
use crate::agent::Agent;
use crate::plan::free::Bar;
use chausar_kernel::{Autonomy, Code, Ctx, Error, Kernel, NewEvent, Result, Tx};
use chausar_providers::{Choice, ProviderHub};
use rusqlite::params;
use serde_json::json;
use std::collections::BTreeSet;

pub(crate) fn recover(k: &Kernel) -> Result<()> {
    // The approval runner has not started yet. A revoked call with no recorded outcome is not retried.
    approvals::recover(k)
}

pub(crate) async fn save(
    c: &Ctx,
    agent: &str,
    changes_permissions: bool,
    edit: impl FnOnce(&Tx) -> Result<(Agent, Agent)>,
) -> Result<Agent> {
    if !changes_permissions {
        return c.write(|tx| edit(tx).map(|(_, after)| after));
    }
    let revocation = Revocation { k: c.k.clone(), bar: Bar::reserve(&c.k, agent)? };
    let (after, pending) = {
        let _settings = revocation.bar.settings();
        let (after, stopped) = c.write(|tx| {
            let (before, after) = edit(tx)?;
            let stopped = revocation.apply(tx, &before, &after)?;
            Ok((after, stopped))
        })?;
        let pending = revocation.bar.interrupt_runs(&after.workspace_id, &stopped);
        (after, pending)
    };
    revocation.finish(pending).await?;
    Ok(after)
}

struct Revocation {
    k: Kernel,
    bar: Bar,
}

impl Revocation {
    fn apply(&self, tx: &Tx, before: &Agent, after: &Agent) -> Result<BTreeSet<String>> {
        let leases = self.bar.leases(&after.workspace_id);
        let native_restricted = crate::toolbox::unrestricted(&before.profile.tools)
            && !crate::toolbox::unrestricted(&after.profile.tools);
        if before.profile.tools != after.profile.tools
            || before.profile.management.mode > after.profile.management.mode
        {
            approvals::revoke(tx, before, after, native_restricted)?;
        }
        let mut stopped = if after.profile.plan_first && !before.profile.plan_first {
            // A combined settings edit also has to drain the plan-first leases.
            leases.for_agent.clone()
        } else {
            BTreeSet::new()
        };
        let lowering = after.profile.autonomy < before.profile.autonomy;
        if !lowering && !native_restricted && leases.stopping.is_empty() {
            return Ok(stopped);
        }
        let live = self.k.ext::<Live>().ok_or_else(|| Error::internal("agents module is not registered"))?;
        let hub = self.k.ext::<ProviderHub>();
        // An earlier save may have ended the run while its program still holds a lease.
        // Include those runs even on a save of the same autonomy level.
        let runs = many(tx,
            "id IN (
                WITH RECURSIVE ancestry(run, agent, parent, hands) AS (
                    SELECT id, agent_id, parent_run_id, hands FROM runs
                      WHERE workspace_id=?1 AND (id IN (SELECT value FROM json_each(?3))
                         OR (?4 AND (state='checking' OR (state='working' AND
                            (turn_open=1 OR id IN (SELECT value FROM json_each(?5)))))))
                    UNION SELECT a.run, r.agent_id, r.parent_run_id, r.hands FROM ancestry a JOIN runs r ON r.id=a.parent
                      WHERE r.workspace_id=?1
                ) SELECT run FROM ancestry WHERE agent=?2
                    OR EXISTS (SELECT 1 FROM json_each(ancestry.hands) h WHERE h.type='text' AND h.value=?2)
            )", params![after.workspace_id, after.id, serde_json::to_string(&leases.stopping)?, lowering || native_restricted,
                serde_json::to_string(&leases.runs)?])?;
        for run in runs {
            if leases.stopping.contains(&run.id) {
                stopped.insert(run.id.clone());
            }
            let tool_edit = native_restricted && run.agent_id == after.id;
            if !lowering && !tool_edit {
                continue;
            }
            if run.state == RunState::Working && !run.turn_open && leases.runs.contains(&run.id) {
                // Admission has begun, but there is no open turn to dispatch. Fence it in this
                // transaction, then release the writer before waiting for the lease to go away.
                cut(tx, &run, after, None, false, lowering)?;
                stopped.insert(run.id);
                continue;
            }
            if !(run.state == RunState::Checking || (run.state == RunState::Working && run.turn_open)) {
                continue;
            }
            let opened = if run.turn_open { native::opened_provider(tx, &run)? } else { None };
            let may_have_acted = native::may_have_acted(tx, &run)?;
            let dispatched = may_have_acted || run.turn_open && native::dispatched(tx, &run)?;
            if !lowering && !dispatched && !leases.runs.contains(&run.id) {
                // A hosted model or read-only reviewer keeps its turn. Its Toolbox uses the new list.
                continue;
            }
            if !dispatched
                && !leases.runs.contains(&run.id)
                && (opened.is_some() || !run.turn_open || run.tools.is_some())
            {
                continue;
            }
            let provider = opened.clone().or_else(|| live.provider(&run));
            let choice =
                provider.as_ref().map(|id| Choice { provider_id: Some(id.clone()), ..Default::default() });
            // A lease may already be in use before the live writer is registered. The current
            // default is not evidence of which program that lease was granted to.
            let choice = choice.as_ref().or_else(|| {
                (!leases.runs.contains(&run.id) && run.choice.provider_id.is_some()).then_some(&run.choice)
            });
            if !dispatched
                && opened.is_none()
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
            // Without dispatch tracking, an older native turn could have acted without a tool event.
            let uncertain = may_have_acted || opened.is_none() || calls || super::reopen::routine(&run);
            cut(tx, &run, after, provider.as_deref(), uncertain, lowering)?;
            stopped.insert(run.id);
        }
        Ok(stopped)
    }

    async fn finish(self, pending: BTreeSet<u64>) -> Result<()> {
        if pending.is_empty() {
            return Ok(());
        }
        // Keep admission closed even if the settings caller disconnects after the commit.
        tokio::spawn(async move { self.bar.wait(&pending).await })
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

fn cut(
    tx: &Tx,
    run: &Run,
    changed: &Agent,
    provider: Option<&str>,
    uncertain: bool,
    autonomy: bool,
) -> Result<()> {
    let error = if uncertain {
        crate::queue::after_stop(tx, &run.workspace_id, &run.conversation_id)?;
        let error = if autonomy {
            Error::new(Code::Uncertain, "A tool may have acted before the agent’s autonomy was lowered.")
        } else {
            Error::new(Code::Uncertain, "A tool may have acted before the agent’s tool access changed.")
        };
        error.recovery(
            "Check what the tool did, then add a note explaining what still needs to be done before continuing.",
        )
    } else {
        let error = if autonomy {
            Error::new(Code::Cancelled, "This turn stopped because the agent’s autonomy was lowered.")
        } else {
            Error::new(Code::Cancelled, "This turn stopped because the agent’s tool access changed.")
        };
        error.recovery("Continue the run when you are ready.")
    }.data(json!({"review_run": run.id}));
    crate::session::drop_all(tx, &run.conversation_id, Some(&run.agent_id), provider)?;
    let active_turn = run.turn_open || run.state == RunState::Checking;
    if active_turn {
        approvals::revoke_native(tx, run)?;
        write::close_broken(tx, &run.id, &error.message)?;
        crate::toolbox::lose_turn(tx, &run.id, run.turn)?;
    }
    drive::fail(tx, run, &error)?;
    if active_turn {
        drive::turn_interrupted(tx, run)?;
    }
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
