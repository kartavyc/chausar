//! Only the next step and the way back. A task panel should not download briefs,
//! answers, evidence or another conversation to display a list of related work.
use super::{TaskState, in_workspace};
use crate::conversation;
use chausar_kernel::{Actor, Ctx, Error, Op, Result, Setup, enum_col};
use rusqlite::{OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Deserialize, JsonSchema)]
struct TaskFollowUpsQuery {
    id: String,
    #[serde(default)]
    offset: u32,
}

#[derive(Serialize, JsonSchema)]
struct TaskFollowUps {
    parent_id: Option<String>,
    items: Vec<TaskFollowUp>,
    more: bool,
}

#[derive(Serialize, JsonSchema)]
struct TaskFollowUp {
    id: String,
    title: String,
    agent_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    person_key: Option<String>,
    state: TaskState,
}

// Archiving a chat or changing a task's agent does not remove it from Work.
// Require the same original room in both directions. Never follow an agent's
// delegation chain or turn an unrelated subtask into a reviewed follow-up.
const LINK: &str = "
    FROM tasks p JOIN tasks t ON t.parent_id=p.id AND t.id<>p.id AND t.workspace_id=p.workspace_id
    WHERE p.workspace_id=?1 AND t.origin='follow-up'
      AND CASE WHEN json_extract(p.about,'$.type')='conversation'
        THEN json_extract(t.about,'$.type')='conversation'
          AND json_extract(t.about,'$.id')=json_extract(p.about,'$.id')
          AND EXISTS (SELECT 1 FROM conversations c WHERE c.id=json_extract(p.about,'$.id') AND c.workspace_id=p.workspace_id)
        ELSE t.about IS NULL END";

fn related(c: &Ctx, i: TaskFollowUpsQuery) -> Result<TaskFollowUps> {
    let ws = c.workspace()?;
    if !matches!(c.actor, Actor::Owner | Actor::Person { .. }) {
        return Err(Error::not_found("task", &i.id));
    }
    c.read(|db| {
        let tx = db.unchecked_transaction()?;
        conversation::reader(c, &tx)?;
        let task = in_workspace(&tx, ws, &i.id)?;
        let parent_id = if task.parent_id.is_some() && task.origin == "follow-up" {
            tx.query_row(&format!("SELECT p.id {LINK} AND t.id=?2"), params![ws, i.id], |r| r.get(0))
                .optional()?
        } else {
            None
        };
        let mut q = tx.prepare_cached(&format!(
            "SELECT t.id,t.title,t.agent_id,t.state,
                (SELECT person_key FROM task_people a WHERE a.task_id=t.id) {LINK} AND p.id=?2
             ORDER BY t.state IN ('stuck','failed') DESC,t.state IN ('done','cancelled'),
                t.updated_at DESC,t.id DESC LIMIT 9 OFFSET ?3"
        ))?;
        let mut rows = q.query(params![ws, i.id, i.offset])?;
        let mut items = vec![];
        while let Some(row) = rows.next()? {
            if items.len() == 8 {
                return Ok(TaskFollowUps { parent_id, items, more: true });
            }
            items.push(TaskFollowUp {
                id: row.get(0)?,
                title: row.get(1)?,
                agent_id: row.get(2)?,
                state: enum_col(row, "state")?,
                person_key: row.get(4)?,
            });
        }
        Ok(TaskFollowUps { parent_id, items, more: false })
    })
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("tasks.follow_ups", "Follow-ups to a task").ui_only(),
        |c: Ctx, i: TaskFollowUpsQuery| async move { related(&c, i) },
    );
}
