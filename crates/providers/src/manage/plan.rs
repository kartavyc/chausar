//! A plan check never searches for programs, signs in or starts a model turn.
//! The desktop and due waits share the account's normal health lock and reading.
use super::{Desk, Look, Provider, ProviderHub, ProviderState, health, selection, store};
use crate::fault;
use chausar_kernel::{Actor, Ctx, Kernel, MINUTE, Ms, Result, rusqlite::Connection};
use schemars::JsonSchema;
use serde::Deserialize;

#[derive(Deserialize, JsonSchema)]
pub(super) struct PlanCheck {
    account_revision: String,
    checked_at: Option<Ms>,
    automatic: bool,
}

impl Desk {
    pub(super) async fn check_plan(&self, c: &Ctx, id: &str, check: PlanCheck) -> Result<()> {
        if !matches!(c.actor, Actor::Owner) {
            return Err(fault::no_access(id));
        }
        let workspace = c.workspace()?;
        self.hub
            .read_plan(&c.k, workspace, id, |db, p| {
                let review = self.continuity(db, p, c)?;
                if review.account_revision.as_ref() != Some(&check.account_revision) {
                    return Err(fault::no_access(id));
                }
                // A different window may already have completed this same request.
                if p.checked_at != check.checked_at {
                    return Ok(false);
                }
                if !check.automatic {
                    return Ok(true);
                }
                let now = c.k.now();
                Ok(p.state == ProviderState::Ready
                    && !p.limits.is_empty()
                    && p.checked_at.is_some_and(|at| {
                        at <= now
                            && (now.saturating_sub(at) >= 5 * MINUTE
                                || p.limits
                                    .iter()
                                    .any(|l| l.resets_at.is_some_and(|end| end > at && end <= now)))
                    }))
            })
            .await
    }
}

impl ProviderHub {
    /// At the end of a real hold, share any read made since the deadline.
    /// Other backends only support saved readings here. In particular, never
    /// make an API request or run a general discovery scan to wake a job.
    pub async fn refresh_due_plan(&self, k: &Kernel, workspace: &str, id: &str, client: &str, due: Ms) {
        if due > k.now() || !self.is_codex(id) {
            return;
        }
        // A failed or superseded read cannot grant access. The timer still
        // checks current permissions and saved quota in its own transaction.
        let _ = self
            .read_plan(k, workspace, id, |_, p| {
                Ok(p.reach.client_id == client && p.checked_at.is_none_or(|at| at < due))
            })
            .await;
    }

    async fn read_plan(
        &self,
        k: &Kernel,
        workspace: &str,
        id: &str,
        due: impl Fn(&Connection, &Provider) -> Result<bool>,
    ) -> Result<()> {
        let denied = || fault::no_access(id);
        let e = self.entry(id).ok_or_else(denied)?;
        let backend = e.backend.filter(|b| b.codex().is_some()).ok_or_else(denied)?;
        let _one = e.looking.lock().await;
        let eligible = |db: &Connection| {
            let p = store::get(db, id)?;
            if !p.connected
                || p.disabled
                || !matches!(p.state, ProviderState::Ready | ProviderState::Unhealthy)
                || p.reach.client_id != e.client_id
                || !self.may_work(db, &p, workspace)?
                || e.signing_in.lock().map_or(true, |s| s.is_some())
                || !db.query_row(
                    "SELECT EXISTS(SELECT 1 FROM workspaces WHERE id=? AND state='active')",
                    [workspace],
                    |r| r.get::<_, bool>(0),
                )?
            {
                return Err(denied());
            }
            Ok((due(db, &p)?, selection::last_account_edit(db, id, workspace)?))
        };
        let (needed, revision) = k.db().read(eligible)?;
        if !needed {
            return Ok(());
        }
        let h = health(&*backend, &e.name, Look::Check).await;
        k.db().write(|tx| {
            if eligible(tx)? == (true, revision) {
                store::apply(tx, id, &h, Look::Check)?;
            }
            Ok(())
        })
    }
}
