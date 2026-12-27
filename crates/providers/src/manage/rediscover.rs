//! A program installed or updated while Chausar is running, noticed when an agent asks what there is
//! or asks for one. The background round looks only once for a provider the owner has not connected,
//! so without this an agent would go on being told that it is missing.

use super::store::{self, Provider, ProviderKind, ProviderState};
use super::{Look, look};
use crate::backend::FixKind;
use crate::hub::ProviderHub;
use crate::paths;
use chausar_kernel::{Actor, Ctx, Error, Result};
use std::time::Duration;

/// The longest a question is kept waiting. What is already known is the answer after that.
const WAIT: Duration = Duration::from_secs(15);
/// The login shell is not started again sooner than this.
const SHELL: Duration = Duration::from_secs(30);
/// A connected program is not started again sooner than this, however often an agent asks.
const RECENT: i64 = 10_000;

fn too_old(p: &Provider) -> bool {
    p.state == ProviderState::Unhealthy && p.fix.as_ref().is_some_and(|f| f.kind == FixKind::Install)
}

impl ProviderHub {
    /// Look again for programs that are missing or too old, all of them or only those named. It does
    /// what the background round does: a connected one is checked, any other is only looked for,
    /// so nothing the owner has not chosen is started. Nothing is installed, signed in or sent.
    ///
    /// Only for agents and workflows. The owner has `providers.detect`.
    pub async fn look_for_new(&self, c: &Ctx, only: Option<&[&str]>) {
        if !matches!(c.actor, Actor::Agent { .. } | Actor::Workflow { .. }) {
            return;
        }
        match tokio::time::timeout(WAIT, self.look_at_missing(c, only)).await {
            Ok(Ok(())) => {}
            Ok(Err(e)) => tracing::warn!(error = ?e, "could not look for new programs"),
            Err(_) => tracing::info!("looking for new programs took too long"),
        }
    }

    async fn look_at_missing(&self, c: &Ctx, only: Option<&[&str]>) -> Result<()> {
        let (k, ws) = (&c.k, c.workspace()?);
        let mut wanted = k.db().read(store::list)?;
        wanted.retain(|p| {
            p.kind == ProviderKind::Program
                && !p.disabled
                && (p.state == ProviderState::NotInstalled || too_old(p))
                && only.is_none_or(|ids| ids.contains(&p.id.as_str()))
                && self.entry(&p.id).is_some_and(|e| e.backend.is_some())
        });
        // Another business's account does not exist for this caller.
        let mut mine = vec![];
        for p in wanted {
            if !p.reach.scoped || k.db().read(|db| store::granted(db, &p.id, ws))? {
                mine.push(p);
            }
        }
        if mine.is_empty() {
            return Ok(());
        }
        paths::refresh_older_than(SHELL).await;
        let now = k.now();
        let looks = mine.iter().filter_map(|p| {
            let how = match p.connected {
                false => Look::Glance,
                true if p.checked_at.is_none_or(|t| now.saturating_sub(t) >= RECENT) => Look::Check,
                true => return None,
            };
            Some(async move {
                let after = look(self, k, &p.id, how).await?;
                // The version judged too old is gone, and a glance cannot tell the new one.
                if how == Look::Glance && too_old(p) && after.state == ProviderState::Off {
                    k.db().write(|tx| {
                        tx.execute("UPDATE providers SET version=NULL WHERE id=?", [&p.id])?;
                        Ok(())
                    })?;
                }
                Ok::<(), Error>(())
            })
        });
        futures::future::join_all(looks).await.into_iter().collect()
    }
}
