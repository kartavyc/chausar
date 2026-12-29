//! Evidence for an occurrence, including a check that never started a run.
//! The caller cannot supply an identity, a schedule snapshot or a parent run.
use super::Routine;
use crate::def::CatchUp;
use crate::engine::origin::{self, WorkflowStartHost};
use crate::engine::store::{Run, Source};
use crate::schedule::Schedule;
use chausar_kernel::event::NewEvent;
use chausar_kernel::rusqlite::{self, Connection, OptionalExtension, Row, params};
use chausar_kernel::{Actor, Error, MINUTE, Ms, Result, Tx, db, enum_str};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "RoutineProvenance")]
pub struct Provenance {
    /// How a script was involved, independent of the authenticated caller and schedule.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub script: Option<RoutineScriptStart>,
    /// Authenticated caller, independent of the authors of the routine.
    pub by: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ends_at: Option<Ms>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub trial: bool,
    /// Only occurrences started with the owner's destination can offer a reply.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_hash: Option<String>,
    /// For an agent or workflow, the run that asked. Never a delivery key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caller_run_id: Option<String>,
    /// The original schedule with the effective time zone, only for a tick.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schedule: Option<Schedule>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub catch_up: Option<CatchUp>,
    /// Times covered by this decision, excluding an on-time start.
    #[serde(default)]
    pub missed: usize,
    /// The revision at admission. Never infer this from the current routine.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revision: Option<String>,
    /// An earlier occurrence of this same recurring timer was still open.
    /// This is not the run of the skipped slot, which has no run of its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overlap_run_id: Option<String>,
    /// Delay from the latest due time to admission, for materially late timer runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub late_by_minutes: Option<i64>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RoutineScriptStart {
    /// The owner-authenticated local script transport made the request.
    Request,
    /// A scheduled check ran the approved script and followed its decision.
    Check,
}

impl Provenance {
    pub fn requested(actor: &Actor) -> Self {
        Self { by: actor.to_string(), caller_run_id: actor.run_id().map(String::from), ..Self::default() }
    }

    pub fn scheduled(r: &Routine, zone: &str, policy: CatchUp, missed: usize) -> Result<Self> {
        let mut schedule = r.body.schedule.clone();
        schedule.timezone = Some(schedule.zone(zone)?.name().into());
        Ok(Self {
            by: "system:routines".into(),
            schedule: Some(schedule),
            ends_at: r.body.ends_at,
            catch_up: Some(policy),
            missed,
            ..Self::default()
        })
    }

    pub fn source(&self) -> Source {
        if self.trial {
            Source::Test
        } else if self.schedule.is_some() {
            Source::Schedule
        } else if self.by.starts_with("agent:")
            || self.by == "system:routines" && self.caller_run_id.is_some()
        {
            Source::Agent
        } else if self.by.starts_with("workflow:") {
            Source::Workflow
        } else {
            Source::Manual
        }
    }

    pub fn log(
        &self,
        tx: &Tx,
        r: &Routine,
        due_at: Ms,
        outcome: LogOutcome,
        run: Option<&str>,
        failure: Option<&Error>,
    ) -> Result<()> {
        let note = match outcome {
            LogOutcome::Skipped => Some("The last one was still going.".to_string()),
            LogOutcome::Failed => failure.map(|e| e.message.clone()),
            _ => None,
        };
        let mut provenance = self.clone();
        if run.is_some()
            && self.schedule.as_ref().is_some_and(|s| s.at.is_none())
            && r.body.event_watch().is_none()
        {
            provenance.revision = Some(r.revision()?);
            // The scheduler already selected the latest slot, even across a long outage.
            let minutes = tx.now.saturating_sub(due_at) / MINUTE;
            if minutes >= 15 {
                provenance.late_by_minutes = Some(minutes);
            }
        }
        if run.is_some()
            && r.body.telegram_reply.is_some()
            && matches!(r.state, super::RoutineState::Active | super::RoutineState::Failing)
            && (self.source() == Source::Schedule || self.source() == Source::Manual && self.by == "owner")
        {
            provenance.reply_hash = Some(r.hash.clone());
        }
        tx.execute(
            "INSERT INTO routine_log(routine_id,due_at,at,outcome,source,run_id,note,provenance,recovery)
             VALUES(?,?,?,?,?,?,?,?,?)",
            params![
                r.id,
                due_at,
                tx.now,
                enum_str(&outcome)?,
                enum_str(&self.source())?,
                run,
                note,
                serde_json::to_string(&provenance)?,
                failure.and_then(|e| e.recovery.as_deref())
            ],
        )?;
        tx.emit(NewEvent::new(
            &r.workspace_id,
            "routines",
            "ran",
            &r.id,
            json!({"outcome": outcome, "run_id": run}),
        ))?;
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "RoutineLog")]
pub struct Log {
    pub id: i64,
    pub routine_id: String,
    /// The time it was for.
    pub due_at: Ms,
    pub at: Ms,
    pub outcome: LogOutcome,
    /// `schedule`, `manual`, `test`, `agent` or `workflow`.
    pub source: String,
    pub run_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_on: Option<WorkflowStartHost>,
    /// Dedicated conversation for this occurrence, when available in routine history.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread_id: Option<String>,
    /// Existing chat reached by this occurrence's agent, distinct from a dedicated thread.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chat_id: Option<String>,
    /// This occurrence reached its own agent step. Reply access is checked in chat.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub agent_step: bool,
    pub note: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub handoffs: Vec<super::handoffs::RoutineHandoff>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recovery: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provenance: Option<Provenance>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "RoutineOutcome")]
pub enum LogOutcome {
    /// Doing it now, or waiting for something.
    Started,
    Done,
    /// It ran, and there was nothing the owner needs to know.
    NothingNew,
    /// The check found nothing, so nothing ran.
    Quiet,
    /// An earlier one was still going.
    Skipped,
    /// Chausar was not running, and it was not made up for.
    Missed,
    Failed,
    Stopped,
    Completed,
    Cutoff,
}

// Old logs sometimes say "manual" for an agent. Recover only the actor
// recorded by the engine for that routine and workspace, never today's settings.
fn select() -> String {
    format!("SELECT l.*, {}, r.cause->>'$.by' AS caller,
    EXISTS(SELECT 1 FROM workflow_steps s WHERE s.run_id=r.id AND s.workspace_id=r.workspace_id
       AND s.node_id='work' AND s.iter='' AND s.kind IN ('agent','model')
       AND s.state NOT IN ('ready','skipped')) AS agent_step
    FROM routine_log l JOIN routines owner ON owner.id=l.routine_id
    LEFT JOIN workflow_runs r ON r.id=l.run_id AND r.routine_id=owner.id AND r.workspace_id=owner.workspace_id", origin::COLUMNS)
}

fn load(r: &Row) -> rusqlite::Result<Log> {
    let mut source: String = r.get("source")?;
    let mut provenance =
        r.get::<_, Option<String>>("provenance")?.and_then(|s| serde_json::from_str(&s).ok());
    if provenance.is_none()
        && let Some(by) = r.get("caller")?
    {
        let old = Provenance { by, ..Default::default() };
        if source == "manual" {
            source = match old.source() {
                Source::Agent => "agent".into(),
                Source::Workflow => "workflow".into(),
                _ => source,
            };
        }
        provenance = Some(old);
    }
    Ok(Log {
        id: r.get("id")?,
        routine_id: r.get("routine_id")?,
        due_at: r.get("due_at")?,
        at: r.get("at")?,
        outcome: db::enum_col(r, "outcome")?,
        source,
        run_id: r.get("run_id")?,
        started_on: origin::read(r)?,
        thread_id: None,
        chat_id: None,
        agent_step: r.get("agent_step")?,
        handoffs: vec![],
        note: r.get("note")?,
        recovery: r.get("recovery")?,
        provenance,
    })
}

impl Log {
    pub(crate) fn locate(
        &mut self,
        threads: &chausar_kernel::check_in::RoutineThreads,
        db: &Connection,
        ws: &str,
    ) -> Result<()> {
        let Some(id) = self.run_id.as_deref().filter(|_| self.agent_step) else { return Ok(()) };
        self.thread_id = (threads.find)(db, ws, id)?;
        if self.thread_id.is_none() {
            // The step keeps the resolved input, including any change made at approval.
            // The routine itself may point somewhere else by the time history is read.
            let chat: Option<String> = db
                .prepare_cached(
                    "SELECT input->>'$.conversation_id' FROM workflow_steps
                 WHERE workspace_id=? AND run_id=? AND node_id='work' AND iter='' AND kind='agent'",
                )?
                .query_row([ws, id], |row| row.get(0))
                .optional()?
                .flatten();
            if let Some(chat) = chat
                && (threads.reported_in)(db, ws, &self.routine_id, id, &chat)?
            {
                self.chat_id = Some(chat);
            } else if self.outcome == LogOutcome::Done {
                // Without a chat id the kernel cannot check the reader of this
                // copied answer (for example after the chat has gone away).
                self.note = None;
            }
        }
        Ok(())
    }
}

pub fn history(c: &Connection, id: &str, from: Ms, limit: u32) -> Result<Vec<Log>> {
    let mut q = c.prepare_cached(&format!(
        "{} WHERE l.routine_id=? AND l.at>=? ORDER BY l.id DESC LIMIT ?",
        select()
    ))?;
    let mut logs = q.query_map(params![id, from, limit], load)?.collect::<rusqlite::Result<Vec<_>>>()?;
    for entry in &mut logs {
        super::handoffs::explain(c, entry)?;
    }
    Ok(logs)
}

pub(crate) fn for_run(c: &Connection, run: &Run) -> Result<Option<Log>> {
    let mut q = c.prepare_cached(&format!("{} WHERE l.run_id=? AND r.workspace_id=? LIMIT 1", select()))?;
    let mut log = q.query_row([&run.root_run_id, &run.workspace_id], load).optional()?;
    if let Some(entry) = &mut log {
        super::handoffs::explain(c, entry)?;
    }
    Ok(log)
}

/// Only a live run can block another occurrence. The newest log can be a skip,
/// and the start log can outlive the run until the end job catches up.
pub(crate) struct Active {
    pub id: String,
    pub start: Option<Provenance>,
}

pub(crate) fn active(db: &Connection, ws: &str, id: &str, include_trial: bool) -> Result<Option<Active>> {
    let mut query = db.prepare_cached(
        "SELECT w.id, l.provenance FROM workflow_runs w
         LEFT JOIN routine_log l ON l.run_id=w.id AND l.routine_id=w.routine_id
           AND l.outcome='started' AND l.source=w.cause->>'$.source'
           AND w.mode='live' AND w.root_run_id=w.id AND w.finished_at IS NULL
           AND (l.source<>'schedule' OR w.cause->>'$.key'='at:'||l.due_at)
         WHERE w.workspace_id=? AND w.routine_id=? AND w.state IN ('queued','running','waiting')
           AND (? OR w.cause->>'$.source'<>'test')
         ORDER BY w.created_at DESC, w.rowid DESC LIMIT 1",
    )?;
    Ok(query
        .query_row(params![ws, id, include_trial], |row| {
            Ok(Active {
                id: row.get(0)?,
                start: row.get::<_, Option<String>>(1)?.and_then(|s| serde_json::from_str(&s).ok()),
            })
        })
        .optional()?)
}

/// A continuation belongs to the same occurrence. Never start it alongside
/// another run, and never leave a stale failure on a now successful run.
pub(crate) fn continuing(tx: &Tx, run: &Run) -> Result<()> {
    let Some(id) = &run.routine_id else { return Ok(()) };
    super::deadline::check_start(&super::get_row(tx, id)?, tx.now)?;
    if active(tx, &run.workspace_id, id, false)?.is_some() {
        return Err(
            Error::conflict("It is already running.").recovery("Wait for it to finish, or stop it first.")
        );
    }
    tx.execute(
        "UPDATE routine_log SET outcome='started', note=NULL, recovery=NULL WHERE routine_id=? AND run_id=?",
        params![id, run.id],
    )?;
    Ok(())
}
