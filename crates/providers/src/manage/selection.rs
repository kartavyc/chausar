//! The owner's ordered backups and the model chosen for each account.
use super::{
    Desk,
    store::{self, Choices, Provider, ProviderState},
};
use crate::{
    fault,
    hub::{self, Choice},
    runtime::Effort,
};
use chausar_kernel::{Code, Ctx, Error, Ms, Result, rusqlite::Connection};
use schemars::JsonSchema;
use serde::Deserialize;
use sha2::{Digest, Sha256};

#[derive(Deserialize, JsonSchema)]
pub(super) struct Pick {
    id: String,
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    effort: Option<Effort>,
}
#[derive(Deserialize, JsonSchema)]
pub(super) struct DefaultPick {
    #[serde(flatten)]
    pub pick: Pick,
    /// The account's backup_revision from providers.list in the reviewing workspace.
    #[serde(default)]
    pub reviewed: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
pub(super) struct Fallback {
    /// Tried in this order. Empty switches it off.
    providers: Vec<Pick>,
    /// Exact saved order, including model and thinking level. Required to add
    /// recipients after initial setup, even if the list has since been cleared.
    #[serde(default)]
    previous: Option<Vec<Choice>>,
    /// With previous, the backup_revision for each new or changed pick, in order.
    #[serde(default)]
    reviewed: Option<Vec<String>>,
    /// Change only the ordering preference of the exact saved shared list.
    #[serde(default)]
    quota_order: Option<bool>,
    #[serde(default)]
    quota_revision: Option<String>,
}

fn last_edit(db: &Connection) -> Result<Option<i64>> {
    Ok(db.query_row(
        "SELECT max(seq) FROM events WHERE topic='providers' AND entity_id='fallback'",
        [],
        |r| r.get(0),
    )?)
}

pub(crate) fn last_account_edit(db: &Connection, id: &str, workspace: &str) -> Result<Option<i64>> {
    let changed: Option<i64> = db.query_row(
        "SELECT max(seq) FROM events WHERE topic='providers' AND entity_id=?1
         AND (kind='review_account_changed' OR (kind='access_revoked' AND workspace_id=?2))",
        [id, workspace],
        |r| r.get(0),
    )?;
    Ok(changed)
}

// Include the owner-visible identity and the opaque client that will actually receive
// work. A revoke/regrant or a switch back to the same login also ends an open review.
pub(super) fn backup_revision(db: &Connection, p: &Provider, workspace: &str) -> Result<String> {
    let changed = last_account_edit(db, &p.id, workspace)?;
    let identity = (&p.id, &p.name, &p.reach.client_id, &p.known_as, &p.base_url, &p.hosts, &p.manual_model);
    let scope = (workspace, changed, last_edit(db)?, p.default, store::choices(db)?.default);
    Ok(hex::encode(Sha256::digest(serde_json::to_vec(&(identity, scope))?)))
}

// Bind the visible disclosure and the actual client together. A completed revocation
// invalidates old dialogs even if the very same program and account return.
pub(super) fn work_revision(db: &Connection, p: &Provider, workspace: &str, now: Ms) -> Result<String> {
    let changed = last_account_edit(db, &p.id, workspace)?;
    let identity = (&p.id, &p.name, &p.kind, &p.version, &p.reach, &p.account, &p.known_as);
    // A program can report a fresh sign-in without naming the account. Bind the
    // review to the login, without invalidating it when only usage or jobs change.
    let login = super::sign_in_expiry::current(db, p, now)?.map(|s| s.revision);
    let disclosure = (&p.before_connect, &p.note, &p.state, p.connected, p.disabled, p.answered_at, login);
    let scope = (workspace, changed, store::granted(db, &p.id, workspace)?);
    Ok(hex::encode(Sha256::digest(serde_json::to_vec(&(identity, disclosure, scope))?)))
}

pub(super) fn choices(db: &Connection, host: bool) -> Result<Choices> {
    let mut saved = store::choices(db)?;
    if saved.fallback.len() >= 2 {
        saved.quota_order = Some(store::quota_order(db)?);
        if host {
            saved.quota_revision = Some(last_edit(db)?.unwrap_or_default().to_string());
        }
    }
    Ok(saved)
}

impl Desk {
    /// Only something that can be used now, with a model it has.
    pub(super) fn pick(&self, db: &Connection, c: &Ctx, input: DefaultPick) -> Result<Choice> {
        let i = input.pick;
        let p = store::get(db, &i.id)?;
        // A review is for one business, one account and the default as it was
        // shown. Never reconnect or inherit a replacement login on a late save.
        if let Some(reviewed) = input.reviewed {
            let ws = c.workspace()?;
            let model = p.models.iter().find(|m| i.model.as_ref().map_or(m.is_default, |id| *id == m.id));
            if !p.connected
                || p.disabled
                || p.answered_at.is_none()
                || !self.hub.may_work(db, &p, ws)?
                || reviewed != backup_revision(db, &p, ws)?
                || (i.model.is_some() && model.is_none())
                || i.effort.is_some_and(|e| !model.is_some_and(|m| m.efforts.contains(&e)))
            {
                return Err(Error::conflict(
                    "The model, server or usual AI changed. Refresh the list and choose again.",
                ));
            }
        }
        if let Some(what) = self.must_agree(&p) {
            return Err(fault::not_agreed(&p.id, &p.name, &what));
        }
        if p.state != ProviderState::Ready {
            hub::usable(&p)?;
            let why = p.reason.unwrap_or_else(|| format!("{} is not ready.", p.name));
            let next =
                p.fix.map_or_else(|| "Connect it first.".into(), |f| format!("{}, then choose it.", f.label));
            return Err(Error::new(Code::NotAllowedNow, why).recovery(next));
        }
        if p.reach.scoped && !store::granted(db, &p.id, c.workspace()?)? {
            return Err(fault::no_access(&p.id));
        }
        let model = i.model.filter(|m| !m.trim().is_empty());
        if let Some(m) = &model
            && !p.models.is_empty()
            && !p.models.iter().any(|x| x.id == *m)
        {
            return Err(fault::no_model(&p.id, &p.name, Some(m)));
        }
        Ok(Choice { provider_id: Some(p.id), model, effort: i.effort })
    }
    pub(super) fn set_backups(&self, c: &Ctx, i: Fallback) -> Result<Choices> {
        let workspace = c.workspace()?;
        let host = c.is_host_owner();
        if i.quota_order.is_some() && !host {
            return Err(Error::new(Code::Denied, "Only the owner can use this."));
        }
        let changed = || Error::conflict("The backup list changed. Reopen it before saving.");
        let all: Vec<_> = i
            .providers
            .into_iter()
            .map(|p| Choice {
                provider_id: Some(p.id),
                model: p.model.filter(|m| !m.trim().is_empty()),
                effort: p.effort,
            })
            .collect();
        let ids: std::collections::BTreeSet<_> = all.iter().map(|c| &c.provider_id).collect();
        if ids.len() != all.len() {
            return Err(Error::invalid("Each provider can be in the list once."));
        }
        c.write(|tx| {
            let current = choices(tx, host)?;
            let saved = current.fallback;
            if i.quota_revision != current.quota_revision
                && (i.quota_revision.is_some() || i.quota_order.is_some())
            {
                return Err(changed());
            }
            if i.quota_order.is_some() && (i.previous.is_none() || i.quota_revision.is_none() || all != saved)
            {
                return Err(changed());
            }
            if i.previous.as_ref().is_some_and(|seen| seen != &saved)
                || (i.reviewed.is_some() && i.previous.is_none())
            {
                return Err(changed());
            }
            // Keep the owner's direct initial setup command. Omitting both fields
            // must never restore a removed recipient or replace an existing list.
            if i.previous.is_none() && !all.is_empty() && (!saved.is_empty() || last_edit(tx)?.is_some()) {
                return Err(changed());
            }
            // Unchanged picks may be usable only in a different workspace.
            let mut reviewed = i.reviewed.unwrap_or_default().into_iter();
            for pick in all.iter().filter(|pick| !saved.contains(pick)) {
                self.hub.check_pick(tx, workspace, pick)?;
                let p = store::get(tx, pick.provider_id.as_deref().unwrap_or_default())?;
                if i.previous.is_some() {
                    if reviewed.next() != Some(backup_revision(tx, &p, workspace)?) {
                        return Err(changed());
                    }
                } else if p.reach.replaces.is_some() {
                    return Err(changed());
                }
            }
            if reviewed.next().is_some() {
                return Err(changed());
            }
            // A new list never inherits a previous decision to reorder it.
            if let Some(enabled) = i.quota_order {
                store::set_quota_order(tx, enabled)?;
            } else if all != saved {
                store::set_quota_order(tx, false)?;
            }
            store::set_fallback(tx, &all)?;
            choices(tx, host)
        })
    }
}

impl hub::ProviderHub {
    /// Check the exact account shown by providers.list, without changing the backup list.
    pub fn reviewed_pick(&self, db: &Connection, ws: &str, choice: &Choice, revision: &str) -> Result<bool> {
        self.check_pick(db, ws, choice)?;
        let resolved = self.resolve_in(db, ws, choice)?;
        let p = store::get(db, &resolved.provider_id)?;
        Ok(backup_revision(db, &p, ws)? == revision)
    }
}
