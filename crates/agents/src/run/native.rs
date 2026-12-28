//! Recovery evidence for ACP turns. The provider cannot supply these records.

use super::{Run, drive, removed, write};
use chausar_kernel::{Code, Error, NewEvent, Result, Tx};
use rusqlite::{OptionalExtension, params};
use serde_json::json;

pub(super) fn opened(tx: &Tx, run: &Run, provider: &str) -> Result<()> {
    record(tx, run, provider, "acp_turn_opened")
}

pub(super) fn dispatching(tx: &Tx, run: &Run, provider: &str) -> Result<()> {
    // The provider can act as soon as the reply is sent. Record only that it may act, since a
    // crash after this commit could still prevent the reply from reaching it.
    record(tx, run, provider, "native_action_dispatching")
}

fn record(tx: &Tx, run: &Run, provider: &str, kind: &str) -> Result<()> {
    tx.emit(NewEvent::new(
        &run.workspace_id,
        "runs",
        kind,
        &run.id,
        json!({ "turn": run.turn, "provider_id": provider }),
    ))?;
    Ok(())
}

fn dispatched(tx: &Tx, run: &Run) -> Result<bool> {
    Ok(tx
        .prepare_cached(
            "SELECT 1 FROM events WHERE entity_id=? AND workspace_id=? AND topic='runs'
             AND kind='native_action_dispatching' AND data->>'$.turn'=?",
        )?
        .exists(params![run.id, run.workspace_id, run.turn])?)
}

/// A stream we never finished classifying may have left a private wrapper in the provider's
/// history. Release its binding before recovery or another turn in this chat can restore it.
pub(super) fn discard_session(tx: &Tx, run: &Run) -> Result<()> {
    if run.turn_open {
        let provider: Option<String> = tx
            .query_row(
                "SELECT data->>'$.provider_id' FROM events WHERE entity_id=? AND workspace_id=? AND topic='runs'
                 AND kind='acp_turn_opened' AND data->>'$.turn'=?",
                params![run.id, run.workspace_id, run.turn],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(provider) = provider {
            crate::session::drop_all(tx, &run.conversation_id, Some(&run.agent_id), Some(&provider))?;
        }
    }
    Ok(())
}

pub(super) fn uncertain() -> Error {
    Error::new(Code::Uncertain, "An approved tool may have run.").recovery(
        "Check what the tool did, then add a note explaining what still needs to be done before continuing.",
    )
}

pub(super) fn review_required(tx: &Tx, run: &Run) -> Result<bool> {
    Ok(run.error.as_ref().is_some_and(|error| error.code == Code::Uncertain) && dispatched(tx, run)?)
}

/// Keep the original inputs marked as delivered. Only a reviewed continuation may proceed.
pub(super) fn fail_if_dispatched(tx: &Tx, run: &Run, taken: Option<&str>) -> Result<Option<Run>> {
    if !run.turn_open || !dispatched(tx, run)? {
        return Ok(None);
    }
    discard_session(tx, run)?;
    write::close_broken(tx, &run.id, write::CRASHED)?;
    crate::toolbox::lose_turn(tx, &run.id, run.turn)?;
    if let Some(provider) = taken {
        removed::note(tx, run, provider, true)?;
    }
    let failed = drive::fail(tx, run, &uncertain())?;
    drive::turn_interrupted(tx, run)?;
    Ok(Some(failed))
}
