use super::{Agent, AgentEvent, AgentMachine, AgentState, in_workspace};
use crate::gone::{AgentRemoval, agent_removal};
use chausar_kernel::shown::{self, Shown};
use chausar_kernel::{Actor, ById, Code, Ctx, DONE, Done, Effect, Error, NewEvent, Op, Result, Setup};
use rusqlite::{Connection, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const REMOVE: &str = "agents.remove";

#[derive(Deserialize, JsonSchema)]
struct RemoveAgent {
    id: String,
    /// The exact review read on the desktop. Older callers can still delete by ID.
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
    c.read(|db| agent_removal(db, &target(db, ws, id)?))
}

fn changed() -> Error {
    Error::conflict("The agent removal review changed.")
        .recovery("Review the agent again before deleting it.")
}

fn removed(db: &Connection, ws: &str, id: &str, revision: &str) -> Result<bool> {
    Ok(db
        .prepare_cached(
            "SELECT 1 FROM events
             WHERE workspace_id=? AND topic='agents' AND kind='deleted' AND entity_id=?
               AND data->>'$.removal_revision'=?",
        )?
        .exists(params![ws, id, revision])?)
}

fn remove(c: &Ctx, i: RemoveAgent) -> Result<Done> {
    let ws = c.workspace()?;
    let agreed = c.agreed()?;
    c.write_with_approval_result(REMOVE, |tx| {
        let a = match target(tx, ws, &i.id) {
            Ok(agent) => agent,
            Err(e) if e.code == Code::NotFound && c.actor == Actor::Owner => {
                if let Some(revision) = &i.reviewed
                    && removed(tx, ws, &i.id, revision)?
                {
                    return Ok(DONE);
                }
                return Err(e);
            }
            Err(e) => return Err(e),
        };
        let plan = agent_removal(tx, &a)?;
        if i.reviewed.as_ref().is_some_and(|revision| revision != &plan.revision)
            || agreed.as_ref().is_some_and(|facts| {
                !facts.shown.iter().any(|line| {
                    line.label == "Review" && line.digest.as_deref() == Some(plan.revision.as_str())
                })
            })
        {
            return Err(changed());
        }

        if a.state == AgentState::Active {
            tx.advance::<AgentMachine>(&a.id, AgentEvent::Pause, None)?;
        }
        crate::run::stop_agent(tx, &a.id, "The agent was deleted.")?;
        for id in plan.chats {
            crate::conversation::remove(tx, &id)?;
        }
        crate::memory::service::clear_agent(tx, ws, &a.id)?;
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
        tx.execute("DELETE FROM agents WHERE id=?", [&a.id])?;
        tx.emit(NewEvent::new(
            ws,
            "agents",
            "deleted",
            &a.id,
            json!({"name": a.name, "removal_revision": i.reviewed}),
        ))?;
        Ok(DONE)
    })
}

pub(super) fn register(s: &mut Setup) {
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
        |c: Ctx, i: RemoveAgent| async move { remove(&c, i) },
    );
}
