//! The agent's retained note count and the workspace's limits for saved and recalled text.
use super::{Memory, MemorySave, Saver, Target, load, store};
use chausar_kernel::{Actor, Code, Ctx, Effect, Error, NewEvent, Op, Result, Setup, Tx, base};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Deserialize, JsonSchema)]
struct MemoryAllowanceFor {
    agent_id: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct MemoryLimitChange {
    agent_id: String,
    /// None removes the limit. Zero stops additions.
    limit: Option<u32>,
    previous: Option<u32>,
    lengths: Option<MemoryLengthChange>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct MemoryLengthChange {
    previous: MemoryLengths,
    limits: MemoryLengths,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct MemoryLengths {
    note_chars: u32,
    pub(super) recall_chars: u32,
}

impl Default for MemoryLengths {
    fn default() -> Self {
        Self { note_chars: 2000, recall_chars: 4000 }
    }
}

#[derive(Deserialize, JsonSchema)]
struct MemoryBudgetPage {
    agent_id: String,
    offset: u32,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct PrivateMemoryDraft {
    agent_id: String,
    text: String,
}

#[derive(Serialize, JsonSchema)]
struct MemoryBudget {
    limit: Option<u32>,
    retained: u32,
    private: u32,
    lengths: MemoryLengths,
}

fn owner(c: &Ctx) -> Result<&str> {
    if c.actor != Actor::Owner || c.approval().is_some() || c.model_request().is_some() {
        return Err(Error::new(Code::Denied, "Only the owner can manage an agent’s memory limit."));
    }
    c.workspace()
}

fn limit(db: &Connection, ws: &str, id: &str) -> Result<Option<u32>> {
    db.query_row("SELECT memory_limit FROM agents WHERE workspace_id=? AND id=?", [ws, id], |r| r.get(0))
        .optional()?
        .ok_or_else(|| Error::not_found("agent", id))
}

fn lengths_key(ws: &str) -> String {
    // The generic settings operations reserve this namespace for dedicated operations.
    format!("experiments.memory.lengths.{ws}")
}

pub(super) fn lengths(db: &Connection, ws: &str) -> Result<MemoryLengths> {
    Ok(base::setting(db, &lengths_key(ws))?.map(serde_json::from_value).transpose()?.unwrap_or_default())
}

pub(super) fn check_text(db: &Connection, ws: &str, text: &str, previous: Option<&str>) -> Result<()> {
    let cap = lengths(db, ws)?.note_chars as usize;
    // A tighter allowance never takes away the ability to correct or shorten an existing note.
    let allowed = cap.max(previous.map_or(0, |text| text.chars().count()));
    if text.chars().count() > allowed {
        return Err(Error::invalid("That is too long to remember.")
            .recovery("Save it as a file, and remember where it is."));
    }
    Ok(())
}

fn counts(db: &Connection, ws: &str, id: &str) -> Result<MemoryBudget> {
    let limit = limit(db, ws, id)?;
    let lengths = lengths(db, ws)?;
    Ok(db.query_row(
        "SELECT count(*),count(agent_id) FROM memories
         WHERE workspace_id=? AND coalesce(agent_id,saved_by_agent)=?",
        [ws, id],
        |r| Ok(MemoryBudget { limit, retained: r.get(0)?, private: r.get(1)?, lengths }),
    )?)
}

/// Called after deduplication, before insertion, under the same write transaction.
/// A full budget must not change any existing fact, even when learning skips an error.
pub(super) fn room(tx: &Tx, ws: &str, agent: &str) -> Result<()> {
    if let Some(cap) = limit(tx, ws, agent)? {
        let count: u32 = tx.query_row(
            "SELECT count(*) FROM memories WHERE workspace_id=? AND coalesce(agent_id,saved_by_agent)=?",
            [ws, agent],
            |r| r.get(0),
        )?;
        if count >= cap {
            return Err(Error::new(Code::NotAllowedNow, "This agent’s memory limit has been reached.")
                .recovery("Ask the owner to review saved notes or raise the limit. Do not try to save this note again."));
        }
    }
    Ok(())
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("memory.budget", "See an agent’s memory limit").ui_only(),
        |c: Ctx, i: MemoryAllowanceFor| async move {
            let ws = owner(&c)?;
            c.read(|db| counts(db, ws, &i.agent_id))
        },
    );
    s.ops.add(
        Op::new(Effect::Admin, "memory.set_budget", "Set an agent’s memory limit").ui_only(),
        |c: Ctx, i: MemoryLimitChange| async move {
            let ws = owner(&c)?;
            if i.limit.is_some_and(|n| n > 1_000_000) {
                return Err(Error::invalid("Choose a memory limit from zero to one million."));
            }
            c.write(|tx| {
                if limit(tx, ws, &i.agent_id)? != i.previous {
                    return Err(Error::conflict("The memory limit changed. Reopen it before saving."));
                }
                if let Some(change) = i.lengths {
                    if !(1..=16_000).contains(&change.limits.note_chars) || change.limits.recall_chars > 6_000
                    {
                        return Err(Error::invalid(
                            "Choose 1 to 16,000 characters per note and 0 to 6,000 per reply.",
                        ));
                    }
                    if lengths(tx, ws)? != change.previous {
                        return Err(Error::conflict("The memory limit changed. Reopen it before saving."));
                    }
                    tx.execute(
                        "INSERT INTO settings(key,value,updated_at) VALUES(?,?,?)
                         ON CONFLICT(key) DO UPDATE SET value=excluded.value, updated_at=excluded.updated_at",
                        params![lengths_key(ws), serde_json::to_string(&change.limits)?, tx.now],
                    )?;
                }
                if i.limit != i.previous {
                    tx.execute(
                        "UPDATE agents SET memory_limit=? WHERE workspace_id=? AND id=?",
                        params![i.limit, ws, i.agent_id],
                    )?;
                }
                tx.emit(NewEvent::new(ws, "memories", "limit", &i.agent_id, json!({})))?;
                counts(tx, ws, &i.agent_id)
            })
        },
    );
    s.ops.add(
        Op::read("memory.budget_notes", "Review notes counted toward an agent’s limit").ui_only(),
        |c: Ctx, i: MemoryBudgetPage| async move {
            let ws = owner(&c)?;
            c.read(|db| {
                limit(db, ws, &i.agent_id)?;
                let mut q = db.prepare_cached(
                    "SELECT * FROM memories WHERE workspace_id=? AND coalesce(agent_id,saved_by_agent)=?
                     ORDER BY seq DESC LIMIT 40 OFFSET ?",
                )?;
                let rows = q.query_map(params![ws, i.agent_id, i.offset], load)?;
                Ok(rows.collect::<rusqlite::Result<Vec<Memory>>>()?)
            })
        },
    );
    s.ops.add(
        Op::write("memory.add_private", "Add a private note for an agent").ui_only(),
        |c: Ctx, i: PrivateMemoryDraft| async move {
            let ws = owner(&c)?;
            c.write(|tx| {
                store(
                    tx,
                    ws,
                    MemorySave { text: i.text, private: true, ..Default::default() },
                    &Saver { actor: &c.actor, conversation_id: None, run_id: None },
                    Target::Private(&i.agent_id),
                )
            })
        },
    );
}
