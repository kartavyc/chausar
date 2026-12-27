//! The owner takes an AI account out of use while an agent works on it. The open turn stops at once,
//! what stopped is on record, and the work moves on only to an account the owner had already listed.

use super::{Run, get};
use crate::types::Part;
use chausar_kernel::{Code, Error, Event, Kernel, NewEvent, Result, Tx};
use chausar_providers::{ProviderHub, Resolved};
use rusqlite::params;
use serde_json::json;
use std::sync::Arc;
use tokio::sync::broadcast::{Receiver, error::RecvError};

/// The account a run works on now. One account being the only one left is not a choice for work that
/// began on another: that waits until the owner says so.
pub(crate) fn account(k: &Kernel, hub: &ProviderHub, run: &Run) -> Result<Resolved> {
    let r = hub.resolve(k, &run.workspace_id, &run.choice).map_err(|e| match &run.choice.provider_id {
        // Removed between two turns. Say so, and let a listed backup go on.
        Some(id) if run.turn > 0 && e.code == Code::NotFound => ProviderHub::removed_since(id),
        _ => e,
    })?;
    if run.choice.provider_id.is_none()
        && k.db().read(|c| hub.unasked(c, &run.id, &run.agent_id, &r.provider_id))?
    {
        return Err(Error::missing("provider", "Choose which AI continues this work.").recovery(
            "The account it was using is out of use. Open Settings, AI and choose the usual one.",
        ));
    }
    Ok(r)
}

/// Ends when the account of this turn is taken away. `news` is from before the account was looked
/// up, so nothing falls in between.
pub(super) async fn watch(
    k: &Kernel,
    hub: &ProviderHub,
    workspace: &str,
    r: &Resolved,
    mut news: Receiver<Arc<Event>>,
) -> Error {
    loop {
        match news.recv().await {
            Ok(e) if e.topic != "providers" || e.entity_id != r.provider_id => continue,
            Ok(_) | Err(RecvError::Lagged(_)) => {}
            Err(RecvError::Closed) => return std::future::pending().await,
        }
        match k.db().read(|c| hub.taken_away(c, workspace, r)) {
            Ok(Some(e)) => return e,
            Ok(None) => {}
            Err(e) => tracing::warn!(error = ?e, "could not see whether an AI account is still in use"),
        }
    }
}

/// Keep what stopped: which turn, on which account, and how many tool calls it had begun. The calls
/// themselves are in `runs.calls`, those cut off as `lost`.
pub(super) fn note(tx: &Tx, run: &Run, provider: &str, acted: bool) -> Result<()> {
    let calls: u32 = tx.query_row(
        "SELECT count(*) FROM run_calls WHERE run_id=? AND turn=?",
        params![run.id, run.turn],
        |r| r.get(0),
    )?;
    tx.emit(NewEvent::new(
        &run.workspace_id,
        "runs",
        "account_removed",
        &run.id,
        json!({ "turn": run.turn, "provider_id": provider, "calls": calls, "acted": acted || calls > 0 }),
    ))?;
    Ok(())
}

/// The owner put the same account back before the turn had wound down: go on with it, in a new turn.
pub(super) fn back(hub: &ProviderHub, tx: &Tx, run: &Run, client: Option<&Resolved>) -> Result<Option<Run>> {
    let Some(r) = client else { return Ok(None) };
    if hub.taken_away(tx, &run.workspace_id, r)?.is_some() {
        return Ok(None);
    }
    let text = format!("{} is in use again. Continuing with it.", r.provider_name);
    crate::message::note(tx, &run.workspace_id, &run.conversation_id, vec![Part::note(text)])?;
    get(tx, &run.id).map(Some)
}
