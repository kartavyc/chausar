//! An agent's report belongs to the current turn of the routine that asked it.

pub(super) mod handoff;

use super::{Run, RunKind, current, holds};
use chausar_kernel::op::Registry;
use chausar_kernel::{Code, Ctx, Error, Op, Result};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub(crate) const TOOL: &str = "runs.routine_outcome";

pub(super) enum Reported {
    Quiet,
    Failure(String),
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct RoutineOutcomeReport {
    /// Why the routine could not finish, in a short sentence. Omit only when there is no update.
    reason: Option<String>,
}

pub(crate) fn applies(run: &Run) -> bool {
    run.kind == RunKind::Ask && crate::ask::routine_run(&run.actor).is_some()
}

fn available(c: &Ctx) -> bool {
    current(c)
        .and_then(|run| {
            c.read(|db| {
                Ok(applies(&run)
                    && c.workspace()? == run.workspace_id
                    && c.actor.agent_id() == Some(run.agent_id.as_str())
                    && holds(db, &run.id, run.turn)?)
            })
        })
        .unwrap_or(false)
}

fn unavailable() -> Error {
    Error::new(Code::NotAllowedNow, "This piece of work may not use that tool.")
}

const REDACTED_REASON: &str = "The agent could not finish this.";

fn clean_reason(reason: &str) -> String {
    let redacted = crate::redact::text(reason);
    if crate::redact::safe_to_share(&redacted) {
        crate::types::brief(&redacted, 240)
    } else {
        REDACTED_REASON.into()
    }
}

pub(crate) fn clean_input(input: &mut Value) {
    if let Some(reason) = input.get_mut("reason")
        && let Some(text) = reason.as_str()
    {
        *reason = Value::String(clean_reason(text));
    }
}

pub(crate) fn register(ops: &mut Registry) {
    handoff::register(ops);
    ops.add(
        Op::read(TOOL, "Report a routine outcome")
            .describe("Use in this routine's own turn. If there is no update, call with {} and finish without a reply. If the work could not be done, pass a short reason without private details and finish your turn. A report keeps the routine scheduled.")
            .discover_when(available)
            .shows_or(|_, _| async { Err(unavailable()) }),
        |c: Ctx, report: RoutineOutcomeReport| async move {
            if !available(&c) {
                return Err(unavailable());
            }
            let reason = report.reason.as_deref().map(clean_reason);
            if reason.as_deref().is_some_and(|reason| reason.is_empty() || no_update(reason)) {
                return Err(Error::invalid("Say what is in the way."));
            }
            Ok(RoutineOutcomeReport { reason })
        },
    );
}

// Only a successful tool call from this particular turn can supply a reason.
// If the model contradicts a reported failure with silence, keep the failure.
pub(super) fn reported(db: &Connection, run: &Run) -> Result<Option<Reported>> {
    if !applies(run) {
        return Ok(None);
    }
    let reason: Option<Option<String>> = db
        .prepare_cached(
            "SELECT output->>'$.reason' FROM run_calls
         WHERE run_id=?1 AND workspace_id=?2 AND turn=?3 AND name=?4 AND state='done'
         ORDER BY (output->>'$.reason' IS NULL), rowid DESC LIMIT 1",
        )?
        .query_row(params![run.id, run.workspace_id, run.turn, TOOL], |row| row.get(0))
        .optional()?;
    Ok(reason.map(|reason| reason.map_or(Reported::Quiet, Reported::Failure)))
}

pub(super) fn no_update(text: &str) -> bool {
    let text = text.trim();
    text == "[[no-update]]"
        || text.eq_ignore_ascii_case("[SILENT]")
        || text.trim_end_matches('.').eq_ignore_ascii_case("Nothing new")
}

// Keep possible control text out of the stream until it becomes ordinary prose.
pub(super) fn possible_marker(text: &str) -> bool {
    let prefix = text.trim_start().to_ascii_lowercase();
    no_update(text) || ["[[no-update]]", "[silent]", "nothing new"].iter().any(|m| m.starts_with(&prefix))
}
