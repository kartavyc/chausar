//! `providers.*` and `usage.*`.

use super::own::{Add, CUSTOM_TEST_LIMIT, Hosts};
use super::selection::{DefaultPick, Fallback};
use super::store::{self, Provider, ProviderKind, ProviderState, Reach};
use super::usage::{self, Span, UsageRow};
use super::{Desk, Look, opencode_go, roster, why};
use crate::backend::*;
use crate::models;
use crate::runtime::Runtime;
use crate::{fault, hub::Choice};
use chausar_kernel::{Actor, ById, Code, Ctx, DONE, Done, Effect, Empty, Error, Op, Result, Secret, Setup};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tokio::time::Instant;

#[derive(Deserialize, JsonSchema)]
struct Detect {
    /// Only this provider. All of them if left out.
    #[serde(default)]
    id: Option<String>,
    /// Only check the named, authorized plan. Never scan other providers.
    #[serde(default)]
    plan: Option<super::plan::PlanCheck>,
}
#[derive(Deserialize, JsonSchema)]
pub struct Connect {
    pub id: String,
    #[serde(default)]
    pub reviewed_connection: Option<String>,
    /// For services paid with a key. Kept encrypted and never shown again.
    #[serde(default)]
    pub key: Option<String>,
    /// Only if it is not at its usual address.
    #[serde(default)]
    pub base_url: Option<String>,
    /// For a custom server only. An empty string restores discovery.
    #[serde(default)]
    pub manual_model: Option<String>,
    /// The owner said yes to `reviewed_access`. Required for a provider with `before_connect`.
    #[serde(default)]
    pub agreed: bool,
    /// Exact raw `before_connect` warning the owner reviewed.
    #[serde(default)]
    pub reviewed_access: Option<String>,
}
#[derive(Deserialize, JsonSchema)]
struct Work {
    id: String,
    allowed: bool,
    /// Exact work_revision shown with the program's account and warning. Revocation needs no review.
    #[serde(default)]
    reviewed: Option<String>,
}
#[derive(Deserialize, JsonSchema)]
struct SavedConnection {
    id: String,
    #[serde(default)]
    reviewed_connection: Option<String>,
}
#[derive(Deserialize, JsonSchema)]
struct SignInTo {
    id: String,
    #[serde(default)]
    reviewed_connection: Option<String>,
    /// `code` when the engine runs on another computer than the browser.
    #[serde(default)]
    way: SignInWay,
    /// Exact raw `before_connect` warning the owner agreed to before signing in.
    #[serde(default)]
    reviewed_access: Option<String>,
}
#[derive(Deserialize, JsonSchema)]
struct Test {
    id: String,
    #[serde(default)]
    model: Option<String>,
}
#[derive(Serialize, JsonSchema)]
struct Tested {
    ok: bool,
    /// What went wrong and what to do, in plain words.
    message: Option<String>,
    provider: Provider,
}

pub(super) fn require_access_review(
    id: &str,
    name: &str,
    warning: Option<&str>,
    reviewed_access: Option<&str>,
) -> Result<()> {
    if let Some(warning) = warning
        && reviewed_access != Some(warning)
    {
        return Err(fault::not_agreed(id, name, warning));
    }
    Ok(())
}

/// How far a provider is from doing work, nearest first.
fn rank(p: &Provider) -> u8 {
    match p.state {
        ProviderState::Ready => 0,
        ProviderState::NeedsSignIn => 3,
        ProviderState::NotInstalled => 4,
        ProviderState::Off | ProviderState::Unhealthy if p.account.is_some() => 1,
        ProviderState::Off | ProviderState::Unhealthy => 2,
    }
}

impl Desk {
    fn disclose(&self, p: &mut Provider) {
        if let Some(b) = self.hub.entry(&p.id).and_then(|e| e.backend) {
            p.note = b.caution();
            p.before_connect = b.before();
        }
    }

    fn show(&self, c: &Ctx, mut p: Provider) -> Provider {
        p.prompt_cache = super::prompt_cache::show(self, c, &p).ok();
        self.disclose(&mut p);
        if p.id == opencode_go::ID && opencode_go::owner(c).is_ok() {
            p.work_revision = c.read(|db| self.go_revision(db, c, &p)).ok();
        }
        if matches!(c.actor, Actor::Owner)
            && p.kind == ProviderKind::Program
            && (p.note.is_some() || p.before_connect.is_some())
            && let Ok(ws) = c.workspace()
        {
            p.work_revision = c.read(|db| super::selection::work_revision(db, &p, ws, c.k.now())).ok();
        }
        if let (Some(_), Ok(w)) = (&p.note, c.workspace()) {
            p.works_here = c.read(|db| store::allowed(db, &p.id, w)).unwrap_or(Some(false));
        }
        if p.reach.scoped {
            p.works_here = Some(
                c.workspace()
                    .ok()
                    .is_some_and(|ws| c.read(|db| store::granted(db, &p.id, ws)).unwrap_or(false)),
            );
        }
        // A disabled server is not contacted by discovery. Hide its obsolete
        // list until the owner explicitly asks to connect and list it again.
        if p.disabled && matches!(p.id.as_str(), "lmstudio" | "ollama") {
            p.models.clear();
        }
        p.key_page =
            p.service.and_then(|s| s.kind().key_page()).or_else(|| roster::key_page(&p.id)).map(Into::into);
        if matches!(p.id.as_str(), "hermes" | "antigravity" | "opencode")
            && (!p.connected
                || p.state == ProviderState::NeedsSignIn
                || (p.works_here == Some(false) && !matches!(c.actor, Actor::Owner)))
        {
            p.models.clear();
        }
        // A health check can keep old windows. Only the owner's latest
        // successful plan check can say anything about extra credits.
        if p.limits.iter().any(|l| l.credits_available.is_some())
            && (!matches!(c.actor, Actor::Owner)
                || (p.id != "codex" && p.codex_account.is_none())
                || p.disabled
                || p.spent
                || p.checked_at.is_none()
                || c.read(|db| store::review_plan_checked(db, &p.id)).ok().flatten() != p.checked_at)
        {
            for limit in &mut p.limits {
                limit.credits_available = None;
            }
        }
        if !matches!(c.actor, Actor::Owner) {
            p.hosts.clear();
            (p.account, p.base_url) = (None, None);
        } else if p.connected
            && !p.disabled
            && let Some(entry) = self.hub.entry(&p.id)
        {
            p.continuity = c.read(|db| self.continuity(db, &p, c)).ok();
            if p.works_here != Some(false)
                && p.state == ProviderState::Ready
                && let Ok(ws) = c.workspace()
            {
                p.backup_revision = c.read(|db| super::selection::backup_revision(db, &p, ws)).ok();
            }
            p.approval_review_models = p
                .models
                .iter()
                .filter(|m| super::approval_review::supports(&*entry.runtime, &m.id, c.k.now()))
                .map(|m| m.id.clone())
                .collect();
        }
        p
    }
    /// Those Chausar can hold come first; among them the one that answered, then signed in, then
    /// installed, then waiting for a sign-in, then not installed. Ties keep the order they were added.
    fn list(&self, c: &Ctx) -> Result<Vec<Provider>> {
        let all = c.read(store::list)?;
        let mut all: Vec<(bool, Provider)> = all
            .into_iter()
            .filter_map(|p| {
                let held = self.hub.entry(&p.id)?.backend.is_none_or(|b| b.before().is_none());
                let shown = self.show(c, p);
                if shown.reach.scoped && shown.works_here != Some(true) && !matches!(c.actor, Actor::Owner) {
                    return None;
                }
                Some((!held, shown))
            })
            .collect();
        all.sort_by_key(|(loose, p)| (*loose, rank(p)));
        Ok(all.into_iter().map(|(_, p)| p).collect())
    }

    pub async fn connect(&self, c: &Ctx, i: Connect) -> Result<Provider> {
        self.connect_with_model(c, i, None, false).await
    }

    pub(super) async fn connect_with_model(
        &self,
        c: &Ctx,
        i: Connect,
        test_model: Option<String>,
        use_as_first_default: bool,
    ) -> Result<Provider> {
        if i.id == opencode_go::ID {
            return Err(fault::no_access(&i.id));
        }
        let reviewed = |db: &chausar_kernel::rusqlite::Connection| {
            self.reviewed_connection(db, &i.id, i.reviewed_connection.as_deref(), c)
        };
        let p = c.read(|db| {
            reviewed(db)?;
            store::get(db, &i.id)
        })?;
        if p.reach.registry.is_some() {
            super::registry::owner(c)?;
        }
        let listed = self.listed(&p).ok_or_else(|| Error::not_found("provider", &i.id))?;
        let local = matches!(listed.api(), Some(models::Kind::Ollama | models::Kind::LmStudio));
        let compatible = listed.api() == Some(models::Kind::Compatible);
        let guard = if local { self.hub.entry(&p.id) } else { None };
        let _one = guard
            .as_ref()
            .map(|e| {
                e.trying.try_lock().map_err(|_| {
                    Error::conflict(
                        "The model, server or usual AI changed. Refresh the list and choose again.",
                    )
                })
            })
            .transpose()?;
        let key = i.key.as_deref().map(str::trim).filter(|k| !k.is_empty());
        if p.service.is_some() && i.base_url.is_some() {
            return Err(Error::invalid("A named account uses its provider’s own address."));
        }
        if i.manual_model.is_some() && !compatible {
            return Err(Error::invalid("Enter a model name only for a custom server."));
        }
        let Some(api) = listed.api() else {
            if key.is_some() || i.base_url.is_some() {
                return Err(Error::invalid(format!(
                    "{} has its own sign-in and takes no key or address here.",
                    p.name
                )));
            }
            let backend = self.backend(&p.id)?;
            let reviewed_access = i.reviewed_access.as_deref().filter(|_| i.agreed);
            require_access_review(&p.id, &p.name, backend.before().as_deref(), reviewed_access)?;
            if matches!(p.id.as_str(), "hermes" | "antigravity" | "opencode") && !p.custom {
                return self.connect_catalog(c, &p, &*backend).await;
            }
            backend.signed_in().await?;
            c.write(|tx| {
                reviewed(tx)?;
                store::connect(tx, &p.id)
            })?;
            return self.prove(&c.k, &payer(c)?, &p.id).await;
        };
        super::service::safe_label(
            key,
            &[
                &p.name,
                i.base_url.as_deref().unwrap_or_default(),
                i.manual_model.as_deref().unwrap_or_default(),
                test_model.as_deref().unwrap_or_default(),
            ],
        )?;
        let key = key.map(good_key).transpose()?;
        let base = match i.base_url.as_deref().map(str::trim) {
            None => p.reach.base_url.clone(),
            Some("") => String::new(),
            Some(u) => models::address(u)?,
        };
        let moved = base != p.reach.base_url;
        let manual = match &i.manual_model {
            Some(id) => super::service::model_id(id)?,
            None if moved => None,
            None => p.manual_model.clone(),
        };
        let changed = manual != p.manual_model;
        let workspace = if p.reach.scoped { c.workspace()?.to_string() } else { payer(c)? };
        if p.reach.scoped && p.connected && !c.read(|db| store::granted(db, &p.id, &workspace))? {
            return Err(fault::no_access(&p.id));
        }
        // A key belongs to the address it was entered for. It never follows to another one.
        let source = match (&key, moved) {
            (Some(k), _) => roster::this_key(Some(k.clone())),
            (None, true) => roster::this_key(None),
            (None, false) => roster::saved_key(&c.k, &listed, &p.reach),
        };
        if compatible {
            let credential = source()?;
            super::service::safe_label(
                credential.as_ref().map(Secret::expose),
                &[&base, manual.as_deref().unwrap_or_default()],
            )?;
        }
        if key.is_some() && !base.is_empty() {
            chausar_net::secret::may_carry_text(&base)?;
        }
        let mut reach = Reach { base_url: base, manual_model: manual.clone(), ..p.reach.clone() };
        let old_url = p.base_url.as_deref().unwrap_or(api.address());
        let new_url =
            if reach.base_url.is_empty() { api.address().to_owned() } else { reach.base_url.clone() };
        let new_key = match &key {
            Some(key) => {
                c.k.vault()
                    .get(&roster::credential_name(&p.id, &p.reach))?
                    .is_none_or(|old| old.expose() != key.expose())
            }
            None => false,
        };
        let new_client = new_key || old_url != new_url;
        if new_client {
            reach.replace_client(p.connected);
        }
        if p.custom && (key.is_some() || moved) {
            reach.key_id = key.as_ref().map(|_| chausar_kernel::new_id("slot"));
        }
        let active_workspace = (p.connected && !new_client).then_some(workspace.as_str());
        let deadline = Instant::now() + CUSTOM_TEST_LIMIT;
        let (candidate, health): (std::sync::Arc<dyn Backend>, _) = if let Some(model) = &test_model {
            let candidate = models::Api::new(&p.id, &p.name, api, &new_url, source)?
                .with_server_protocol(reach.protocol)
                .verify_model();
            // Keep the actual lookup error. A failed request proves nothing about the catalogue.
            let models = tokio::time::timeout_at(deadline, candidate.models())
                .await
                .map_err(|_| fault::answer_timeout())??;
            if !models.iter().any(|m| &m.id == model) {
                return Err(Error::conflict("The server's model list changed. Check it and choose again.")
                    .data(serde_json::json!({"need":"fresh_model_list"})));
            }
            let mut health = Health::new(Found::Proven);
            health.models = models;
            health.capabilities = Some(candidate.capabilities());
            (std::sync::Arc::new(candidate), health)
        } else {
            let candidate = listed.build_candidate(&c.k, &reach, source, active_workspace)?;
            let health = candidate.check().await;
            (candidate, health)
        };
        if health.found == Found::NeedsSignIn && (key.is_some() || moved || !p.connected) {
            // Nothing is saved, so a typo does not replace a key that works.
            let e =
                match (&key, moved) {
                    (Some(_), _) => {
                        Error::new(Code::AuthRequired, format!("{} did not accept this key.", p.name))
                            .recovery("Check that you copied all of it and that it has not been revoked.")
                    }
                    (None, true) => {
                        Error::new(Code::AuthRequired, format!("{} needs a key for this address.", p.name))
                            .recovery("Enter its key together with the address.")
                    }
                    (None, false) => Error::new(Code::AuthRequired, format!("{} needs a key.", p.name))
                        .recovery(match listed.api().and_then(|k| k.key_page()) {
                            Some(page) => format!("Make one at {page} and enter it here."),
                            None => "Enter the key its owner gave you.".into(),
                        }),
                };
            return Err(e);
        }
        let replacing = moved || key.is_some() || changed;
        let unchanged = |db: &chausar_kernel::rusqlite::Connection| -> Result<()> {
            reviewed(db)?;
            let current = store::get(db, &p.id)?;
            if current.reach != p.reach
                || current.connected != p.connected
                || current.disabled != p.disabled
                || (p.reach.scoped && p.connected && !store::granted(db, &p.id, &workspace)?)
            {
                return Err(fault::no_access(&p.id));
            }
            Ok(())
        };
        let proof = if let Some(model) = &test_model {
            c.read(unchanged)?;
            Some(Self::probe_selected(c, &workspace, &p.id, model.clone(), candidate, deadline, None).await?)
        } else if manual.is_some() || (!compatible && p.reach.scoped && p.answered_at.is_some() && replacing)
        {
            let deadline = manual.is_some().then_some(deadline);
            Some(Self::probe(&c.k, &workspace, &p.id, manual.clone(), candidate, deadline).await?)
        } else {
            None
        };
        c.write(|tx| {
            // Checking a server takes time. Never undo a change made in another window.
            unchanged(tx)?;
            if (p.reach.scoped || local) && !p.connected {
                store::keep_default(tx)?;
            }
            store::set_reach(tx, &p.id, &reach)?;
            if key.is_some() || moved {
                c.k.vault().remove_prefix(tx, &roster::key_name(&p.id))?;
            }
            if replacing {
                store::start_over(tx, &p.id)?;
            }
            if new_client {
                super::prompt_cache::reset_account(tx, &p.id, None)?;
            } else if p.reach.scoped && key.is_some() {
                super::prompt_cache::reset_account(tx, &p.id, Some(&workspace))?;
            }
            if let Some(key) = &key {
                c.k.vault().put(tx, &roster::credential_name(&p.id, &reach), key)?;
            }
            if p.reach.scoped && (!p.connected || moved || key.is_some()) {
                tx.execute("DELETE FROM provider_allowed WHERE provider_id=?", [&p.id])?;
                store::allow(tx, &p.id, &workspace, true)?;
            }
            if (changed || moved) && p.custom {
                tx.execute(
                    "UPDATE provider_choices SET model=NULL,effort=NULL WHERE provider_id=?",
                    [&p.id],
                )?;
            }
            store::connect(tx, &p.id)?;
            store::apply(tx, &p.id, &health, Look::Check)?;
            if let Some(usage) = &proof {
                store::outcome(tx, &p.id, Some(&reach.client_id), None)?;
                super::usage::record(tx, usage)?;
            }
            // The first work that wakes on this connection must use the model that answered.
            // Check the current choice inside the write, including any edits during the probe.
            if use_as_first_default
                && let Some(model) = &test_model
                && store::choices(tx)?.default.is_none()
                && store::get(tx, &p.id)?.default
            {
                store::set_default(
                    tx,
                    &Choice { provider_id: Some(p.id.clone()), model: Some(model.clone()), effort: None },
                )?;
            }
            Ok(())
        })?;
        let backend = listed.build_saved(&c.k, &reach)?;
        self.install(&c.k, &p, &reach, backend)?;
        // Connecting a model server discloses its list, not consent to load a
        // possibly paid model. Wait for a choice and a separate, explicit test.
        if local || compatible {
            return c.read(|db| store::get(db, &p.id));
        }
        // An accepted key may still have no credit, or no right to the model.
        self.answer(&c.k, &workspace, &p.id).await
    }
}

/// Providers belong to no workspace, but what a test used is counted somewhere: where the owner is,
/// or else in the first one.
pub fn payer(c: &Ctx) -> Result<String> {
    if let Ok(w) = c.workspace() {
        return Ok(w.into());
    }
    let first = "SELECT id FROM workspaces ORDER BY created_at, rowid LIMIT 1";
    c.read(|db| Ok(db.query_row(first, [], |r| r.get(0))?))
}
pub(super) fn good_key(k: &str) -> Result<Secret> {
    if k.len() > 4096 || k.chars().any(|c| c.is_whitespace() || c.is_control() || !c.is_ascii()) {
        return Err(Error::invalid("That does not look like a key.")
            .recovery("Copy the whole key again, without spaces."));
    }
    Ok(Secret::new(k))
}

pub fn register(s: &mut Setup, desk: Desk) {
    /// Give every operation its own handle.
    macro_rules! op {
        ($op:expr, |$d:ident, $c:ident, $i:ident: $I:ty| $body:expr) => {
            let desk = desk.clone();
            s.ops.add($op, move |$c: Ctx, $i: $I| {
                let $d = desk.clone();
                async move { $body }
            });
        };
    }
    op!(
        Op::read("providers.list", "List AI providers")
            .describe("Which AI providers exist, whether each one is ready, and its models. When allowed, looks for missing or updated AI programs. Use providers.recheck to check again immediately."),
        |d, c, _i: Empty| {
            d.hub.refresh_programs(&c, None).await;
            d.list(&c)
        }
    );
    op!(
        Op::new(Effect::Fetch, super::rediscover::OP, "Check for newly installed AI programs")
            .describe("Use when the user asks to look again for a missing or outdated AI program, including when choosing a provider or listing models. Supply its provider ID or omit it to look for all eligible programs. Present means installed and still needs a connection check. An empty list means no matching program needed a check. This never starts or connects a program.")
            .owner_only()
            .timeout(15),
        |d, c, i: super::rediscover::Recheck| d.recheck(&c, i).await
    );
    op!(
        Op::new(Effect::Fetch, "providers.detect", "Look for AI providers")
            .describe("Checks every provider that is not switched off: is it installed, does it answer, who is signed in. Sends no messages to any model.")
            .ui_only()
            .timeout(120),
        |d, c, i: Detect| {
            if let Some(plan) = i.plan {
                let id = i.id.as_deref().ok_or_else(|| fault::no_access("codex"))?;
                d.check_plan(&c, id, plan).await?;
            } else {
                d.detect(&c.k, i.id.as_deref()).await?;
            }
            d.list(&c)
        }
    );
    op!(
        Op::new(Effect::Fetch, "providers.find_local_servers", "Find local model servers")
            .describe("Read the model lists at the default loopback addresses for Ollama and LM Studio. Sends no key or message.")
            .ui_only()
            .owner_only()
            .discover_when(Ctx::is_host_owner)
            .timeout(5),
        |_d, c, i: super::local_servers::Scan| super::local_servers::scan(&c, i).await
    );
    op!(
        Op::new(Effect::Fetch, "providers.acp_catalog", "Browse the public ACP registry")
            .ui_only()
            .owner_only()
            .discover_when(Ctx::is_host_owner)
            .timeout(30),
        |d, c, i: super::registry::AcpCatalog| d.acp_catalog(&c, i).await
    );
    op!(
        Op::new(Effect::Admin, "providers.install_acp", "Install a reviewed ACP program")
            .ui_only()
            .owner_only()
            .discover_when(Ctx::is_host_owner)
            .timeout(420),
        |d, c, i: super::registry::InstallAcp| d.install_acp(&c, i).await.map(|p| d.show(&c, p))
    );
    op!(
        Op::new(Effect::Spend, "providers.choose_local", "Test a selected model and make it the usual AI")
            .ui_only()
            .timeout(240),
        |d, c, i: super::local::LocalPick| d.choose_local(&c, i).await.map(|p| d.show(&c, p))
    );
    op!(
        Op::new(Effect::Spend, opencode_go::OP, "Test and connect OpenCode Go")
            .ui_only()
            .owner_only()
            .discover_when(Ctx::is_host_owner)
            .timeout(75),
        |d, c, i: opencode_go::ConnectGo| d.connect_go(&c, i).await.map(|p| d.show(&c, p))
    );
    op!(
        Op::new(Effect::Admin, "providers.connect", "Connect an AI provider")
            .describe("Allows agents to use this provider. Checks a key before saving it. Hermes and OpenCode list models for a separate test. Other providers send one short test message if no model has answered yet. It is ready only after an answer. When there is a `before_connect` warning, send `agreed: true` and its exact raw text as `reviewed_access`.")
            .ui_only()
            .timeout(240),
        |d, c, i: Connect| d.connect(&c, i).await.map(|p| d.show(&c, p))
    );
    op!(
        Op::new(Effect::Admin, "providers.disconnect", "Switch off an AI provider")
            .describe(
                "Agents can no longer use it. Its saved key is deleted. A named Codex connection keeps its local sign-in and history until removed."
            )
            .ui_only(),
        |d, c, i: SavedConnection| {
            if i.id == opencode_go::ID {
                opencode_go::owner(&c)?;
                if i.reviewed_connection.is_none() { return Err(fault::no_access(&i.id)); }
            }
            let (p, previous) = c.write(|tx| {
                d.reviewed_connection(tx, &i.id, i.reviewed_connection.as_deref(), &c)?;
                c.k.vault().remove_prefix(tx, &roster::key_name(&i.id))?;
                Ok((store::disconnect(tx, &i.id)?, d.backend(&i.id).ok()))
            })?;
            if p.codex_account.is_some() && let Some(entry) = d.hub.entry(&i.id) {
                entry.signing_in.lock().unwrap_or_else(|e| e.into_inner()).take();
            }
            if let Some(b) = previous {
                b.cancel_sign_in().await;
                b.stop().await;
                b.clear().await;
            }
            if matches!(p.id.as_str(), crate::acp::antigravity::ID | opencode_go::ID) {
                let listed = d.listed(&p).ok_or_else(|| Error::not_found("provider", &p.id))?;
                d.install(&c.k, &p, &p.reach, listed.build_saved(&c.k, &p.reach)?)?;
            }
            Ok::<Provider, Error>(d.show(&c, p))
        }
    );
    op!(
        Op::new(Effect::Admin, "providers.add", "Add your own AI provider")
            .describe("Add a separate Codex sign-in, a named key for a supported service, a custom model server, or an Agent Client Protocol program.")
            .ui_only()
            .timeout(240),
        |d, c, i: Add| d.add(&c, i).await.map(|p| d.show(&c, p))
    );
    op!(
        Op::new(Effect::Admin, "providers.set_hosts", "Allow an AI program more addresses")
            .describe("Chausar lets a program like this reach its own service and nothing else. These are added to that, and replace what was added before. Then one short test message follows if it did not work so far.")
            .ui_only()
            .timeout(240),
        |d, c, i: Hosts| d.set_hosts(&c, i).await.map(|p| d.show(&c, p))
    );
    op!(
        Op::new(Effect::Admin, "providers.allow_work", "Let an AI provider work for this business")
            .describe("Allow or stop a named account, custom server or externally controlled program in this workspace.")
            .ui_only(),
        |d, c, i: Work| {
            let w = c.workspace()?.to_string();
            let p = c.write(|tx| {
                if i.id == opencode_go::ID {
                    opencode_go::owner(&c)?;
                    let p = store::get(tx,&i.id)?;
                    if !p.connected || i.reviewed.as_ref()!=Some(&d.go_revision(tx,&c,&p)?) {
                        return Err(Error::conflict("The program changed. Review its access again."));
                    }
                } else if i.allowed {
                    let mut p = store::get(tx, &i.id)?;
                    d.disclose(&mut p);
                    let named = p.codex_account.is_some();
                    if named && (p.state != ProviderState::Ready || p.answered_at.is_none() || p.account.is_none()) {
                        return Err(fault::no_access(&p.id));
                    }
                    let review = named || (p.kind == ProviderKind::Program && p.before_connect.is_some());
                    if (review || i.reviewed.is_some())
                        && (!matches!(c.actor, Actor::Owner)
                            || !p.connected || p.disabled
                            || i.reviewed.as_ref() != Some(&super::selection::work_revision(tx, &p, &w, tx.now)?))
                    {
                        return Err(Error::conflict("The program changed. Review its access again.")
                            .data(serde_json::json!({"need":"agreement"})));
                    }
                }
                store::allow(tx, &i.id, &w, i.allowed)?;
                store::get(tx, &i.id)
            })?;
            Ok::<Provider, Error>(d.show(&c, p))
        }
    );
    op!(
        Op::new(Effect::Admin, "providers.remove", "Remove your own AI provider").ui_only(),
        |d, c, i: SavedConnection| {
            let p = c.read(|db| store::get(db, &i.id))?;
            if !p.custom {
                return Err(Error::new(Code::NotAllowedNow, format!("{} comes with Chausar.", p.name))
                    .recovery("Switch it off instead."));
            }
            if p.reach.registry.is_some() {
                super::registry::owner(&c)?;
            }
            d.forget(&c, &i.id, i.reviewed_connection.as_deref()).await?;
            if p.reach.registry.is_some() {
                super::registry::remove(&c, &i.id)?;
            }
            Ok::<Done, Error>(DONE)
        }
    );
    op!(
        Op::new(Effect::Admin, "providers.sign_in", "Sign in to an AI provider")
            .describe(
                "Starts the provider's own sign-in and says what to do next. Chausar never sees the password. When there is a `before_connect` warning, send its exact raw text as `reviewed_access` after the owner agrees. When it is finished in a browser, one short test message follows. After a command, connect again."
            )
            .ui_only()
            .timeout(240),
        |d, c, i: SignInTo| {
            if i.id == opencode_go::ID { return Err(fault::no_access(&i.id)); }
            let p = c.read(|db| store::get(db, &i.id))?;
            let entry = d.hub.entry(&i.id).ok_or_else(|| Error::not_found("provider", &i.id))?;
            let backend = entry.backend.ok_or_else(|| Error::not_found("provider", &i.id))?;
            let warning = backend.before();
            require_access_review(&p.id, &p.name, warning.as_deref(), i.reviewed_access.as_deref())?;
            c.read(|db| d.reviewed_connection(db, &p.id, i.reviewed_connection.as_deref(), &c))?;
            if p.id == crate::acp::antigravity::ID {
                return d.antigravity_login(&c, &p, i.way).await;
            }
            let workspace = payer(&c)?;
            let set = |w| *entry.signing_in.lock().unwrap_or_else(|e| e.into_inner()) = w;
            set(Some(workspace.clone())); // before it starts, so a quick end is not missed
            let next = backend.sign_in(i.way).await.inspect_err(|_| set(None))?;
            // A provider with a warning needs a separate Connect before it can do work.
            if !p.connected && p.kind == ProviderKind::Program && warning.is_none() {
                // A saved login is already connected. Never switch it back on after a
                // disconnect that happened while the program was starting sign-in.
                c.write(|tx| {
                    let now = store::get(tx, &i.id)?;
                    if now.reach != p.reach || now.disabled != p.disabled {
                        return Err(fault::no_access(&i.id));
                    }
                    store::connect(tx, &i.id)
                }).inspect_err(|_| set(None))?;
            }
            match next {
                SignIn::Done => {
                    set(None);
                    d.prove(&c.k, &workspace, &i.id).await?;
                }
                // These end in `providers.connect`.
                SignIn::Key { .. } | SignIn::Command { .. } => set(None),
                SignIn::OpenUrl { .. } | SignIn::Code { .. } => {}
            }
            Ok::<SignIn, Error>(next)
        }
    );
    op!(
        Op::new(Effect::Admin, "providers.sign_in_cancel", "Stop signing in to an AI provider").ui_only(),
        |d, _c, i: ById| {
            d.backend(&i.id)?.cancel_sign_in().await;
            if let Some(e) = d.hub.entry(&i.id) {
                e.signing_in.lock().unwrap_or_else(|e| e.into_inner()).take();
            }
            Ok::<Done, Error>(DONE)
        }
    );
    op!(
        Op::new(Effect::Spend, "providers.test", "Test an AI provider")
            .describe("Sends one short message, once, and waits for the answer. Uses a few tokens. Without a model it tries the one agents would use.")
            .ui_only()
            .timeout(240),
        |d, c, i: Test| {
            if i.id == opencode_go::ID { return Err(fault::no_access(&i.id)); }
            let before = c.read(|db| store::get(db, &i.id))?;
            if before.id == crate::acp::antigravity::ID {
                if !matches!(c.actor, Actor::Owner) || c.is_optional_fetch() || c.approval().is_some() {
                    return Err(fault::no_access(&before.id));
                }
                if !before.connected || !i.model.as_ref().is_some_and(|id| before.models.iter().any(|m| &m.id == id)) {
                    return Err(fault::no_model(&before.id, &before.name, None));
                }
            }
            if before.reach.scoped && (!matches!(c.actor,Actor::Owner) || !c.read(|db|store::granted(db,&i.id,c.workspace()?))?) {
                return Err(fault::no_access(&i.id));
            }
            if let Some(model) = &i.model
                && let Some(listed) = d.listed(&before).filter(|l| l.api() == Some(models::Kind::Compatible))
            {
                let key = roster::saved_key(&c.k, &listed, &before.reach)()?;
                super::service::safe_label(key.as_ref().map(Secret::expose), &[model])?;
            }
            let workspace = payer(&c)?;
            let r = if before.id == crate::acp::antigravity::ID {
                d.test_antigravity(&c, &workspace, &before, i.model).await
            } else {
                d.try_out(&c.k, &workspace, &i.id, i.model).await
            };
            let message = r.as_ref().err().map(|e| match (why::explain(&before, e), &e.recovery) {
                (Some(w), _) => format!("{} {}.", w.reason, w.fix.label.trim_end_matches('.')),
                (None, Some(next)) => format!("{} {next}", e.message),
                (None, None) => e.message.clone(),
            });
            let p = c.read(|db| store::get(db, &i.id))?;
            Ok::<Tested, Error>(Tested { ok: r.is_ok(), message, provider: d.show(&c, p) })
        }
    );
    op!(
        Op::read("providers.choices", "Show the default AI provider")
            .describe("The provider and model agents use when they have none of their own, and what is tried when it fails."),
        |_d, c, _i: Empty| c.read(|db| super::selection::choices(db, c.is_host_owner()))
    );
    op!(
        Op::new(Effect::Admin, "providers.set_default", "Choose the default AI provider").ui_only(),
        |d, c, i: DefaultPick| {
            c.write(|tx| {
                let reviewed = i.reviewed.is_some();
                let choice = d.pick(tx, &c, i)?;
                let id = choice.provider_id.as_deref().unwrap_or_default();
                if store::get(tx, id)?.codex_account.is_some() {
                    d.hub.check_pick(tx, c.workspace()?, &choice)?;
                } else if !reviewed {
                    store::connect(tx, id)?;
                }
                store::set_default(tx, &choice)?;
                super::selection::choices(tx, c.is_host_owner())
            })
        }
    );
    op!(
        Op::new(Effect::Admin, "providers.set_fallback", "Choose what to use when the default fails")
            .describe("Off until the owner fills it. Work may then be sent to these providers, so each must be connected first.")
            .ui_only(),
        |d, c, i: Fallback| d.set_backups(&c, i)
    );
    s.ops.add(
        Op::read("usage.summary", "Show what AI providers used")
            .describe("Tokens and cost per agent, provider, model, workspace or day. A cost is empty when the provider does not tell, such as with a plan."),
        |c: Ctx, mut i: Span| async move {
            // An agent, workflow or routine sees its own workspace's use and no other's.
            if c.bound() {
                i.workspace_id = Some(c.workspace()?.into());
            }
            if i.to <= i.from {
                return Err(Error::invalid("The end must be after the start."));
            }
            c.read(|db| usage::summary(db, &i)) as Result<Vec<UsageRow>>
        },
    );
}
