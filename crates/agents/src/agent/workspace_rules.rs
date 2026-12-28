//! Files are drafts until the owner applies a reviewed revision to the existing profile.

use super::{Agent, AgentState, AgentUpdate, agent_dir_parts, in_workspace, update};
use chausar_kernel::{Actor, Code, Ctx, Effect, Error, NewEvent, Op, Result, Setup, base};
use chausar_providers::workspace_rules::{self as disk, RulesFile};
use rusqlite::{Connection, params};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;

const APPLIED: &str = "workspace_rules_applied";

/// A local generation for the reviewed profile text and the server-wide guidance: a provider
/// session begun under older words is not resumed. Prompt assembly never opens the file.
pub(crate) fn applied_revision(db: &Connection, agent: &str) -> Result<i64> {
    Ok(db.query_row(
        "SELECT max(
           coalesce((SELECT seq FROM events WHERE entity_id=?1 AND topic='agents' AND kind IN (?2,?3)
             ORDER BY seq DESC LIMIT 1),0),
           coalesce((SELECT seq FROM events WHERE entity_id=?4 AND topic='settings' AND kind='updated'
             ORDER BY seq DESC LIMIT 1),0))",
        params![agent, APPLIED, super::instruction_history::RESTORED, base::SERVER_GUIDANCE],
        |r| r.get(0),
    )?)
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ReadRules {
    id: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SaveRules {
    id: String,
    expected: String,
    text: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ApplyRules {
    id: String,
    /// The exact disk revision shown to the owner.
    expected: String,
    /// The profile text shown alongside it, including an empty text.
    expected_instructions: String,
}

fn owner(c: &Ctx) -> Result<&str> {
    if c.actor != Actor::Owner || c.approval().is_some() {
        return Err(Error::new(Code::Denied, "Only the owner can manage workspace instruction files."));
    }
    c.workspace()
}

fn available(a: &Agent) -> Result<[&str; 4]> {
    if a.state == AgentState::Archived {
        return Err(Error::new(
            Code::NotAllowedNow,
            "Restore this agent before editing its workspace instructions.",
        ));
    }
    agent_dir_parts(a)
}

pub(super) fn validate(text: &str) -> Result<()> {
    if text.len() > disk::LIMIT {
        return Err(Error::invalid("Choose a text file up to 64 KB."));
    }
    if !crate::redact::safe_to_share(text)
        || text.chars().any(|c| c.is_control() && !matches!(c, '\t' | '\n' | '\r'))
    {
        return Err(Error::invalid("Use plain text without hidden controls, passwords or keys."));
    }
    Ok(())
}

fn read(c: &Ctx, agent: &Agent) -> Result<RulesFile> {
    let file = disk::read(c.k.home().root(), available(agent)?)?;
    validate(&file.text)?;
    Ok(file)
}

pub(super) fn register(s: &mut Setup) {
    if !disk::SUPPORTED {
        return;
    }
    s.ops.add(
        Op::read("agents.workspace_rules", "Read workspace instructions").ui_only(),
        |c: Ctx, i: ReadRules| async move {
            let ws = owner(&c)?;
            c.read(|db| read(&c, &in_workspace(db, ws, &i.id)?))
        },
    );
    s.ops.add(
        Op::new(Effect::Admin, "agents.save_workspace_rules", "Save workspace instructions").ui_only(),
        |c: Ctx, i: SaveRules| async move {
            let ws = owner(&c)?;
            validate(&i.text)?;
            // Serialize file publication with assignment and agent archival. The disk revision
            // still protects the edit from changes made outside this engine.
            c.write(|tx| {
                let a = in_workspace(tx, ws, &i.id)?;
                let file = disk::save(c.k.home().root(), available(&a)?, &i.expected, &i.text)?;
                validate(&file.text)?;
                Ok(file)
            })
        },
    );
    s.ops.add(
        Op::new(Effect::Admin, "agents.apply_workspace_rules", "Apply workspace instructions to an agent")
            .ui_only(),
        |c: Ctx, i: ApplyRules| async move {
            let ws = owner(&c)?;
            c.write(|tx| {
                let a = in_workspace(tx, ws, &i.id)?;
                let file = read(&c, &a)?;
                if !file.exists || file.revision != i.expected {
                    return Err(Error::conflict(
                        "The workspace instruction file changed. Reload it to review the latest version.",
                    ));
                }
                let updated = update(
                    tx,
                    ws,
                    AgentUpdate {
                        id: a.id,
                        instructions: Some(file.text),
                        expected_instructions: Some(i.expected_instructions),
                        ..AgentUpdate::default()
                    },
                    None,
                )?;
                if updated.profile.instructions != a.profile.instructions {
                    tx.emit(NewEvent::new(ws, "agents", APPLIED, &updated.id, json!({})))?;
                }
                Ok(updated)
            })
        },
    );
}
