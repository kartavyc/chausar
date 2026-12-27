//! Look for a recently installed program without doing a connection check.

use super::Desk;
use super::store::{self, Provider, ProviderKind, ProviderState};
use crate::backend::{FixKind, Found};
use crate::hub::{Entry, ProviderHub};
use chausar_kernel::{Actor, Ctx, Result};
use futures::{StreamExt, stream};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

const WAIT: Duration = Duration::from_secs(2);
const COOLDOWN: Duration = Duration::from_secs(5);
const PARALLEL: usize = 4;
pub(super) const OP: &str = "providers.recheck";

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

fn recently_checked(entry: &Entry) -> bool {
    entry.presence_checked.lock().unwrap_or_else(|e| e.into_inner()).is_some_and(|t| t.elapsed() < COOLDOWN)
}

impl ProviderHub {
    /// Before listing models or considering a named provider, refresh supported program presence.
    /// A missing, slow or restricted fetch leaves the caller with the last saved information.
    pub async fn refresh_programs(&self, c: &Ctx, only: Option<&[&str]>) {
        if !matches!(c.actor, Actor::Owner | Actor::Agent { .. } | Actor::Workflow { .. }) {
            return;
        }
        let Ok(all) = c.read(store::list) else { return };
        let due = all.into_iter().filter(|p| {
            eligible(p)
                && only.is_none_or(|ids| ids.contains(&p.id.as_str()))
                && self.entry(&p.id).is_some_and(|e| e.backend.is_some() && !recently_checked(&e))
        });
        let inputs: Vec<Value> = if only.is_some() {
            due.map(|p| json!({"id": p.id})).collect()
        } else {
            due.take(1).map(|_| json!({})).collect()
        };
        let refresh = stream::iter(inputs)
            .map(|input| c.call_optional_fetch(OP, input))
            .buffer_unordered(PARALLEL)
            .for_each(|_| async {});
        let _ = tokio::time::timeout(WAIT, refresh).await;
    }
}

impl Desk {
    pub(super) async fn recheck(&self, c: &Ctx, input: Recheck) -> Result<Vec<ProgramPresence>> {
        if !c.is_optional_fetch() || !matches!(c.actor, Actor::Owner) {
            c.workspace()?;
        }
        let all = c.read(store::list)?;
        let wanted =
            all.into_iter().filter(|p| eligible(p) && input.id.as_ref().is_none_or(|id| *id == p.id));
        let results: Vec<_> =
            stream::iter(wanted).map(|p| self.program_presence(c, p)).buffered(PARALLEL).collect().await;
        Ok(results.into_iter().collect::<Result<Vec<_>>>()?.into_iter().flatten().collect())
    }

    async fn program_presence(&self, c: &Ctx, p: Provider) -> Result<Option<ProgramPresence>> {
        let Some(entry) = self.hub.entry(&p.id) else { return Ok(None) };
        let Some(backend) = entry.backend.clone() else { return Ok(None) };
        // Share the lock with scheduled and owner checks. Keep it in the worker so that even if
        // the request times out waiting on the filesystem, another request cannot pile up scans.
        let one = if c.is_optional_fetch() {
            let one = entry.looking.clone().lock_owned().await;
            if recently_checked(&entry) {
                return Ok(None);
            }
            one
        } else {
            let Ok(one) = entry.looking.clone().try_lock_owned() else {
                return Ok(Some(ProgramPresence { id: p.id, status: Presence::Unchecked }));
            };
            one
        };
        let current = c.read(|db| store::get(db, &p.id))?;
        if current.reach.client_id != entry.client_id || !eligible(&current) {
            return Ok(None);
        }
        let Ok((_one, health)) = tokio::task::spawn_blocking(move || (one, backend.program_presence())).await
        else {
            return Ok(Some(ProgramPresence { id: p.id, status: Presence::Unchecked }));
        };
        let status = health.as_ref().map_or(Presence::Unchecked, |health| match health.found {
            Found::NotInstalled => Presence::Missing,
            Found::Broken if health.fix.as_ref().is_some_and(|f| f.kind == FixKind::Install) => {
                Presence::Outdated
            }
            Found::Unproven => Presence::Present,
            _ => Presence::Unchecked,
        });
        if matches!(status, Presence::Present) {
            let still_eligible = c.write(|tx| {
                let current = store::get(tx, &p.id)?;
                if current.reach.client_id != entry.client_id || !eligible(&current) {
                    return Ok(false);
                }
                // An installation alone cannot restore a connection or wake work waiting for one.
                if !current.connected {
                    let version = health.as_ref().and_then(|h| h.version.as_deref());
                    store::note_program_found(tx, &current, version)?;
                }
                Ok(true)
            })?;
            if !still_eligible {
                return Ok(None);
            }
        }
        *entry.presence_checked.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
        Ok(Some(ProgramPresence { id: p.id, status }))
    }
}
