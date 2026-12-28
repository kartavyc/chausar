//! Search the whole board before taking a page. Don't hide today's work behind completed history.
use super::set_aside::{IS_ARCHIVED, IS_OFF_BOARD, IS_SET_ASIDE};
use super::{Task, load};
use chausar_kernel::{Ctx, Op, Setup};
use rusqlite::params;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Default, Deserialize, JsonSchema)]
#[serde(default)]
struct TaskBoard {
    search: String,
    focus: TaskFocus,
    agent_id: Option<String>,
    conversation_id: Option<String>,
    offset: u32,
    /// Search tasks that were set aside, instead of the regular Work board.
    set_aside: bool,
    /// Only archived tasks, in this chat when one is named. They are left out otherwise.
    archived: bool,
}

#[derive(Default, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum TaskFocus {
    #[default]
    All,
    Open,
    Overdue,
    NeedsHelp,
    Unassigned,
    Mine,
    Finished,
}

#[derive(Serialize, JsonSchema)]
struct TaskPage {
    tasks: Vec<Task>,
    more: bool,
}

fn search(c: &Ctx, i: TaskBoard) -> chausar_kernel::Result<TaskPage> {
    let ws = c.workspace()?;
    let words = i.search.trim().to_lowercase();
    let now = c.k.now();
    let mine = matches!(i.focus, TaskFocus::Mine);
    let filter = match i.focus {
        TaskFocus::All => "1",
        TaskFocus::Open => "state NOT IN ('done','cancelled')",
        TaskFocus::Overdue => "state NOT IN ('done','cancelled') AND due_at<=?5",
        TaskFocus::NeedsHelp => "state IN ('stuck','failed')",
        TaskFocus::Unassigned => {
            "state NOT IN ('done','cancelled') AND agent_id IS NULL AND NOT EXISTS(SELECT 1 FROM task_people p WHERE p.task_id=t.id AND p.person_key IS NOT NULL)"
        }
        TaskFocus::Mine => "state NOT IN ('done','cancelled')",
        TaskFocus::Finished => "state IN ('done','cancelled')",
    };
    c.read(|db| {
            let key=if mine {
                let Some(k)=super::people::me(c,db,ws)? else {
                    return Ok(TaskPage{tasks:vec![],more:false});
                };
                Some(k)
            } else {None};
            let placement = if i.archived {
                IS_ARCHIVED.to_owned()
            } else if i.set_aside {
                IS_SET_ASIDE.to_owned()
            } else if i.conversation_id.is_none() {
                format!("NOT {IS_OFF_BOARD}")
            } else {
                // A chat keeps showing its quiet tasks.
                format!("NOT {IS_ARCHIVED}")
            };
            let mut q=db.prepare_cached(&format!(
                "SELECT * FROM tasks t WHERE workspace_id=?1 AND (?2 IS NULL OR agent_id=?2)
                AND (?6 IS NULL OR (json_extract(about,'$.type')='conversation' AND json_extract(about,'$.id')=?6))
                AND (?7 IS NULL OR id IN (SELECT task_id FROM task_people WHERE person_key=?7))
                AND {placement} AND {filter}
                AND (?3='' OR instr(lower(title||char(10)||brief||char(10)||coalesce(outcome,'')||char(10)||coalesce(result,'')||char(10)||coalesce(problem,'')),?3)>0
                   OR EXISTS (SELECT 1 FROM agents a WHERE a.id=t.agent_id AND a.workspace_id=t.workspace_id AND instr(lower(a.name),?3)>0))
                ORDER BY state IN ('done','cancelled'), CASE WHEN state IN ('done','cancelled') THEN ended_at END DESC,
                CASE WHEN due_at<=?5 THEN 0 ELSE 1 END, state IN ('stuck','failed') DESC,
                priority DESC, due_at IS NULL, due_at, position, created_at, id LIMIT 51 OFFSET ?4"
            ))?;
            let mut rows=q.query(params![ws,i.agent_id,words,i.offset,now,i.conversation_id,key])?;
            let mut tasks=vec![];
            while let Some(row)=rows.next()? {
                if tasks.len()==50 {
                    return Ok(TaskPage{tasks,more:true});
                }
                tasks.push(load(db,row)?);
            }
            Ok(TaskPage{tasks,more:false})
        })
}
pub(super) fn register(s: &mut Setup) {
    s.ops.add(Op::read("tasks.board", "Search all tasks").ui_only(), |c: Ctx, i: TaskBoard| async move {
        search(&c, i)
    });
}
