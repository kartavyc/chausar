use super::{Agent, AgentEvent, AgentMachine, AgentState, in_workspace};
use crate::access::contributor_work;
use crate::gone::{AgentRemoval, agent_removal};
use crate::plan::free::Bar;
use crate::run::flow::agent_removal::fence;
use crate::run::live::Live;
use chausar_files::terminals::{Terminals, removal::hold_starts};
use chausar_kernel::shown::{self, Shown};
use chausar_kernel::{
    Actor, ById, Code, Ctx, DONE, Done, Effect, Error, Kernel, NewEvent, Op, Result, Setup, Tx,
};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeSet;

mod status;

const REMOVE: &str = "agents.remove";

#[derive(Deserialize, JsonSchema)]
struct RemoveAgent {
    id: String,
    /// The exact review read on the desktop. Required for paired owners and destructive screen actions.
    reviewed: Option<String>,
}

#[derive(Serialize, JsonSchema)]
struct AgentRemovalReview {
    revision: String,
    shown: Vec<Shown>,
}

fn target(db: &Connection, ws: &str, id: &str) -> Result<Agent> {
    let a = in_workspace(db, ws, id)?;
    if a.lead {
        return Err(Error::invalid("Chausar stays. You can hide it instead."));
    }
    Ok(a)
}

fn review(c: &Ctx, id: &str) -> Result<AgentRemoval> {
    let ws = c.workspace()?;
    c.read(|db| {
        let snapshot = db.unchecked_transaction()?;
        agent_removal(&snapshot, &target(&snapshot, ws, id)?)
    })
}

fn changed() -> Error {
    Error::conflict("The agent removal review changed.")
        .recovery("Review the agent again before deleting it.")
}

fn removed(db: &Connection, ws: &str, id: &str, revision: &str) -> Result<Option<BTreeSet<String>>> {
    let runs: Option<String> = db
        .prepare_cached(
            "SELECT coalesce(data->>'$.draining_runs', '[]') FROM events
             WHERE workspace_id=? AND topic='agents' AND kind='deleted' AND entity_id=?
               AND data->>'$.removal_revision'=?",
        )?
        .query_row(params![ws, id, revision], |r| r.get(0))
        .optional()?;
    Ok(runs.map(|runs| serde_json::from_str(&runs)).transpose()?)
}

fn release_sessions(
    k: &Kernel,
    tx: &Tx,
    ws: &str,
    agent: &str,
    leased: &BTreeSet<String>,
    cleanup: &str,
) -> Result<()> {
    let pending = k.ext::<Live>().map(|live| live.driving()).unwrap_or_default();
    let pending = serde_json::to_string(&pending.iter().chain(leased).collect::<Vec<_>>())?;
    let chats = tx
        .prepare_cached(
            "SELECT id FROM conversations WHERE workspace_id=?1 AND id IN (
                SELECT conversation_id FROM agent_sessions WHERE agent_id=?2
                UNION SELECT conversation_id FROM agent_session_history WHERE agent_id=?2
             ) ORDER BY id",
        )?
        .query_map(params![ws, agent], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut turns = tx.prepare_cached(
        "SELECT id FROM runs WHERE workspace_id=? AND agent_id=? AND conversation_id=?
         AND (turn_open=1 OR state='working' OR id IN (SELECT value FROM json_each(?)))",
    )?;
    for chat in chats {
        let runs = turns
            .query_map(params![ws, agent, chat, pending], |r| r.get(0))?
            .collect::<rusqlite::Result<Vec<String>>>()?;
        crate::session::release(
            tx,
            &chat,
            Some(agent),
            None,
            &runs,
            crate::session::Reason::Removal(cleanup),
        )?;
    }
    Ok(())
}

fn commit(c: &Ctx, i: &RemoveAgent, bar: &Bar, draining: &mut BTreeSet<String>) -> Result<Done> {
    let ws = c.workspace()?;
    let agreed = c.agreed()?;
    // Noninteractive local callers still use the ID contract. Freeze what
    // that call names before waiting for the writer, without opting it into
    // the extra scratch cleanup that only a reviewed request authorizes.
    let legacy = if i.reviewed.is_none() && agreed.is_none() {
        let first = review(c, &i.id)?;
        if first.previous.is_some()
            || !c.is_host_owner() && !matches!(c.actor, Actor::System { .. })
            || c.client_connection().is_some() && !c.is_local_script() && first.has_dependents
        {
            return Err(changed());
        }
        Some(first.revision)
    } else {
        None
    };
    c.write_with_approval_result(REMOVE, |tx| {
        let a = match target(tx, ws, &i.id) {
            Ok(agent) => agent,
            Err(e) if e.code == Code::NotFound && c.actor == Actor::Owner => {
                if let Some(revision) = &i.reviewed
                    && let Some(runs) = removed(tx, ws, &i.id, revision)?
                {
                    *draining = runs;
                    return Ok(DONE);
                }
                return Err(e);
            }
            Err(e) => return Err(e),
        };
        let plan = agent_removal(tx, &a)?;
        if i.reviewed.as_ref().or(legacy.as_ref()).is_some_and(|revision| revision != &plan.revision)
            || agreed.as_ref().is_some_and(|facts| {
                !facts.shown.iter().any(|line| {
                    line.label == "Review" && line.digest.as_deref() == Some(plan.revision.as_str())
                })
            })
        {
            return Err(changed());
        }

        if c.cancel.is_cancelled() {
            return Err(Error::new(Code::Cancelled, "Stopped."));
        }
        if a.state == AgentState::Active {
            tx.advance::<AgentMachine>(&a.id, AgentEvent::Pause, None)?;
        }
        let leased = bar.leases(ws).runs;
        if !leased.is_empty() {
            *draining =
                contributor_work(tx, ws, &a.id, Some(&leased))?.into_iter().map(|(id, _)| id).collect();
        }
        // Record the turns using these bindings before fencing closes them or chat deletion removes them.
        let cleanup = chausar_kernel::new_id("cleanup");
        release_sessions(&c.k, tx, ws, &a.id, &leased, &cleanup)?;
        // Stopped read-only turns can be exiting after the run closed. Record
        // their identities too, so the owner can see the remaining work.
        if let Some(live) = c.k.ext::<Live>() {
            let driving = serde_json::to_string(&live.driving())?;
            let mut query = tx.prepare_cached(
                "SELECT id FROM runs WHERE workspace_id=? AND agent_id=?
                 AND id IN (SELECT value FROM json_each(?))",
            )?;
            for run in query.query_map(params![ws, a.id, driving], |r| r.get::<_, String>(0))? {
                draining.insert(run?);
            }
        }
        fence(&c.k, tx, ws, &plan.runs, &leased)?;
        if let Ok(terminals) = Terminals::of(&c.k) {
            terminals.leave_agent(tx, ws, &a.id)?;
        }
        let deleted_chats = plan.chats.len();
        for id in plan.chats {
            crate::conversation::remove(tx, &id)?;
        }
        crate::memory::service::clear_agent(tx, ws, &a.id)?;
        crate::memory::provider::remove(tx, ws, &a.id)?;
        tx.execute(
            "DELETE FROM conversation_agents WHERE agent_id=?
             AND conversation_id IN (SELECT id FROM conversations WHERE workspace_id=?)",
            params![a.id, ws],
        )?;
        let ids: Vec<String> = tx
            .prepare("SELECT id FROM memories WHERE agent_id=? AND workspace_id=?")?
            .query_map(params![a.id, ws], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        for id in ids {
            crate::memory::erase(tx, &id)?;
        }
        tx.execute("UPDATE tasks SET agent_id=NULL WHERE agent_id=? AND workspace_id=?", params![a.id, ws])?;
        crate::skill::folders::remove(tx, ws, Some(&a.id), None)?;
        tx.execute("DELETE FROM agents WHERE id=?", [&a.id])?;
        // A lease can outlive its run row when the private chat is removed. A retry still waits for it.
        let _deletion = tx.emit(NewEvent::new(
            ws,
            "agents",
            "deleted",
            &a.id,
            json!({
                "name": a.name, "removal_revision": i.reviewed, "draining_runs": draining,
                "cleanup": cleanup, "deleted_chats": deleted_chats, "kept_chats": plan.kept_chats
            }),
        ))?;
        // A legacy delete by ID alone did not confirm the extra cleanup.
        #[cfg(unix)]
        if agreed.is_some()
            || (i.reviewed.is_some()
                && matches!(c.actor, Actor::Owner | Actor::Person { role: chausar_kernel::Role::Owner, .. }))
        {
            plan.scratch.queue(tx, ws, _deletion)?;
        }
        if c.cancel.is_cancelled() {
            return Err(Error::new(Code::Cancelled, "Stopped."));
        }
        Ok(DONE)
    })
}

async fn remove(c: &Ctx, i: RemoveAgent) -> Result<Done> {
    let ws = c.workspace()?;
    let bar = Bar::reserve(&c.k, &i.id)?;
    let mut draining = BTreeSet::new();
    let pending = {
        let _settings = bar.settings();
        let _starts = hold_starts();
        commit(c, &i, &bar, &mut draining)?;
        bar.interrupt_runs(ws, &draining)
    };
    let (terminals, ws) = (Terminals::of(&c.k).ok(), ws.to_string());
    // Keep admission closed while the work exits, even if the removal caller disconnects.
    let stopped = tokio::spawn(async move {
        let commands = async {
            match &terminals {
                Some(terminals) => terminals.end_agent(&ws, &i.id).await,
                None => Ok(true),
            }
        };
        let (programs, commands) = tokio::join!(bar.wait(&pending), commands);
        programs.is_ok() && matches!(commands, Ok(true))
    })
    .await
    .unwrap_or(false);
    if !stopped {
        return Err(Error::new(Code::Timeout, "The agent was deleted. Some work is still stopping.")
            .data(json!({"deleted":true}))
            .recovery("Check deletion details in Agents."));
    }
    Ok(DONE)
}

pub(super) fn register(s: &mut Setup) {
    status::register(s);
    s.ops.add(
        Op::read("agents.remove_preview", "Review what deleting an agent does").ui_only().owner_only(),
        |c: Ctx, i: ById| async move {
            let plan = review(&c, &i.id)?;
            let mut shown = plan.shown;
            for line in &mut shown {
                if let Some((display, warning)) = shown::mark(&line.text) {
                    line.display = Some(display);
                    line.warning = Some(warning);
                }
            }
            Ok(AgentRemovalReview { revision: plan.revision, shown })
        },
    );
    s.ops.add(
        Op::new(Effect::Delete, REMOVE, "Delete an agent")
            .describe("Delete an agent, its eligible private chats and private memories. Its files stay.")
            .shows_or(|c: Ctx, v: Value| async move {
                Ok(review(&c, v["id"].as_str().unwrap_or_default())?.shown)
            }),
        |c: Ctx, i: RemoveAgent| async move { remove(&c, i).await },
    );
}
