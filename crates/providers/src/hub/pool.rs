//! Read-only candidates for an owner's primary-account review. A shared backup
//! or a newly connected account is never itself permission to join a pool.
use super::{Choice, Connection, ProviderHub, Resolved, store};
use crate::manage::{Provider, selection};
use chausar_kernel::Result;
use sha2::{Digest, Sha256};

pub struct PoolMember {
    pub choice: Choice,
    pub name: String,
    pub account: Option<String>,
    pub revision: String,
    /// Basis points in the tightest current window. None means unknown.
    pub remaining: Option<u16>,
}

impl ProviderHub {
    fn pool_member(&self, db: &Connection, p: Provider, r: &Resolved) -> Option<PoolMember> {
        let entry = self.entry(&p.id)?;
        let backend = entry.backend?;
        if !self.managed
            || p.disabled
            || p.answered_at.is_none()
            || p.reach.client_id != r.client_id
            || entry.client_id != r.client_id
            || !std::sync::Arc::ptr_eq(&entry.runtime, &r.base_runtime)
            || entry.signing_in.lock().ok()?.is_some()
            || !db
                .prepare_cached(
                    "SELECT 1 FROM providers p JOIN workspaces w ON w.id=?2
                WHERE p.id=?1 AND w.state='active' AND (p.workspace_id IS NULL OR p.workspace_id=w.id)",
                )
                .ok()?
                .exists([&p.id, &r.workspace])
                .ok()?
        {
            return None;
        }
        let service = if backend.codex().is_some() {
            let label = p.account.as_deref()?;
            let (email, plan) = label.split_once(", ChatGPT ")?;
            if !email.contains('@')
                || !matches!(plan, "Free" | "Go" | "Plus" | "Pro")
                || p.known_as.as_ref()? != &store::mark(label)
                || p.reach.codex_owner.as_ref().is_some_and(|owner| owner != &crate::codex::owner_key(label))
            {
                return None;
            }
            None
        } else {
            Some(backend.quota_service()?)
        };
        let mut matches = p.models.iter().filter(|m| r.model.as_ref().map_or(m.is_default, |id| *id == m.id));
        let model = matches.next()?;
        if model.id.trim().is_empty()
            || matches.next().is_some()
            || p.models.iter().filter(|m| m.id == model.id).count() != 1
        {
            return None;
        }
        let choice =
            Choice { provider_id: Some(p.id.clone()), model: Some(model.id.clone()), effort: r.effort };
        self.check_pick(db, &r.workspace, &choice).ok()?;
        let edit = selection::last_account_edit(db, &p.id, &r.workspace).ok()?;
        let review = (&r.workspace, &choice, &p.name, &p.account, &p.reach, edit, format!("{service:?}"));
        let revision = hex::encode(Sha256::digest(serde_json::to_vec(&review).ok()?));
        let remaining = self
            .quota(db, r)
            .filter(|(kind, id, _)| *kind == service && *id == model.id && !p.spent)
            .map(|(_, _, room)| room);
        Some(PoolMember { choice, name: p.name, account: p.account, revision, remaining })
    }

    /// The usual login is first. Others follow by stable provider ID, independent
    /// of display names, connection activity and changes in the quota readings.
    pub fn primary_pool(&self, db: &Connection, ws: &str) -> Result<Vec<PoolMember>> {
        if !self.managed {
            return Ok(vec![]);
        }
        let Ok(default) = self.resolve_in(db, ws, &Choice::default()) else { return Ok(vec![]) };
        let Some(first) = self.pool_member(db, store::get(db, &default.provider_id)?, &default) else {
            return Ok(vec![]);
        };
        let service = |id: &str| self.entry(id)?.backend?.quota_service();
        let mut members = vec![first];
        for p in store::list(db)? {
            if p.id == default.provider_id
                || service(&p.id) != service(&default.provider_id)
                || self.is_codex(&p.id) != self.is_codex(&default.provider_id)
            {
                continue;
            }
            let pick = Choice { provider_id: Some(p.id.clone()), ..members[0].choice.clone() };
            if let Ok(r) = self.resolve_in(db, ws, &pick)
                && let Some(member) = self.pool_member(db, p, &r)
            {
                members.push(member);
            }
        }
        members[1..].sort_by(|a, b| a.choice.provider_id.cmp(&b.choice.provider_id));
        Ok(members)
    }

    /// Continuations need the original login and model, even after the default
    /// changes. Quota is a selection signal, never a renewed access grant.
    pub fn checked_pool_pick(&self, db: &Connection, ws: &str, r: &Resolved) -> Option<PoolMember> {
        if ws != r.workspace {
            return None;
        }
        let p = store::get(db, &r.provider_id).ok()?;
        if !self.may_work(db, &p, ws).ok()? {
            return None;
        }
        self.pool_member(db, p, r)
    }

    pub fn matches_personal_login(&self, db: &Connection, id: &str, digest: &str) -> bool {
        store::get(db, id)
            .ok()
            .and_then(|p| p.account)
            .is_some_and(|label| hex::encode(Sha256::digest(label)) == digest)
    }
}
