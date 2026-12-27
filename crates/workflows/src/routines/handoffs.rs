//! Explain the steps of the workflow that actually ran, even after a later
//! publication. A failed run can stop before downstream step rows exist.
use super::Log;
use crate::def::Kind;
use crate::engine::store;
use chausar_kernel::{Result, rusqlite::Connection};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct RoutineHandoff {
    pub run_id: String,
    pub node_id: String,
    pub title: String,
    pub iter: String,
    pub reason: HandoffReason,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum HandoffReason {
    Failed,
    PathNotTaken,
    EarlierFailure,
    Stopped,
    Interrupted,
}

pub(super) fn explain(db: &Connection, entry: &mut Log) -> Result<()> {
    let Some(root) = &entry.run_id else { return Ok(()) };
    // Follow existing parent links using the step and child indices. Fetch
    // neither step outputs nor agent messages to explain a missed handoff.
    let mut runs = db.prepare_cached(
        "WITH RECURSIVE tree(id,workspace_id) AS (
          SELECT w.id,w.workspace_id FROM workflow_runs w JOIN routines r
          ON r.id=w.routine_id AND r.workspace_id=w.workspace_id WHERE w.id=?1 AND r.id=?2
          UNION ALL
          SELECT child.id,child.workspace_id FROM tree t JOIN workflow_steps s ON s.run_id=t.id
          JOIN workflow_runs child ON child.parent_step_id=s.id
          WHERE child.workspace_id=t.workspace_id AND s.workspace_id=t.workspace_id AND child.root_run_id=?1
        ) SELECT w.id,w.hash,w.error->>'$.node_id',w.error->>'$.message'
          FROM tree JOIN workflow_runs w ON w.id=tree.id WHERE w.id<>?1 ORDER BY w.rowid",
    )?;
    let mut steps = db.prepare_cached(
        "SELECT node_id,iter,state,error->>'$.message',started_at IS NOT NULL
         FROM workflow_steps WHERE run_id=? AND kind='agent' ORDER BY rowid",
    )?;
    let children = runs.query_map([root, &entry.routine_id], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, Option<String>>(2)?,
            row.get::<_, Option<String>>(3)?,
        ))
    })?;
    for child in children {
        let (run_id, hash, failure, why) = child?;
        let plan = store::plan(db, &hash)?;
        let mut reached = std::collections::HashSet::new();
        let row = |node: &crate::def::Node, iter, reason, note| RoutineHandoff {
            run_id: run_id.clone(),
            node_id: node.id.clone(),
            title: if node.title.trim().is_empty() { node.id.clone() } else { node.title.clone() },
            iter,
            reason,
            note,
        };
        let mut rows = steps.query([&run_id])?;
        while let Some(s) = rows.next()? {
            let id: String = s.get(0)?;
            let Some(node) = plan.def.node(&id) else { continue };
            reached.insert(id);
            let (reason, note) = match s.get::<_, String>(2)?.as_str() {
                "failed" => (HandoffReason::Failed, s.get::<_, Option<String>>(3)?),
                "skipped" => (HandoffReason::PathNotTaken, None),
                "stopped" if s.get::<_, bool>(4)? => (HandoffReason::Interrupted, why.clone()),
                "stopped" => (HandoffReason::Stopped, why.clone()),
                _ => continue,
            };
            entry.handoffs.push(row(node, s.get(1)?, reason, note));
        }
        if let Some(i) = failure.as_deref().and_then(|id| plan.find(id)) {
            let blocked = plan.after(i);
            for (index, node) in plan.def.nodes.iter().enumerate() {
                if node.kind == Kind::Agent && blocked.contains(&index) && !reached.contains(&node.id) {
                    entry.handoffs.push(row(node, String::new(), HandoffReason::EarlierFailure, why.clone()));
                }
            }
        }
    }
    Ok(())
}
