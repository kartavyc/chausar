//! The agent can look for a recently installed program without doing a connection check.

use super::Desk;
use super::store::{self, Provider, ProviderKind, ProviderState};
use crate::backend::{FixKind, Found};
use chausar_kernel::{Ctx, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Recheck {
    /// A provider ID from providers.list. Omit it to look for all eligible programs.
    pub id: Option<String>,
}

#[derive(Serialize, JsonSchema)]
pub(super) struct ProgramPresence {
    id: String,
    status: Presence,
}

#[derive(Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Presence {
    Missing,
    Outdated,
    Present,
    Unchecked,
}

fn outdated(p: &Provider) -> bool {
    p.state == ProviderState::Unhealthy && p.fix.as_ref().is_some_and(|f| f.kind == FixKind::Install)
}

fn eligible(p: &Provider) -> bool {
    p.kind == ProviderKind::Program
        && !p.custom
        && !p.reach.scoped
        && !p.disabled
        && (p.state == ProviderState::NotInstalled || outdated(p))
}

impl Desk {
    pub(super) async fn recheck(&self, c: &Ctx, input: Recheck) -> Result<Vec<ProgramPresence>> {
        c.workspace()?;
        let all = c.read(store::list)?;
        let wanted =
            all.into_iter().filter(|p| eligible(p) && input.id.as_ref().is_none_or(|id| *id == p.id));
        let results = futures::future::join_all(wanted.map(|p| self.program_presence(c, p))).await;
        Ok(results.into_iter().collect::<Result<Vec<_>>>()?.into_iter().flatten().collect())
    }

    async fn program_presence(&self, c: &Ctx, p: Provider) -> Result<Option<ProgramPresence>> {
        let Some(entry) = self.hub.entry(&p.id) else { return Ok(None) };
        let Some(backend) = entry.backend else { return Ok(None) };
        // Share the lock with scheduled and owner checks. Keep it in the worker so that even if
        // the request times out waiting on the filesystem, another request cannot pile up scans.
        let Ok(one) = entry.looking.try_lock_owned() else {
            return Ok(Some(ProgramPresence { id: p.id, status: Presence::Unchecked }));
        };
        let current = c.read(|db| store::get(db, &p.id))?;
        if current.reach.client_id != entry.client_id || !eligible(&current) {
            return Ok(None);
        }
        let Ok((_one, Some(health))) =
            tokio::task::spawn_blocking(move || (one, backend.program_presence())).await
        else {
            return Ok(Some(ProgramPresence { id: p.id, status: Presence::Unchecked }));
        };
        let status = match health.found {
            Found::NotInstalled => Presence::Missing,
            Found::Broken if health.fix.is_some_and(|f| f.kind == FixKind::Install) => Presence::Outdated,
            Found::Unproven => Presence::Present,
            _ => Presence::Unchecked,
        };
        if matches!(status, Presence::Present) {
            let still_eligible = c.write(|tx| {
                let current = store::get(tx, &p.id)?;
                if current.reach.client_id != entry.client_id || !eligible(&current) {
                    return Ok(false);
                }
                // An installation alone cannot restore a connection or wake work waiting for one.
                if !current.connected {
                    store::note_program_found(tx, &current, health.version.as_deref())?;
                }
                Ok(true)
            })?;
            if !still_eligible {
                return Ok(None);
            }
        }
        Ok(Some(ProgramPresence { id: p.id, status }))
    }
}
