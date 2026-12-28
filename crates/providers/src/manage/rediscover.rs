//! Installation checks and owner-requested program discovery.

use super::Desk;
use super::store::{self, Provider, ProviderKind, ProviderState};
use crate::backend::{Backend, FixKind, Found};
use crate::fault;
use crate::hub::{Entry, ProviderHub};
use chausar_kernel::kernel::OwnerDevices;
use chausar_kernel::rusqlite::Connection;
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

fn owner_grant(c: &Ctx, db: &Connection, device: &str) -> Result<Option<String>> {
    let Some(owners) = c.k.ext::<OwnerDevices>() else { return Ok(None) };
    Ok((owners.0)(db, device)?.map(|owner| owner.grant))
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
    /// Only called after an exact access review. A previous failure or a saved
    /// default must never turn this check into an automatic paid retry.
    pub(super) async fn connect_hermes(
        &self,
        c: &Ctx,
        p: &Provider,
        backend: &dyn Backend,
    ) -> Result<Provider> {
        let denied = || fault::no_access(&p.id);
        if !matches!(c.actor, Actor::Owner) || c.is_optional_fetch() || c.approval().is_some() {
            return Err(denied());
        }
        let entry = self.hub.entry(&p.id).ok_or_else(denied)?;
        let changed = || {
            chausar_kernel::Error::conflict(
                "The model, server or usual AI changed. Refresh the list and choose again.",
            )
        };
        let _one = entry.looking.try_lock().map_err(|_| changed())?;
        let grant = |db: &Connection| match c.authenticated_device() {
            Some(device) => owner_grant(c, db, device)?.map(Some).ok_or_else(denied),
            None if c.is_paired() => Err(denied()),
            None => Ok(None),
        };
        let current = |db: &Connection| {
            if entry.client_id != p.reach.client_id || &store::get(db, &p.id)? != p {
                return Err(changed());
            }
            grant(db)
        };
        let before = c.read(current)?;
        c.before_acting()?;
        let health = backend.connection_catalog().await;
        c.write(|tx| {
            if current(tx)? != before {
                return Err(denied());
            }
            store::connect_catalog(tx, &p.id, &health)
        })
    }

    pub(super) async fn recheck(&self, c: &Ctx, input: Recheck) -> Result<Vec<ProgramPresence>> {
        if !c.is_optional_fetch() || !matches!(c.actor, Actor::Owner) {
            c.workspace()?;
        }
        let grant = if let Some(device) = c.authenticated_device().filter(|_| matches!(c.actor, Actor::Owner))
        {
            let Some(grant) = c.read(|db| owner_grant(c, db, device))? else { return Ok(vec![]) };
            Some((device, grant))
        } else {
            None
        };
        let device = grant.as_ref().map(|(id, token)| (*id, token.as_str()));
        let all = c.read(store::list)?;
        let wanted =
            all.into_iter().filter(|p| eligible(p) && input.id.as_ref().is_none_or(|id| *id == p.id));
        let results: Vec<_> = stream::iter(wanted)
            .map(|p| self.program_presence(c, p, device))
            .buffered(PARALLEL)
            .collect()
            .await;
        Ok(results.into_iter().collect::<Result<Vec<_>>>()?.into_iter().flatten().collect())
    }

    async fn program_presence(
        &self,
        c: &Ctx,
        p: Provider,
        device: Option<(&str, &str)>,
    ) -> Result<Option<ProgramPresence>> {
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
        let check_device = |db: &Connection| -> Result<bool> {
            match device {
                Some((id, grant)) => Ok(owner_grant(c, db, id)?.as_deref() == Some(grant)),
                None => Ok(true),
            }
        };
        let Some(before) = c.read(|db| check_device(db)?.then(|| store::get(db, &p.id)).transpose())? else {
            return Ok(None);
        };
        if before.reach.client_id != entry.client_id || !eligible(&before) {
            return Ok(None);
        }
        let checked = entry.presence_checked.clone();
        let work = tokio::task::spawn_blocking(move || {
            let health = backend.program_presence();
            // The caller may stop waiting before the filesystem answers. Keep the cooldown
            // with the scan, so the next caller cannot immediately start the same work again.
            *checked.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
            (one, health)
        });
        let Ok((_one, health)) = work.await else {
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
        let unchanged = |db: &Connection| Ok(check_device(db)? && store::get(db, &p.id)? == before);
        let accepted = if matches!(status, Presence::Present) && !before.connected {
            c.write(|tx| {
                if !unchanged(tx)? {
                    return Ok(false);
                }
                // An installation alone cannot restore a connection or wake work waiting for one.
                let version = health.as_ref().and_then(|h| h.version.as_deref());
                store::note_program_found(tx, &before, version)?;
                Ok(true)
            })?
        } else {
            c.read(unchanged)?
        };
        Ok(accepted.then_some(ProgramPresence { id: p.id, status }))
    }
}
