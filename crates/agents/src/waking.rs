//! What would start in a workspace that arrived asleep, and what switching it on does here.
//! Agents free to act without asking go to Prepare unless the owner keeps them as they were.

use chausar_kernel::hold::{Keep, Otherwise, Waking, WakingKind};
use chausar_kernel::rusqlite::{self, Connection, params};
use chausar_kernel::{NewJob, Result, Tx};
use serde_json::json;

fn item(
    id: String,
    kind: WakingKind,
    title: String,
    detail: &str,
    next_at: Option<i64>,
    otherwise: Otherwise,
) -> Waking {
    Waking { id, kind, title, detail: detail.into(), next_at, otherwise }
}

pub(super) fn pause(tx: &Tx, ws: &str) -> Result<u32> {
    use crate::run::{self, OPEN};

    crate::queue::channel_routing::automatic::pause(tx, ws)?;
    // Ending one run can give another conversation the floor. Freeze even
    // queues without an active run before ending any parent or child.
    let mut q = tx.prepare(
        "SELECT DISTINCT conversation_id FROM queued_messages
         WHERE workspace_id=? AND state IN ('waiting','held')",
    )?;
    let chats = q.query_map([ws], |r| r.get::<_, String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
    for chat in chats {
        crate::queue::after_stop(tx, ws, &chat)?;
    }
    let runs = run::many(tx, &format!("workspace_id=? AND state IN {OPEN}"), [ws])?;
    let stopped = run::flow::stop_all(tx, runs, "Workspace paused", true)?;
    Ok(stopped.len() as u32)
}

pub fn waking(c: &Connection, ws: &str) -> Result<Vec<Waking>> {
    let mut out = vec![];
    let mut q = c.prepare(
        "SELECT id, name, json_extract(profile,'$.autonomy') FROM agents
         WHERE workspace_id=? AND json_extract(profile,'$.autonomy') IN ('within_limits','autonomous') ORDER BY name",
    )?;
    for r in
        q.query_map([ws], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)))?
    {
        let (id, name, level) = r?;
        let detail = if level == "autonomous" {
            "It runs its mandate and asks only before spending, deleting or taking new permissions."
        } else {
            "It acts outside Chausar wherever a rule allows it, without asking."
        };
        out.push(item(
            format!("agents:agent:{id}"),
            WakingKind::Agent,
            format!("{name} may act without asking"),
            detail,
            None,
            Otherwise::Prepare,
        ));
    }
    let mut q = c.prepare(
        "SELECT id, title FROM runs WHERE workspace_id=? AND state IN ('queued','working','waiting','checking') ORDER BY created_at",
    )?;
    for r in q.query_map([ws], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
        let (id, title) = r?;
        out.push(item(
            format!("agents:run:{id}"),
            WakingKind::Agent,
            format!("Work under way: {title}"),
            "An agent goes on with it by itself.",
            None,
            Otherwise::AsShown,
        ));
    }
    let mut q = c.prepare(
        "SELECT id, title, due_at FROM tasks WHERE workspace_id=? AND due_at IS NOT NULL AND agent_id IS NOT NULL AND state IN ('todo','waiting')
         AND NOT EXISTS (SELECT 1 FROM task_set_aside p WHERE p.id=tasks.id AND p.state='archived') ORDER BY due_at",
    )?;
    for r in
        q.query_map([ws], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?)))?
    {
        let (id, title, due) = r?;
        out.push(item(
            format!("agents:task:{id}"),
            WakingKind::Schedule,
            format!("Task: {title}"),
            "An agent starts on it when it is due.",
            Some(due),
            Otherwise::AsShown,
        ));
    }
    let waiting: i64 = c.query_row(
        "SELECT count(*) FROM queued_messages WHERE workspace_id=? AND state='waiting'",
        [ws],
        |r| r.get(0),
    )?;
    if waiting > 0 {
        let title = if waiting == 1 {
            "1 message waiting for an agent".to_string()
        } else {
            format!("{waiting} messages waiting for an agent")
        };
        out.push(item(
            "agents:queued:all".into(),
            WakingKind::Message,
            title,
            "The agent answers them by itself.",
            None,
            Otherwise::AsShown,
        ));
    }
    Ok(out)
}

pub fn wake(tx: &Tx, ws: &str, keep: &Keep) -> Result<()> {
    // A workspace moved back to this engine could have an earlier local grant.
    crate::background_review::invalidate(tx, ws, None)?;
    let free: Vec<String> = {
        let mut q = tx.prepare(
            "SELECT id FROM agents WHERE workspace_id=? AND json_extract(profile,'$.autonomy') IN ('within_limits','autonomous')",
        )?;
        q.query_map([ws], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?
    };
    for id in free.iter().filter(|id| !keep.keeps(&format!("agents:agent:{id}"))) {
        tx.execute(
            "UPDATE agents SET profile=json_set(profile,'$.autonomy','prepare'), updated_at=? WHERE id=?",
            params![tx.now, id],
        )?;
    }
    // Reminders for tasks due: a file brings no queued work, so they are lined up again.
    let due: Vec<(String, i64)> = {
        let mut q = tx.prepare("SELECT id, due_at FROM tasks WHERE workspace_id=? AND due_at IS NOT NULL AND state IN ('todo','waiting')")?;
        q.query_map([ws], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?
    };
    for (id, at) in due {
        tx.enqueue(
            NewJob::new(ws, "agents.task_due", json!({ "id": id, "at": at }))
                .at(at)
                .dedupe(format!("due:{id}:{at}")),
        )?;
    }
    crate::conversation::room_digest::recover(tx, ws)?;
    crate::task::set_aside::schedule(tx, ws)
}
