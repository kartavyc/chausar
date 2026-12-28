//! Test the owner's exact selection before allowing it to take work.
//! Discovery alone (even a "loaded" status) never sends a prompt.
use super::store::Provider;
use super::{Desk, Look, ops::payer, roster, store, usage};
use crate::{
    backend::{Backend, Found},
    hub::Choice,
    models::{Api, Kind},
    runtime::ModelInfo,
};
use chausar_kernel::{Actor, Code, Ctx, Dispatch, Error, Result, rusqlite};
use schemars::JsonSchema;
use serde::Deserialize;
use std::sync::Arc;

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct LocalPick {
    id: String,
    address: String,
    model: String,
    revision: String,
    connected: bool,
    /// Effective previous default, including the only enabled provider.
    previous: Option<Choice>,
}
fn changed() -> Error {
    Error::conflict("The model, server or usual AI changed. Refresh the list and choose again.")
}
impl LocalPick {
    fn exact(&self, models: &[ModelInfo]) -> Result<()> {
        let mut found = models.iter().filter(|m| m.id == self.model);
        let host = found.next().and_then(|m| m.hosted.as_ref()).ok_or_else(changed)?;
        if found.next().is_some() || host.revision != self.revision {
            return Err(changed());
        }
        Ok(())
    }
    fn check(&self, db: &rusqlite::Connection, kind: Kind) -> Result<Provider> {
        let p = store::get(db, &self.id)?;
        let old = match store::choices(db)?.default {
            Some(value) => Some(value),
            None => store::list(db)?
                .into_iter()
                .find(|p| p.default)
                .map(|p| Choice { provider_id: Some(p.id), ..Default::default() }),
        };
        if p.custom
            || p.reach.scoped
            || p.connected != self.connected
            || old != self.previous
            || p.base_url.as_deref().unwrap_or(kind.address()) != self.address
        {
            return Err(changed());
        }
        self.exact(&p.models)?;
        Ok(p)
    }
}
impl Desk {
    pub(super) async fn choose_local(&self, c: &Ctx, i: LocalPick) -> Result<Provider> {
        if !matches!(c.actor, Actor::Owner) {
            return Err(Error::new(Code::Denied, "Only the owner can choose the usual AI."));
        }
        let workspace = payer(c)?;
        let kind = match i.id.as_str() {
            "lmstudio" => Kind::LmStudio,
            "ollama" => Kind::Ollama,
            _ => return Err(changed()),
        };
        let e = self.hub.entry(&i.id).ok_or_else(changed)?;
        let _one = e.trying.try_lock().map_err(|_| changed())?;
        let p = c.read(|db| i.check(db, kind))?;
        let listed = self.listed(&p).filter(|l| l.api() == Some(kind)).ok_or_else(changed)?;
        if super::service::model_id(&i.model)?.as_deref() != Some(i.model.as_str()) {
            return Err(changed());
        }
        // Pin the account and URL for the whole test. A key replaced while
        // discovery is running must not follow the old address.
        let key = roster::saved_key(&c.k, &listed, &p.reach)()?;
        let api = Arc::new(
            Api::new(&p.id, &p.name, kind, &i.address, roster::this_key(key.clone()))?.verify_model(),
        );
        let unchanged = |db: &rusqlite::Connection| -> Result<()> {
            let now = i.check(db, kind)?;
            if now.reach != p.reach || now.disabled != p.disabled {
                return Err(changed());
            }
            Ok(())
        };
        let health = api.check().await;
        if health.found != Found::Proven {
            return Err(changed());
        }
        i.exact(&health.models)?;
        c.read(unchanged)?;
        if roster::saved_key(&c.k, &listed, &p.reach)()?.as_ref().map(|k| k.expose())
            != key.as_ref().map(|k| k.expose())
        {
            return Err(changed());
        }
        // Each explicit click authorises one tiny probe. Only its identity and
        // outcome belong in a receipt, never a key, URL, prompt or response.
        let mut verified = None;
        c.external(
            "providers.choose_local",
            &chausar_kernel::new_id("probe"),
            "Test an AI provider",
            serde_json::json!({"provider":i.id,"revision":i.revision}),
            || async {
                match Self::probe(&c.k, &workspace, &i.id, Some(i.model.clone()), api.clone(), None).await {
                    Ok(usage) => {
                        verified = Some(Ok(usage));
                        Dispatch::Confirmed(serde_json::json!({"verified":true}))
                    }
                    Err(e) if e.code == Code::Conflict => {
                        verified = Some(Err(e));
                        Dispatch::Confirmed(serde_json::json!({"verified":false}))
                    }
                    Err(e)
                        if matches!(
                            e.code,
                            Code::Timeout | Code::Unavailable | Code::Cancelled | Code::Uncertain
                        ) =>
                    {
                        Dispatch::Unknown("It did not answer in time.".into())
                    }
                    Err(e) => Dispatch::Rejected(e),
                }
            },
        )
        .await?;
        let usage = verified.ok_or_else(changed)??;
        c.write(|tx| usage::record(tx, &usage))?;
        // The provider may have replaced the model or its prices while it loaded.
        let after = api.check().await;
        if after.found != Found::Proven {
            return Err(changed());
        }
        i.exact(&after.models)?;
        if roster::saved_key(&c.k, &listed, &p.reach)()?.as_ref().map(|k| k.expose())
            != key.as_ref().map(|k| k.expose())
        {
            return Err(changed());
        }
        c.write(|tx| {
            unchanged(tx)?;
            store::connect(tx, &p.id)?;
            store::apply(tx, &p.id, &after, Look::Check)?;
            store::outcome(tx, &p.id, Some(&p.reach.client_id), None)?;
            store::set_default(
                tx,
                &Choice { provider_id: Some(p.id.clone()), model: Some(i.model.clone()), effort: None },
            )?;
            store::get(tx, &p.id)
        })
    }
}
