//! A path check belongs to the same agent as the recurring prompt. A new
//! selection learns its baseline on the first due tick, never in a preview.
use super::{OnlyIf, Routine, RoutineAction, RoutineBody, RoutineCheck};
use chausar_kernel::{Code, Error, Result, rusqlite::Connection};
use serde_json::Value;

impl RoutineBody {
    pub(super) fn file_watch(&self) -> Option<&RoutineCheck> {
        self.check.as_ref().filter(|c| c.op.as_deref().map(str::trim) == Some("files.watch_paths"))
    }

    pub(super) fn validate_file_watch(&self) -> Result<()> {
        let Some(c) = self.file_watch() else { return Ok(()) };
        if c.only_if != OnlyIf::Changed
            || c.script.is_some()
            || c.query.is_some()
            || c.mcp_event.is_some()
            || !c.relative_dates.is_empty()
            || c.look_at.is_some()
            || !c.filter.is_empty()
        {
            return Err(Error::invalid("Choose a change check without other conditions."));
        }
        if !self.is_check_in()
            || !matches!(&self.action, RoutineAction::Agent { agent_id: Some(id), .. }
                if !id.is_empty() && c.input.get("agent_id").and_then(Value::as_str) == Some(id.as_str()))
        {
            return Err(Error::invalid("Choose the same agent for the file check and its recurring prompt."));
        }
        Ok(())
    }
}

// The agent can be paused or removed while the scan is away from the database
// or while a queued run is waiting for a turn.
pub(super) fn standing(db: &Connection, r: &Routine, result: &Value) -> Result<()> {
    if r.body.file_watch().is_none() {
        return Ok(());
    }
    let dir = result["folder"].as_str().ok_or_else(super::changed)?;
    access(db, &r.workspace_id, &r.body, Some(dir))
}

pub(super) fn access(db: &Connection, ws: &str, body: &RoutineBody, folder: Option<&str>) -> Result<()> {
    let Some(c) = body.file_watch() else { return Ok(()) };
    let current: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM agents a JOIN workspaces w ON w.id=a.workspace_id
         WHERE a.id=?1 AND w.id=?2 AND a.state='active' AND w.state='active' AND (?3 IS NULL OR a.profile->>'$.dir'=?3))",
        chausar_kernel::rusqlite::params![
            c.input.get("agent_id").and_then(Value::as_str),
            ws,
            folder
        ],
        |row| row.get(0),
    )?;
    if !current {
        return Err(Error::new(Code::Denied, "The agent’s working folder is unavailable.")
            .recovery("Check the agent and its folder, then resume the routine."));
    }
    Ok(())
}
