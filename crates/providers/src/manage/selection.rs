//! The owner's ordered backups and the model chosen for each account.
use super::{
    Desk,
    store::{self, Choices, ProviderState},
};
use crate::{
    fault,
    hub::{self, Choice},
    runtime::Effort,
};
use chausar_kernel::{Code, Ctx, Error, Result};
use schemars::JsonSchema;
use serde::Deserialize;

#[derive(Deserialize, JsonSchema)]
pub(super) struct Pick {
    id: String,
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    effort: Option<Effort>,
}
#[derive(Deserialize, JsonSchema)]
pub(super) struct Fallback {
    /// Tried in this order. Empty switches it off.
    providers: Vec<Pick>,
    /// Exact saved order seen by the editor, including model and thinking level.
    #[serde(default)]
    previous: Option<Vec<Choice>>,
}

impl Desk {
    /// Only something that can be used now, with a model it has.
    pub(super) fn pick(&self, c: &Ctx, i: Pick, must_be_connected: bool) -> Result<Choice> {
        let p = c.read(|db| store::get(db, &i.id))?;
        if let Some(what) = self.must_agree(&p) {
            return Err(fault::not_agreed(&p.id, &p.name, &what));
        }
        if must_be_connected || p.state != ProviderState::Ready {
            hub::usable(&p)?;
        }
        if p.state != ProviderState::Ready {
            let why = p.reason.unwrap_or_else(|| format!("{} is not ready.", p.name));
            let next =
                p.fix.map_or_else(|| "Connect it first.".into(), |f| format!("{}, then choose it.", f.label));
            return Err(Error::new(Code::NotAllowedNow, why).recovery(next));
        }
        if p.reach.scoped && !c.read(|db| store::granted(db, &p.id, c.workspace()?))? {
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
        let saved = c.read(store::choices)?.fallback;
        let all = i
            .providers
            .into_iter()
            .map(|p| {
                // Existing entries may only work in another workspace. Preserve them untouched.
                let unchanged = saved.iter().find(|s| {
                    s.provider_id.as_ref() == Some(&p.id) && s.model == p.model && s.effort == p.effort
                });
                match unchanged {
                    Some(current) => Ok(current.clone()),
                    None => self.pick(c, p, true),
                }
            })
            .collect::<Result<Vec<_>>>()?;
        let ids: std::collections::BTreeSet<_> = all.iter().map(|c| &c.provider_id).collect();
        if ids.len() != all.len() {
            return Err(Error::invalid("Each provider can be in the list once."));
        }
        c.write(|tx| {
            let current = store::choices(tx)?.fallback;
            if current != saved || i.previous.is_some_and(|seen| seen != current) {
                return Err(Error::conflict("The backup list changed. Reopen it before saving."));
            }
            store::set_fallback(tx, &all)?;
            store::choices(tx)
        })
    }
}
