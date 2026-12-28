//! Compare only adjacent eligible shared backups with the same service, model
//! and thinking level. A missing reading preserves that account's position.
use super::{Connection, ProviderHub, Resolved, store};
use crate::models::Kind;

impl ProviderHub {
    fn quota(&self, db: &Connection, resolved: &Resolved) -> Option<(Kind, String, u16)> {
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
        let (service, remaining) = entry.backend?.fallback_quota(&resolved.workspace, &model)?;
        Some((service, model, remaining))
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
