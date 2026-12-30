//! Compare only adjacent eligible shared backups with the same service, model
//! and thinking level. A missing reading preserves that account's position.
use super::{Connection, ProviderHub, Resolved, store};
use crate::models::Kind;

impl ProviderHub {
    pub(super) fn quota(&self, db: &Connection, resolved: &Resolved) -> Option<(Option<Kind>, String, u16)> {
        let entry = self.entry(&resolved.provider_id)?;
        if entry.client_id != resolved.client_id
            || !std::sync::Arc::ptr_eq(&entry.runtime, &resolved.base_runtime)
        {
            return None;
        }
        let model = match &resolved.model {
            Some(model) => model.clone(),
            None => {
                let p = store::get(db, &resolved.provider_id).ok()?;
                p.models.into_iter().find(|m| m.is_default)?.id
            }
        };
        let backend = entry.backend?;
        if let Some(codex) = backend.codex() {
            let now = codex.clock.now();
            let p = store::get(db, &resolved.provider_id).ok()?;
            let checked = store::review_plan_checked(db, &p.id).ok()??;
            if p.checked_at != Some(checked)
                || !(0..chausar_kernel::MINUTE).contains(&now.checked_sub(checked)?)
                || p.spent
                || p.account.is_none()
                || p.models.iter().filter(|m| m.id == model).count() != 1
                || entry.signing_in.lock().ok()?.is_some()
            {
                return None;
            }
            let room = self.review_plan_remaining(db, resolved, now).ok()??;
            return Some((None, model, u16::from(room) * 100));
        }
        let (service, remaining) = backend.fallback_quota(&resolved.workspace, &model)?;
        Some((Some(service), model, remaining))
    }

    pub(super) fn prefer_quota(
        &self,
        db: &Connection,
        mut best: Resolved,
        rest: impl Iterator<Item = Resolved>,
    ) -> Resolved {
        let Some((service, model, mut room)) = self.quota(db, &best) else { return best };
        for next in rest {
            let Some((other, selected, left)) = self.quota(db, &next) else { break };
            if service != other || model != selected || best.effort != next.effort {
                break;
            }
            if left > room {
                best = next;
                room = left;
            }
        }
        best
    }
}
