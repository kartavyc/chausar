//! Stop the exact workspace-scoped work covered by the agent removal review.

use super::super::{live::Live, native, paid_media};
use super::{Run, check_stop, halt_one, many};
use chausar_kernel::{Autonomy, Error, Kernel, Result, Tx};
use chausar_providers::{Choice, ProviderHub};
use rusqlite::params;
use std::collections::BTreeSet;

pub(crate) fn fence(
    k: &Kernel,
    tx: &Tx,
    workspace: &str,
    ids: &[String],
    leased: &BTreeSet<String>,
) -> Result<()> {
    let live = k.ext::<Live>().ok_or_else(|| Error::internal("agents module is not registered"))?;
    let hub = k.ext::<ProviderHub>();
    let runs = many(
        tx,
        "workspace_id=? AND id IN (SELECT value FROM json_each(?)) ORDER BY depth DESC,id",
        params![workspace, serde_json::to_string(ids)?],
    )?;
    for run in &runs {
        check_stop(tx, run)?;
        let uncertain = untracked_native(tx, &live, hub.as_deref(), run, leased.contains(&run.id))?;
        halt_one(tx, run, "The agent was deleted.", uncertain, uncertain)?;
    }
    paid_media::stopped(tx, &runs)
}

fn untracked_native(
    tx: &Tx,
    live: &Live,
    hub: Option<&ProviderHub>,
    run: &Run,
    leased: bool,
) -> Result<bool> {
    // The regular Stop path uses ACP dispatch evidence. Other native programs can act without it.
    if !run.turn_open || (!leased && run.tools.is_some()) || native::opened_provider(tx, run)?.is_some() {
        return Ok(false);
    }
    let Some(provider_id) = live.provider(run) else { return Ok(false) };
    let Some(hub) = hub else { return Ok(true) };
    if (hub.is_codex(&provider_id) || provider_id == chausar_providers::claude::ID)
        && crate::agent::autonomy(tx, &run.agent_id, &run.id)? == Autonomy::Suggest
    {
        return Ok(false);
    }
    let choice = Choice { provider_id: Some(provider_id), ..Default::default() };
    Ok(hub.resolve_in(tx, &run.workspace_id, &choice).map_or(true, |r| r.runtime.capabilities().executes))
}
