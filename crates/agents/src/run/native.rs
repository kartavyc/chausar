//! Recovery evidence for native programs. The provider cannot supply these records.

use super::{Run, drive, removed, write};
use chausar_kernel::{Code, Error, NewEvent, Result, Tx};
use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};

pub(super) fn opened(tx: &Tx, run: &Run, provider: &str, acp: bool) -> Result<()> {
    let kind = if acp { "acp_turn_opened" } else { "native_turn_opened" };
    record(tx, run, kind, json!({ "provider_id": provider, "tracks_prompt_dispatch": true }))
}

pub(super) fn prompt_dispatching(tx: &Tx, run: &Run, provider: &str, acp: bool) -> Result<()> {
    let kind = if acp { "acp_prompt_dispatching" } else { "native_prompt_dispatching" };
    record(tx, run, kind, json!({ "provider_id": provider }))
}

pub(super) fn dispatching(tx: &Tx, run: &Run, provider: &str, approval_id: Option<&str>) -> Result<()> {
    // The provider can act as soon as the reply is sent. Record only that it may act, since a
    // crash after this commit could still prevent the reply from reaching it.
    let mut data = json!({ "provider_id": provider });
    if let Some(id) = approval_id {
        data["approval_id"] = json!(id);
    }
    record(tx, run, "native_action_dispatching", data)
}

fn record(tx: &Tx, run: &Run, kind: &str, mut data: Value) -> Result<()> {
    data["turn"] = json!(run.turn);
    tx.emit(NewEvent::new(&run.workspace_id, "runs", kind, &run.id, data))?;
    Ok(())
}

pub(super) fn dispatched(tx: &Tx, run: &Run) -> Result<bool> {
    Ok(tx
        .prepare_cached(
            "SELECT 1 FROM events WHERE entity_id=? AND workspace_id=? AND topic='runs'
             AND kind='native_action_dispatching' AND data->>'$.turn'=?",
        )?
        .exists(params![run.id, run.workspace_id, run.turn])?)
}

fn action_may_have_run(tx: &Tx, run: &Run) -> Result<bool> {
    // A writer's terminal zero-byte result can clear only its own approval-backed dispatch.
    // Older, automatic, missing and partial delivery records still carry uncertainty.
    Ok(tx
        .prepare_cached(
            "SELECT 1 FROM events e WHERE e.entity_id=?1 AND e.workspace_id=?2 AND e.topic='runs'
             AND e.kind='native_action_dispatching' AND e.data->>'$.turn'=?3
             AND NOT EXISTS (
                 SELECT 1 FROM approvals a WHERE a.id=e.data->>'$.approval_id'
                 AND a.workspace_id=e.workspace_id AND a.tool=?4
                 AND a.actor->>'$.kind'='agent' AND a.actor->>'$.run_id'=e.entity_id
                 AND a.native_permission_delivery IN ('withheld','cancelled')
             )",
        )?
        .exists(params![run.id, run.workspace_id, run.turn, crate::permit::OP])?)
}

fn prompt_may_have_run(tx: &Tx, run: &Run) -> Result<bool> {
    // Older open turns did not track prompt delivery. With no tool list restricting the
    // runtime, recovery cannot tell whether their prompt arrived while it could act.
    Ok(tx
        .prepare_cached(
            "SELECT 1 FROM events WHERE entity_id=?1 AND workspace_id=?2 AND topic='runs'
             AND data->>'$.turn'=?3 AND (kind IN ('acp_prompt_dispatching','native_prompt_dispatching') OR (
                 kind='acp_turn_opened' AND ?4 AND coalesce(data->>'$.tracks_prompt_dispatch', 0)=0
             ))",
        )?
        .exists(params![run.id, run.workspace_id, run.turn, run.tools.is_none()])?)
}

pub(super) fn may_have_acted(tx: &Tx, run: &Run) -> Result<bool> {
    Ok(run.turn_open && (prompt_may_have_run(tx, run)? || action_may_have_run(tx, run)?))
}

pub(super) fn opened_provider(tx: &Tx, run: &Run) -> Result<Option<String>> {
    provider_for(tx, run, true)
}

fn provider_for(tx: &Tx, run: &Run, include_native: bool) -> Result<Option<String>> {
    Ok(tx
        .query_row(
            "SELECT data->>'$.provider_id' FROM events WHERE entity_id=? AND workspace_id=? AND topic='runs'
         AND (kind='acp_turn_opened' OR (? AND kind='native_turn_opened')) AND data->>'$.turn'=?",
            params![run.id, run.workspace_id, include_native, run.turn],
            |r| r.get(0),
        )
        .optional()?)
}

/// A stream we never finished classifying may have left a private wrapper in the provider's
/// history. Release its binding before recovery or another turn in this chat can restore it.
pub(super) fn discard_session(tx: &Tx, run: &Run) -> Result<()> {
    if run.turn_open
        && let Some(provider) = provider_for(tx, run, false)?
    {
        crate::session::drop_all(tx, &run.conversation_id, Some(&run.agent_id), Some(&provider))?;
    }
    Ok(())
}

/// Keep the original inputs marked as delivered. Only a reviewed continuation may proceed.
pub(super) fn fail_if_dispatched(tx: &Tx, run: &Run, taken: Option<&str>) -> Result<Option<Run>> {
    // Access may be revoked before recovery can establish who owns the Codex thread.
    // Stopping work in that case must not schedule an account-side deletion.
    if run.turn_open
        && taken.is_none()
        && tx
            .prepare_cached("SELECT 1 FROM runs WHERE id=? AND turn=? AND codex_provider IS NOT NULL")?
            .exists(params![run.id, run.turn])?
        && !crate::access::run_is_allowed(tx, run)?
    {
        return fail_unverified(tx, run);
    }
    fail_dispatched(tx, run, taken, SessionEnd::Release)
}

enum SessionEnd {
    Release,
    Detached,
}

/// A failed recovery does not prove authority to delete any provider history.
/// Remove only the active binding. Keep the history index for explicit erasure.
pub(super) fn fail_unverified(tx: &Tx, run: &Run) -> Result<Option<Run>> {
    tx.execute(
        "DELETE FROM agent_sessions WHERE conversation_id=? AND agent_id=? AND provider_id=(
           SELECT codex_provider FROM runs WHERE id=? AND turn=?
         )",
        params![run.conversation_id, run.agent_id, run.id, run.turn],
    )?;
    fail_dispatched(tx, run, None, SessionEnd::Detached)
}

fn fail_dispatched(tx: &Tx, run: &Run, taken: Option<&str>, session: SessionEnd) -> Result<Option<Run>> {
    if !run.turn_open {
        return Ok(None);
    }
    let message = if prompt_may_have_run(tx, run)? {
        "This work was stopped."
    } else if action_may_have_run(tx, run)? {
        "An approved tool may have run."
    } else {
        return Ok(None);
    };
    let error = Error::new(Code::Uncertain, message).recovery(
        "Check what the tool did, then add a note explaining what still needs to be done before continuing.",
    );
    if matches!(session, SessionEnd::Release)
        && let Some(provider) = opened_provider(tx, run)?
    {
        crate::session::drop_all(tx, &run.conversation_id, Some(&run.agent_id), Some(&provider))?;
    }
    write::close_broken(tx, &run.id, write::CRASHED)?;
    crate::toolbox::lose_turn(tx, &run.id, run.turn)?;
    crate::permit::abandoned(tx, &run.id)?;
    if let Some(provider) = taken {
        removed::note(tx, run, provider, true)?;
    }
    let failed = drive::fail(tx, run, &error)?;
    drive::turn_interrupted(tx, run)?;
    Ok(Some(failed))
}
