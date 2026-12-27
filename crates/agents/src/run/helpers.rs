//! A bounded overview of work passed between Chausar agents. Read the same durable
//! records as the run panel. A provider's internal helpers are not separate runs.
use super::{OPEN, RunState, live::Live};
use crate::{conversation, hand::Hand};
use chausar_kernel::{Ctx, Ms, Op, Result, Setup, enum_col};
use rusqlite::{Connection, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Deserialize, JsonSchema)]
#[serde(tag = "scope", rename_all = "snake_case")]
enum HelperScope {
    Run { id: String },
    Chat { id: String },
    Active { offset: u32 },
}

#[derive(Serialize, JsonSchema)]
struct HelperPage {
    groups: Vec<Vec<HelperJob>>,
    more: bool,
}

#[derive(Serialize, JsonSchema)]
struct HelperJob {
    id: String,
    parent_run_id: Option<String>,
    agent_id: String,
    conversation_id: String,
    task_id: Option<String>,
    title: String,
    state: RunState,
    turn: u32,
    started_at: Option<Ms>,
    ended_at: Option<Ms>,
    step: Option<String>,
    preview: Option<String>,
    can_guide: bool,
    latest_message: Option<String>,
    message_turn: Option<u32>,
}

// Only the top-level row names a group. If a parent was removed, never offer
// control of its orphaned children as if they belonged to another group.
fn roots(db: &Connection, ws: &str, scope: &HelperScope) -> Result<(Vec<String>, bool)> {
    let mut ids = match scope {
        HelperScope::Run { id } => vec![super::in_workspace(db, ws, id)?.root_run_id],
        HelperScope::Chat { id } => {
            let chat = conversation::in_workspace(db, ws, id)?;
            let sql = if chat.active.is_empty() {
                "SELECT root_run_id FROM runs WHERE workspace_id=? AND conversation_id=? ORDER BY created_at DESC,id DESC LIMIT 1".into()
            } else {
                format!(
                    "SELECT DISTINCT root_run_id FROM runs WHERE workspace_id=? AND conversation_id=? AND state IN {OPEN} ORDER BY root_run_id"
                )
            };
            db.prepare_cached(&sql)?
                .query_map(params![ws, id], |r| r.get(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?
        }
        HelperScope::Active { offset } => {
            let mut q=db.prepare_cached(&format!(
                "SELECT r.root_run_id FROM runs r
                WHERE r.workspace_id=?1 AND r.state IN {OPEN}
                 AND EXISTS(SELECT 1 FROM runs child WHERE child.workspace_id=?1 AND child.parent_run_id=r.root_run_id)
                GROUP BY r.root_run_id ORDER BY max(r.created_at) DESC, r.root_run_id DESC LIMIT 5 OFFSET ?2"
            ))?;
            q.query_map(params![ws, offset], |r| r.get(0))?.collect::<rusqlite::Result<Vec<_>>>()?
        }
    };
    let more = matches!(scope, HelperScope::Active { .. }) && ids.len() > 4;
    if more {
        ids.truncate(4);
    }
    Ok((ids, more))
}

fn helpers(c: &Ctx, scope: HelperScope) -> Result<HelperPage> {
    let ws = c.workspace()?;
    let live = c.k.ext::<Live>();
    c.read(|db|{
        let (ids,more)=roots(db,ws,&scope)?;
        let mut groups=vec![];
        let mut q=db.prepare_cached(
            "WITH RECURSIVE family(id) AS (
              SELECT id FROM runs WHERE workspace_id=?1 AND id=?2 AND root_run_id=?2 AND parent_run_id IS NULL
              UNION SELECT child.id FROM runs child JOIN family f ON child.parent_run_id=f.id
                WHERE child.workspace_id=?1 AND child.root_run_id=?2
             )
             SELECT r.id,r.parent_run_id,r.agent_id,r.conversation_id,r.task_id,r.title,r.state,r.turn,r.started_at,r.ended_at,
                substr(CASE WHEN r.state='waiting' THEN (SELECT title FROM run_waits WHERE run_id=r.id AND state='open' ORDER BY created_at,id LIMIT 1)
                       WHEN r.state='working' THEN (SELECT json_extract(value,'$.text') FROM json_each(r.plan) WHERE json_extract(value,'$.state')='active' LIMIT 1)
                       END,1,240) AS step,
                substr(CASE WHEN r.state='done' THEN r.result WHEN r.state IN ('blocked','failed','over_budget') THEN coalesce(r.stuck,json_extract(r.error,'$.message')) END,1,240) AS preview,
                m.ref AS latest_message,m.turn AS message_turn
             FROM family f JOIN runs r ON r.id=f.id
             LEFT JOIN run_inputs m ON m.id=(SELECT i.id FROM run_inputs i WHERE i.run_id=f.id AND i.kind='message' AND i.ref IS NOT NULL ORDER BY i.id DESC LIMIT 1)
             ORDER BY r.depth,r.created_at,r.id"
        )?;
        for root in ids{
            let mut group=vec![];
            let mut rows=q.query(params![ws,root])?;
            while let Some(r)=rows.next()? {
                let id:String=r.get("id")?;
                let turn:u32=r.get("turn")?;
                let state:RunState=enum_col(r,"state")?;
                let can_guide=state==RunState::Working && id!=root && live.as_ref().is_some_and(|l|l.steerable(&id,turn))
                    && !Hand::of(db,&c.actor)?.is_below(&super::get(db,&id)?) && guide_allowed(db,ws,&id)?;
                group.push(HelperJob{
                    id,turn,state,can_guide,parent_run_id:r.get("parent_run_id")?,agent_id:r.get("agent_id")?,conversation_id:r.get("conversation_id")?,
                    task_id:r.get("task_id")?,title:r.get("title")?,started_at:r.get("started_at")?,ended_at:r.get("ended_at")?,
                    step:r.get("step")?,preview:r.get("preview")?,latest_message:r.get("latest_message")?,message_turn:r.get("message_turn")?,
                });
            }
            if group.len()>1 {groups.push(group);}
        }
        Ok(HelperPage{groups,more})
    })
}

pub(crate) fn guide_allowed(db: &Connection, ws: &str, id: &str) -> Result<bool> {
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM runs r
          JOIN tasks t ON t.id=r.task_id AND t.workspace_id=r.workspace_id AND t.run_id=r.id AND t.agent_id=r.agent_id
          JOIN agents a ON a.id=r.agent_id AND a.workspace_id=r.workspace_id
          JOIN conversations c ON c.id=r.conversation_id AND c.workspace_id=r.workspace_id
          JOIN conversation_agents seat ON seat.conversation_id=c.id AND seat.agent_id=a.id
          WHERE r.workspace_id=? AND r.id=? AND r.kind='task' AND r.parent_run_id IS NOT NULL
          AND r.state='working' AND t.state='working' AND c.kind='work' AND c.state='open' AND a.state='active' AND a.hidden=0)",
        params![ws,id], |r|r.get(0))?)
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("runs.helpers", "Work shared between agents").ui_only(),
        |c: Ctx, i: HelperScope| async move { helpers(&c, i) },
    );
}
