//! Direct Go inference is separate from the installed OpenCode program. The latter can
//! share a daemon, tools and credentials with the owner's own sessions.
//! https://opencode.ai/docs/console/go/ and https://opencode.ai/inference/go/v1/models
use super::{Desk, Look, Provider, ops, roster, store, usage};
use crate::fault;
use crate::hub::Choice;
use crate::models::{Api, KeySource, Kind};
use crate::runtime::{PromptGuard, Runtime, ToolHost};
use chausar_kernel::{Ctx, Db, Error, Result, new_id, rusqlite::Connection};
use schemars::JsonSchema;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::sync::Arc;
use std::time::Duration;

pub(crate) const ID: &str = "opencode-go";
pub(super) const NAME: &str = "OpenCode Go";
pub(super) const BASE: &str = "https://opencode.ai/inference/go/openai/v1";
pub(super) const OP: &str = "providers.connect_opencode_go";
const MODELS: &[&str] = &["kimi-k3", "glm-5.3-flash", "qwen3.8-flash"];

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct ConnectGo {
    /// The host owner's current work_revision, including the previous usual AI.
    reviewed: String,
    agreed: bool,
    model: String,
    /// Omit to retest the current connection without changing access.
    key: Option<String>,
    use_as_default: bool,
}

pub(super) fn owner(c: &Ctx) -> Result<()> {
    if !c.is_host_owner()
        || c.is_local_script()
        || c.is_optional_fetch()
        || c.approval().is_some()
        || c.model_request().is_some()
    {
        return Err(fault::no_access(ID));
    }
    Ok(())
}

fn changed() -> Error {
    Error::conflict("The model, server or usual AI changed. Refresh the list and choose again.")
}

impl Desk {
    pub(super) fn go_revision(&self, db: &Connection, c: &Ctx, p: &Provider) -> Result<String> {
        let review = self.continuity(db, p, c)?;
        let usual = store::list(db)?.into_iter().find(|p| p.default).map(|p| (p.id, p.reach.client_id));
        // A replacement resets every other grant. A grant made elsewhere since opening
        // the dialog needs a fresh review, even when the current business did not change.
        c.workspace()?;
        let mut query = db
            .prepare("SELECT workspace_id FROM provider_allowed WHERE provider_id=? ORDER BY workspace_id")?;
        let grants = query
            .query_map([ID], |row| row.get::<_, String>(0))?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        let scope = (review.revision, grants, usual, store::choices(db)?.default);
        Ok(hex::encode(Sha256::digest(serde_json::to_vec(&scope)?)))
    }

    pub(super) async fn connect_go(&self, c: &Ctx, i: ConnectGo) -> Result<Provider> {
        owner(c)?;
        let ws = c.workspace()?;
        if !i.agreed || !MODELS.contains(&i.model.as_str()) {
            return Err(changed());
        }
        let entry = self.hub.entry(ID).ok_or_else(changed)?;
        let _one = entry.trying.try_lock().map_err(|_| changed())?;
        let check = |db: &Connection| {
            let p = store::get(db, ID)?;
            if self.go_revision(db, c, &p)? != i.reviewed
                || !p.reach.scoped
                || (p.connected && !store::granted(db, ID, ws)?)
            {
                return Err(changed());
            }
            Ok(p)
        };
        let p = c.read(check)?;
        let listed = self.listed(&p).ok_or_else(changed)?;
        let roster::Make::Go(base) = &listed.make else { return Err(changed()) };
        let replacing = i.key.is_some();
        let mut reach = p.reach.clone();
        let key = if let Some(value) = &i.key {
            let value = value.trim();
            if value.is_empty()
                || !value.bytes().all(|b| b.is_ascii_alphanumeric() || b"-._~+/=".contains(&b))
            {
                return Err(Error::invalid("That does not look like a key."));
            }
            super::service::safe_label(Some(value), &[&i.model, NAME, BASE])?;
            reach.replace_client(p.connected);
            reach.key_id = Some(new_id("slot"));
            reach.manual_model = Some(i.model.clone());
            ops::good_key(value)?
        } else {
            if !p.connected || p.manual_model.as_ref() != Some(&i.model) {
                return Err(changed());
            }
            roster::saved_key(&c.k, &listed, &reach)()?.ok_or_else(changed)?
        };
        let api = Arc::new(adapter(base, roster::this_key(Some(key.clone())), &reach, None)?.verify_model());
        let mut health = crate::backend::Health::new(crate::backend::Found::Proven);
        health.models = api.models().await?;
        health.capabilities = Some(api.capabilities());
        c.before_acting()?;
        c.read(check)?;
        let deadline = tokio::time::Instant::now() + Duration::from_secs(60);
        let (desk, ctx, revision) = (self.clone(), c.clone(), i.reviewed.clone());
        let guard: PromptGuard = Arc::new(move || {
            ctx.before_acting()?;
            ctx.read(|db| {
                let now = store::get(db, ID)?;
                if desk.go_revision(db, &ctx, &now)? != revision {
                    return Err(changed());
                }
                Ok(())
            })
        });
        let proof = Self::probe_selected(c, ws, ID, i.model.clone(), api, deadline, Some(guard)).await?;
        c.write(|tx| {
            check(tx)?;
            if replacing {
                if !i.use_as_default {
                    store::keep_default(tx)?;
                }
                store::set_reach(tx, ID, &reach)?;
                store::start_over(tx, ID)?;
                c.k.vault().remove_prefix(tx, &roster::key_name(ID))?;
                c.k.vault().put(tx, &roster::credential_name(ID, &reach), &key)?;
                tx.execute("DELETE FROM provider_allowed WHERE provider_id=?", [ID])?;
                store::allow(tx, ID, ws, true)?;
                store::connect(tx, ID)?;
                store::apply(tx, ID, &health, Look::Check)?;
            }
            store::outcome(tx, ID, Some(&reach.client_id), None)?;
            usage::record(tx, &proof)?;
            if i.use_as_default || p.default {
                store::set_default(
                    tx,
                    &Choice { provider_id: Some(ID.into()), model: Some(i.model.clone()), effort: None },
                )?;
            }
            Ok(())
        })?;
        if replacing {
            self.install(&c.k, &p, &reach, listed.build_saved(&c.k, &reach)?)?;
        }
        c.read(|db| store::get(db, ID))
    }
}

pub(super) fn adapter(base: &str, key: KeySource, reach: &store::Reach, db: Option<Db>) -> Result<Api> {
    let model = reach.manual_model.as_deref().unwrap_or(MODELS[0]);
    if !MODELS.contains(&model) {
        return Err(changed());
    }
    Ok(Api::new(ID, NAME, Kind::Compatible, base, key)?
        .with_manual_model(Some(model.into()))
        .with_go(Access { db, client: reach.client_id.clone() }))
}

/// Routing only. No ACP session, CLI settings, email, workspace name or raw chat ID leaves here.
#[derive(Clone)]
pub(crate) struct Access {
    db: Option<Db>,
    client: String,
}
impl Access {
    pub(crate) fn session(
        &self,
        workspace: Option<&str>,
        host: &dyn ToolHost,
        guard: &mut Option<PromptGuard>,
    ) -> Result<String> {
        // A candidate uses only its one-shot key, before any saved client exists.
        let Some(db) = &self.db else { return Ok(new_id("go")) };
        let ws = workspace.ok_or_else(|| fault::no_access(ID))?.to_owned();
        let db = db.clone();
        let client = self.client.clone();
        let current = move || {
            db.read(|db| {
                let p = store::get(db, ID)?;
                if !p.connected || p.disabled || p.reach.client_id != client || !store::granted(db, ID, &ws)?
                {
                    return Err(fault::no_access(ID));
                }
                Ok(db.query_row(
                    "SELECT coalesce(max(seq),0) FROM events WHERE topic='providers' AND entity_id=?
                 AND workspace_id=? AND kind='access_revoked'",
                    [ID, &ws],
                    |r| r.get::<_, i64>(0),
                )?)
            })
        };
        let grant = current()?;
        let previous = guard.take();
        *guard = Some(Arc::new(move || {
            if current()? != grant {
                return Err(fault::no_access(ID));
            }
            previous.as_ref().map_or(Ok(()), |check| check())
        }));
        let Some(chat) = host.conversation_scope() else { return Ok(new_id("go")) };
        let scope = (&self.client, workspace, grant, chat);
        Ok(hex::encode(Sha256::digest(serde_json::to_vec(&scope)?)))
    }
}
