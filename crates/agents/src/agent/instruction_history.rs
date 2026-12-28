//! Previous standing instructions belong to the owner, never to a portable profile.
use super::{Agent, AgentState, AgentUpdate, apply_update, in_workspace, workspace_rules};
use chausar_kernel::{ById, Code, Ctx, Effect, Error, Facts, Ms, NewEvent, Op, Result, Setup, Tx, new_id};
use rusqlite::{Connection, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};

const KEEP: i64 = 20;
pub(super) const RESTORED: &str = "instructions_restored";

#[derive(Serialize, JsonSchema)]
struct InstructionVersion {
    id: String,
    instructions: String,
    /// When this text was replaced.
    created_at: Ms,
    /// The replacement was a restore.
    restored: bool,
}

#[derive(Serialize, JsonSchema)]
struct InstructionHistory {
    revision: String,
    current: String,
    versions: Vec<InstructionVersion>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct RestoreInstructions {
    id: String,
    version_id: String,
    revision: String,
}

fn owner(c: &Ctx) -> Result<&str> {
    if !c.is_host_owner() || c.approval().is_some() {
        return Err(Error::new(
            Code::Denied,
            "Review or restore earlier instructions as the owner on this computer.",
        ));
    }
    c.workspace()
}

fn available(agent: &Agent) -> Result<()> {
    if agent.state == AgentState::Archived {
        return Err(Error::new(
            Code::NotAllowedNow,
            "Bring this agent back before reviewing its instructions.",
        ));
    }
    Ok(())
}

/// Called in the profile write transaction, only for actual changes. A regular edit can
/// replace unsafe or oversized legacy text without making a second copy of it.
pub(super) fn remember(tx: &Tx, old: &Agent, restored: bool) -> Result<()> {
    available(old)?;
    let text = &old.profile.instructions;
    if workspace_rules::validate(text).is_err() {
        return Ok(());
    }
    tx.execute(
        "INSERT INTO agent_instruction_versions(id,agent_id,instructions,created_at,restored)
         VALUES(?,?,?,?,?)",
        params![new_id("ins"), old.id, text, tx.now, restored],
    )?;
    tx.execute(
        "DELETE FROM agent_instruction_versions WHERE seq IN (
          SELECT seq FROM agent_instruction_versions WHERE agent_id=? ORDER BY seq DESC LIMIT -1 OFFSET ?)",
        params![old.id, KEEP],
    )?;
    Ok(())
}

fn history(db: &Connection, agent: &Agent) -> Result<InstructionHistory> {
    available(agent)?;
    let current = &agent.profile.instructions;
    let mut stmt = db.prepare_cached(
        "SELECT id,instructions,created_at,restored FROM agent_instruction_versions
         WHERE agent_id=? ORDER BY seq DESC LIMIT ?",
    )?;
    let versions = stmt
        .query_map(params![agent.id, KEEP], |r| {
            Ok(InstructionVersion {
                id: r.get(0)?,
                instructions: r.get(1)?,
                created_at: r.get(2)?,
                restored: r.get(3)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    // Bind both sides of the review, including changes away and back within one clock tick.
    // Unrelated profile edits are deliberately outside the comparison.
    let reviewed = (&agent.workspace_id, &agent.id, current, &versions);
    let revision = hex::encode(Sha256::digest(serde_json::to_vec(&reviewed)?));
    Ok(InstructionHistory { revision, current: current.clone(), versions })
}

fn changed() -> Error {
    Error::conflict("This setting changed elsewhere. Check the latest text before saving.")
}

fn restore(c: &Ctx, i: RestoreInstructions) -> Result<Agent> {
    let ws = owner(c)?;
    c.write(|tx| {
        let agent = in_workspace(tx, ws, &i.id)?;
        let seen = history(tx, &agent)?;
        if seen.revision != i.revision {
            return Err(changed());
        }
        let version = seen.versions.into_iter().find(|v| v.id == i.version_id).ok_or_else(changed)?;
        if version.instructions == seen.current {
            return Err(changed());
        }
        workspace_rules::validate(&seen.current)?;
        workspace_rules::validate(&version.instructions)?;
        let patch = AgentUpdate {
            id: i.id,
            instructions: Some(version.instructions),
            expected_instructions: Some(seen.current),
            ..AgentUpdate::default()
        };
        let updated = apply_update(tx, agent, patch, None, true)?;
        // A resumed provider session may still contain the replaced instructions.
        tx.emit(NewEvent::new(ws, "agents", RESTORED, &updated.id, json!({})))?;
        Ok(updated)
    })
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("agents.instruction_history", "Review earlier agent instructions").ui_only().owner_only(),
        |c: Ctx, i: ById| async move {
            let ws = owner(&c)?;
            c.read(|db| {
                let snapshot = db.unchecked_transaction()?;
                let agent = in_workspace(&snapshot, ws, &i.id)?;
                workspace_rules::validate(&agent.profile.instructions)?;
                history(&snapshot, &agent)
            })
        },
    );
    s.ops.add(
        Op::new(Effect::Admin, "agents.restore_instructions", "Restore earlier agent instructions")
            .ui_only()
            .owner_only()
            .facts(|v| Facts {
                object_id: v["id"].as_str().map(Into::into),
                content: v["revision"].as_str().map(Into::into),
                ..Default::default()
            }),
        |c: Ctx, i: RestoreInstructions| async move { restore(&c, i) },
    );
}
