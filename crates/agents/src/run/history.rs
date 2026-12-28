use super::{OPEN, Run, RunState, load, told};
use chausar_kernel::op::Registry;
use chausar_kernel::{Ctx, Error, Ms, Op, Result};
use rusqlite::{OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct RunsList {
    pub conversation_id: Option<String>,
    pub agent_id: Option<String>,
    pub task_id: Option<String>,
    pub parent_run_id: Option<String>,
    pub state: Option<RunState>,
    /// Only runs still in progress or waiting.
    pub open: bool,
    /// Include runs last updated at or after this instant, in Unix milliseconds.
    pub updated_from: Option<Ms>,
    /// Include runs last updated strictly before this instant, in Unix milliseconds.
    pub updated_before: Option<Ms>,
    /// Continue after this run in newest-first order, including timestamp ties.
    pub before_id: Option<String>,
    pub limit: Option<u32>,
}

pub(super) fn register(ops: &mut Registry) {
    ops.add(
        Op::read("runs.list", "List what agents are doing")
            .describe("What agents are doing or did, newest first."),
        |c: Ctx, input: RunsList| async move { read(&c, input) },
    );
}

fn read(c: &Ctx, input: RunsList) -> Result<Vec<Run>> {
    let ws = c.workspace()?;
    c.read(|db| {
        let before = match input.before_id.as_deref() {
            None => None,
            Some(id) => Some(
                db.query_row(
                    "SELECT created_at FROM runs WHERE workspace_id=? AND id=?",
                    params![ws, id],
                    |r| r.get::<_, Ms>(0),
                )
                .optional()?
                .ok_or_else(|| Error::not_found("run", id))?,
            ),
        };
        // Page by creation time so updating a run cannot move the cursor itself.
        let mut query = db.prepare_cached(&format!(
            "SELECT * FROM runs WHERE workspace_id=?1 AND (?2 IS NULL OR conversation_id=?2)
             AND (?3 IS NULL OR agent_id=?3) AND (?4 IS NULL OR task_id=?4)
             AND (?5 IS NULL OR parent_run_id=?5) AND (?6 IS NULL OR state=?6)
             AND (?7=0 OR state IN {OPEN}) AND (?8 IS NULL OR (created_at,id)<(?8,?9))
             AND (?10 IS NULL OR updated_at>=?10) AND (?11 IS NULL OR updated_at<?11)
             ORDER BY created_at DESC,id DESC"
        ))?;
        let mut rows = query.query(params![
            ws,
            input.conversation_id,
            input.agent_id,
            input.task_id,
            input.parent_run_id,
            input.state.map(RunState::as_str),
            input.open,
            before,
            input.before_id,
            input.updated_from,
            input.updated_before,
        ])?;
        let limit = input.limit.unwrap_or(100).clamp(1, 500) as usize;
        let mut runs = Vec::new();
        while let Some(row) = rows.next()? {
            let chat: String = row.get("conversation_id")?;
            if !c.k.reader_can_see(db, &c.actor, &chat)? {
                continue;
            }
            let mut run = load(row)?;
            told(db, &mut run)?;
            if c.list_item_visible(&run)? {
                runs.push(run);
                if runs.len() == limit {
                    break;
                }
            }
        }
        Ok(runs)
    })
}
