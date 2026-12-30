//! The providers module: finds what is there, keeps an eye on what the owner connected, and counts
//! what it used.

mod approval_review;
mod codex_program;
mod continuity;
mod local;
mod local_servers;
pub(crate) mod opencode_go;
mod opencode_program;
mod ops;
mod own;
mod plan;
mod plan_limits;
mod program_manager;
pub(crate) mod prompt_cache;
mod rediscover;
pub(crate) mod registry;
pub(crate) mod roster;
pub(crate) mod selection;
mod service;
pub(crate) mod sign_in_expiry;
pub(crate) mod store;
pub(crate) mod usage;
mod why;

pub use codex_program::{PROGRAM_READY, ProgramHold};
pub use store::{Choices, Provider, ProviderKind, ProviderMachine, ProviderState};
pub use usage::{By, UsageRow};

use crate::backend::*;
use crate::fault;
use crate::hub::{ProviderHub, RunUsage};
use crate::runtime::*;
use async_trait::async_trait;
use chausar_kernel::{Error, HOUR, Kernel, MINUTE, Migration, Module, Result, Setup, new_id};
use futures::FutureExt;
use roster::{Listed, Make};
use serde_json::Value;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;

/// The module. Add `Providers::default()` to the engine's list.
pub struct Providers {
    pub(crate) hub: Arc<ProviderHub>,
    pub(crate) roster: Arc<Vec<Listed>>,
}
impl Default for Providers {
    fn default() -> Self {
        Self { hub: Arc::new(ProviderHub::managed()), roster: Arc::new(roster::standard()) }
    }
}
impl Providers {
    /// Only these of the usual ones, for tests that should not look at the rest of the computer.
    pub fn known(ids: &[&str]) -> Self {
        let mut all = roster::standard();
        all.retain(|l| ids.contains(&l.id.as_str()));
        Self { hub: Arc::new(ProviderHub::managed()), roster: Arc::new(all) }
    }
    /// Run the standard Codex roster against a fixed app-server executable in tests.
    #[doc(hidden)]
    pub fn codex_with(program: crate::process::Launch) -> Self {
        let mut providers = Self::known(&[crate::codex::ID]);
        Arc::make_mut(&mut providers.roster)[0].make = Make::Codex(Some(program));
        providers
    }
    /// Only these, for tests. Everything else works as it does for real.
    pub fn only(all: Vec<(&str, &str, ProviderKind, Arc<dyn Backend>)>) -> Self {
        let listed = |(id, name, kind, b): (&str, &str, _, _)| Listed {
            id: id.into(),
            name: name.into(),
            kind,
            make: Make::Ready(b),
        };
        Self {
            hub: Arc::new(ProviderHub::managed()),
            roster: Arc::new(all.into_iter().map(listed).collect()),
        }
    }
}

#[async_trait]
impl Module for Providers {
    /// Nothing here starts by itself: AI accounts and their keys stay with each engine.
    fn waking(
        &self,
        _: &chausar_kernel::rusqlite::Connection,
        _: &str,
    ) -> chausar_kernel::Result<Option<Vec<chausar_kernel::hold::Waking>>> {
        Ok(Some(vec![]))
    }
    fn name(&self) -> &'static str {
        "providers"
    }
    fn migrations(&self) -> Vec<Migration> {
        store::MIGRATIONS.to_vec()
    }
    fn register(&self, s: &mut Setup) {
        s.machine::<ProviderMachine>();
        s.provide(self.hub.clone());
        s.provide(Arc::new(chausar_kernel::review::ReviewService(Arc::new(approval_review::Model(
            self.hub.clone(),
        )))));
        let hub = self.hub.clone();
        s.provide(Arc::new(chausar_kernel::kernel::AiSignIn(Box::new(move || hub.signing_in()))));
        let desk = Desk { hub: self.hub.clone(), roster: self.roster.clone() };
        codex_program::register(s, desk.clone());
        opencode_program::register(s, desk.clone());
        prompt_cache::register(s, desk.clone());
        program_manager::register(s);
        plan_limits::register(s, desk.clone());
        ops::register(s, desk);
    }
    async fn start(&self, k: &Kernel) -> Result<()> {
        crate::jail::close(k.home().root()); // before anything can run
        // What an engine killed outright left running goes first; from now on each start is noted.
        crate::started::keep_in(&k.home().dir("programs")?.join("started"));
        let desk = Desk { hub: self.hub.clone(), roster: self.roster.clone() };
        k.db().write(|tx| {
            sign_in_expiry::recheck(tx)?;
            for l in self.roster.iter() {
                let reach = store::Reach { scoped: l.id == opencode_go::ID, ..Default::default() };
                store::ensure(tx, &l.id, &l.name, l.kind, &reach)?;
            }
            Ok(())
        })?;
        for p in k.db().read(store::list)? {
            let Some(l) = desk.listed(&p) else { continue }; // known to a newer version only
            match l.build_saved(k, &p.reach) {
                Ok(b) => {
                    if p.connected
                        && !p.custom
                        && !p.disabled
                        && p.kind == ProviderKind::Program
                        && matches!(p.state, ProviderState::Ready | ProviderState::Unhealthy)
                        && !p.models.is_empty()
                    {
                        b.restore_catalog(p.models);
                    }
                    self.hub.add_backend(&p.id, &p.name, &p.reach.client_id, b);
                }
                Err(e) => tracing::warn!(provider = p.id, error = ?e, "could not set up"),
            }
        }
        for (id, e) in self.hub.all() {
            if let Some(news) = e.backend.and_then(|b| b.changed()) {
                tokio::spawn(desk.clone().follow(k.clone(), id, news));
            }
        }
        tokio::spawn(opencode_program::watch(desk.clone(), k.clone()));
        tokio::spawn(codex_program::watch(desk.clone(), k.clone()));
        tokio::spawn(desk.watch(k.clone()));
        Ok(())
    }
    /// The tables keep settings (`providers`, `provider_choices`, `provider_allowed`) and counts
    /// (`usage_records`: run, agent, model, tokens, cost), never a prompt or an answer. Two columns
    /// hold text that came from outside: `reason` and `fix` can repeat a provider's own error, which
    /// may quote what it was sent, and `account` is whoever a program says is signed in. They are
    /// cleared with the kernel's matcher. The program itself still holds its sign-in, so the owner
    /// is told when the account was theirs.
    fn forget(
        &self,
        tx: &chausar_kernel::Tx,
        f: &chausar_kernel::forget::Forget,
    ) -> Result<Option<Vec<chausar_kernel::forget::Kept>>> {
        use chausar_kernel::forget::{Kept, Who, scrub_table_with};
        let who = Who::new(f)?;
        let signed_in: Vec<String> = store::list(tx)?
            .into_iter()
            .filter(|p| p.account.as_deref().is_some_and(|a| who.is_in(a)))
            .map(|p| p.name)
            .collect();
        scrub_table_with(tx, "providers", "id", &["reason", "fix", "account"], Some(&f.workspace_id), &who)?;
        Ok(Some(
            signed_in
                .into_iter()
                .map(|name| Kept {
                    what: format!("The {name} sign-in on this computer"),
                    why: format!(
                        "{name} keeps its own sign-in and reports it again at the next check. To remove it, sign out in {name} itself."
                    ),
                })
                .collect(),
        ))
    }
}

/// How closely to look.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Look {
    /// Is it there? Starts nothing and contacts nobody.
    Glance,
    /// Does it answer, and who is signed in?
    Check,
}
const PATIENCE: Duration = Duration::from_secs(60);
/// What is sent to find out whether a provider works.
pub(crate) const TEST: &str = "This is a connection test. Reply with the single word: ready";

/// Ask one provider how it is and keep the answer. One at a time for each.
async fn look(hub: &ProviderHub, k: &Kernel, id: &str, how: Look) -> Result<Provider> {
    let e = hub.entry(id).ok_or_else(|| Error::not_found("provider", id))?;
    let backend = e.backend.ok_or_else(|| Error::not_found("provider", id))?;
    let _one = e.looking.lock().await;
    // Only a reviewed Connect may start an Antigravity session. OpenCode's
    // global login status cannot describe access to an individual free model.
    // Installation metadata cannot reverse a sign-out or prove a model.
    let how = if matches!(id, crate::acp::antigravity::ID | "opencode") { Look::Glance } else { how };
    let h = health(&*backend, &e.name, how).await;
    k.db().write(|tx| {
        let current = store::get(tx, id)?;
        if current.reach.client_id != e.client_id {
            return Ok(current);
        }
        store::apply(tx, id, &h, how)
    })
}

async fn health(backend: &dyn Backend, name: &str, how: Look) -> Health {
    let work = async {
        match how {
            Look::Glance => backend.glance().await,
            Look::Check => backend.check().await,
        }
    };
    // One broken provider must not take the others with it.
    match tokio::time::timeout(PATIENCE, std::panic::AssertUnwindSafe(work).catch_unwind()).await {
        Ok(Ok(h)) => h,
        Ok(Err(_)) => Health::broken(&Error::internal(format!("{name} could not be checked."))),
        Err(_) => Health::broken(&Error::unavailable(format!("{name} did not answer in time."))),
    }
}

#[derive(Clone)]
pub(crate) struct Desk {
    hub: Arc<ProviderHub>,
    roster: Arc<Vec<Listed>>,
}
impl Desk {
    fn listed(&self, p: &Provider) -> Option<Listed> {
        if p.reach.codex_owner.is_some() {
            return self
                .codex_account(&p.id, &p.name)
                .filter(|_| p.custom && p.reach.scoped && p.kind == ProviderKind::Program);
        }
        if p.custom {
            return Some(Listed::custom(&p.id, &p.name, &p.reach));
        }
        self.roster.iter().find(|l| l.id == p.id).cloned()
    }
    fn codex_account(&self, id: &str, name: &str) -> Option<Listed> {
        let mut account = self.roster.iter().find(|l| matches!(l.make, Make::Codex(_)))?.clone();
        account.id = id.into();
        account.name = name.into();
        Some(account)
    }
    fn backend(&self, id: &str) -> Result<Arc<dyn Backend>> {
        self.hub.entry(id).and_then(|e| e.backend).ok_or_else(|| Error::not_found("provider", id))
    }

    /// Installation follows the committed vault write. A newer save may already
    /// have won. A pre-tested candidate may also have woken timers before this swap.
    fn install(
        &self,
        k: &Kernel,
        p: &Provider,
        reach: &store::Reach,
        backend: Arc<dyn Backend>,
    ) -> Result<()> {
        k.db().write(|tx| {
            let current = store::get(tx, &p.id)?;
            if &current.reach != reach {
                return Err(fault::no_access(&p.id));
            }
            self.hub.add_backend(&p.id, &p.name, &reach.client_id, backend);
            if reach.replaces.as_ref() == Some(&p.reach.client_id) && current.answered_at.is_some() {
                tx.wake_jobs(&format!("provider-limit:{}", p.id))?;
            }
            Ok(())
        })
    }

    async fn look(&self, k: &Kernel, id: &str, how: Look) -> Result<Provider> {
        look(&self.hub, k, id, how).await
    }

    /// Everything, or only one, side by side.
    async fn detect(&self, k: &Kernel, only: Option<&str>) -> Result<()> {
        let all = k.db().read(store::list)?;
        if let Some(id) = only.filter(|id| !all.iter().any(|p| p.id == *id)) {
            return Err(Error::not_found("provider", id));
        }
        let wanted =
            |p: &Provider| only.is_none_or(|id| p.id == id) && !p.disabled && self.hub.entry(&p.id).is_some();
        let uses_program =
            |p: &Provider| p.kind == ProviderKind::Program || (p.kind == ProviderKind::Local && !p.custom);
        let scan = |list: Vec<Provider>, programs: bool| async move {
            let on = list.iter().filter(|p| uses_program(p) == programs && wanted(p));
            let checks = on.map(|p| {
                let listing_local = only.is_none() && p.kind == ProviderKind::Local && !p.connected;
                let how =
                    if listing_local || self.must_agree(p).is_some() { Look::Glance } else { Look::Check };
                self.look(k, &p.id, how)
            });
            for r in futures::future::join_all(checks).await {
                r?;
            }
            Ok(())
        };

        // HTTP endpoint checks need no shell. Re-read providers that use a program after the search:
        // someone may have disconnected one while the login shell was starting.
        if !all.iter().any(|p| uses_program(p) && wanted(p)) {
            return scan(all, false).await;
        }
        let programs = async {
            if only != Some(crate::acp::antigravity::ID) {
                crate::paths::refresh(only.is_some()).await;
            }
            scan(k.db().read(store::list)?, true).await
        };
        let (endpoints, others) = tokio::join!(scan(all, false), programs);
        endpoints.and(others)
    }
    /// What the owner has to agree to before anything of this provider is started.
    fn must_agree(&self, p: &Provider) -> Option<String> {
        if p.connected {
            return None;
        }
        self.hub.entry(&p.id)?.backend?.before()
    }

    /// Check it, and if nothing has answered yet, ask it for one word. Only ever called because the
    /// owner connected it or signed in, never by the clock: the question may cost them something.
    async fn prove(&self, k: &Kernel, workspace: &str, id: &str) -> Result<Provider> {
        self.look(k, id, Look::Check).await?;
        self.answer(k, workspace, id).await
    }
    async fn answer(&self, k: &Kernel, workspace: &str, id: &str) -> Result<Provider> {
        let e = self.hub.entry(id).ok_or_else(|| Error::not_found("provider", id))?;
        let _one = e.trying.lock().await; // pressed twice, asked once
        let p = k.db().read(|c| store::get(c, id))?;
        if p.connected && p.state == ProviderState::Unhealthy && why::needs_an_answer(&p.fix) {
            // How it went is in its state.
            if let Err(e) = self.try_out(k, workspace, id, None).await {
                tracing::info!(provider = id, error = ?e, "the test failed");
            }
        }
        k.db().read(|c| store::get(c, id))
    }

    /// One short, harmless message, sent once. The only full proof that a provider works.
    async fn try_out(&self, k: &Kernel, workspace: &str, id: &str, model: Option<String>) -> Result<()> {
        let p = k.db().read(|c| store::get(c, id))?;
        if let Some(what) = self.must_agree(&p) {
            return Err(fault::not_agreed(id, &p.name, &what));
        }
        // Try what will be used, unless another model was asked for.
        let chosen = k.db().read(store::choices)?.default;
        let model = model.or(chosen.filter(|c| c.provider_id.as_deref() == Some(id)).and_then(|c| c.model));
        let entry = self.hub.entry(id).ok_or_else(|| Error::not_found("provider", id))?;
        let runtime = entry.backend.ok_or_else(|| Error::not_found("provider", id))?;
        let runtime = runtime.in_workspace(workspace).unwrap_or(runtime);
        let deadline = (p.custom && p.kind == ProviderKind::Local && p.answered_at.is_none())
            .then(|| tokio::time::Instant::now() + own::CUSTOM_TEST_LIMIT);
        let usage = Self::probe(k, workspace, id, model, runtime, deadline).await;
        k.db().write(|tx| store::outcome(tx, id, Some(&entry.client_id), usage.as_ref().err()))?;
        self.hub.record(k, usage?)?;
        // Some show their models only in a conversation.
        let known = k.db().read(|c| store::get(c, id))?;
        if known.models.is_empty() {
            self.look(k, id, Look::Glance).await?;
        }
        Ok(())
    }
    // A replacement key or hand-entered model can be tested without disturbing the working
    // configuration. A failed candidate must never make the old account look unusable.
    async fn probe(
        k: &Kernel,
        workspace: &str,
        id: &str,
        model: Option<String>,
        runtime: Arc<dyn Backend>,
        deadline: Option<tokio::time::Instant>,
    ) -> Result<RunUsage> {
        Self::probe_guarded(k, workspace, id, model, runtime, deadline, None).await
    }

    async fn probe_guarded(
        k: &Kernel,
        workspace: &str,
        id: &str,
        model: Option<String>,
        runtime: Arc<dyn Backend>,
        deadline: Option<tokio::time::Instant>,
        prompt_guard: Option<PromptGuard>,
    ) -> Result<RunUsage> {
        if deadline.is_some_and(|at| at <= tokio::time::Instant::now()) {
            return Err(fault::answer_timeout());
        }
        let run_id = new_id("test");
        let cwd = k.home().dir("tmp")?.join(&run_id);
        std::fs::create_dir_all(&cwd)?;
        let (_keep, steer) = mpsc::channel(1);
        let (events, mut unseen) = mpsc::channel(64);
        tokio::spawn(async move { while unseen.recv().await.is_some() {} });
        let cancel = k.stopping().child_token();
        let _stop = cancel.clone().drop_guard();
        let req = TurnRequest {
            run_id: run_id.clone(),
            model: model.clone(),
            effort: Some(Effort::Low),
            system: String::new(),
            input: vec![Input::Text { text: TEST.into() }],
            history: vec![],
            session: None,
            reopen: None,
            prompt_guard,
            cwd: cwd.clone(),
            extra_dirs: vec![],
            mcp: None,
            tools: Arc::new(NoTools),
            output_schema: None,
            network: false,
            own_tools: true,
            cancel,
            steer,
        };
        let deadline = deadline.unwrap_or_else(|| tokio::time::Instant::now() + Duration::from_secs(150));
        let end = tokio::time::timeout_at(deadline, runtime.answer_once(req, events)).await;
        let _ = std::fs::remove_dir_all(&cwd);
        let end = end.map_err(|_| fault::answer_timeout())??;
        if end.text.trim().is_empty() {
            return Err(fault::empty_answer());
        }
        let usage = RunUsage {
            workspace_id: workspace.into(),
            run_id,
            turn: 0,
            agent_id: None,
            provider_id: id.into(),
            model: end.model.clone().or(model),
            usage: end.usage,
        };
        if let Some(s) = end.session
            && !matches!(runtime.forget(&s).await, Ok(true))
        {
            tracing::debug!(provider = id, "the test conversation stays with the provider");
        }
        Ok(usage)
    }

    /// The account changed. If that is the end of a sign-in the owner started here, finish the job:
    /// one test for one sign-in, whatever else the provider reports.
    async fn signed_in(&self, k: &Kernel, id: &str) -> Result<()> {
        let now = self.look(k, id, Look::Check).await?;
        if now.state == ProviderState::NeedsSignIn {
            return Ok(());
        }
        let started = self.hub.entry(id).and_then(|e| e.signing_in.lock().ok()?.take());
        if let Some(workspace) = started {
            self.answer(k, &workspace, id).await?;
        }
        Ok(())
    }
    /// Look again whenever the provider says its account changed.
    async fn follow(self, k: Kernel, id: String, mut news: tokio::sync::watch::Receiver<u64>) {
        let stopping = k.stopping();
        loop {
            tokio::select! {
                _ = stopping.cancelled() => return,
                r = news.changed() => if r.is_err() { return },
            }
            tokio::time::sleep(Duration::from_millis(200)).await; // they come in bursts
            news.borrow_and_update();
            if let Err(e) = self.signed_in(&k, &id).await {
                tracing::warn!(provider = id, error = ?e, "could not look again");
            }
        }
    }

    async fn watch(self, k: Kernel) {
        let (mut first, stopping) = (true, k.stopping());
        loop {
            if let Err(e) = self.round(&k, first).await {
                tracing::warn!(error = ?e, "could not check the providers");
            }
            first = false;
            tokio::select! {
                _ = stopping.cancelled() => break,
                _ = tokio::time::sleep(Duration::from_secs(60)) => {}
            }
        }
        for (_, e) in self.hub.all() {
            if let Some(b) = e.backend {
                b.stop().await;
            }
        }
    }
    /// Those the owner connected are checked. The rest is only looked for, and once.
    async fn round(&self, k: &Kernel, first: bool) -> Result<()> {
        let (all, now) = (k.db().read(store::list)?, k.now());
        let due = all.iter().filter(|p| !p.disabled && self.hub.entry(&p.id).is_some()).filter_map(|p| {
            let since = |t: Option<i64>| t.map_or(i64::MAX, |t| now.saturating_sub(t));
            let (age, glance) = (since(p.checked_at), since(p.glanced_at));
            let waits_for_test = why::needs_an_answer(&p.fix);
            let how = match (p.connected, p.state) {
                (false, _) => return first.then_some((p, Look::Glance)),
                (true, ProviderState::Ready) if first || age > HOUR => Look::Check,
                (true, ProviderState::Ready) if glance > 5 * MINUTE => Look::Glance,
                (true, ProviderState::Ready) => return None,
                // Checking again proves nothing. Only a turn does.
                (true, _) if waits_for_test && !first => match glance > 5 * MINUTE {
                    true => Look::Glance,
                    false => return None,
                },
                (true, _) if first || age > 2 * MINUTE => Look::Check,
                _ => return None,
            };
            Some((p, how))
        });
        for r in futures::future::join_all(due.map(|(p, how)| self.look(k, &p.id, how))).await {
            r?;
        }
        Ok(())
    }
}

struct NoTools;
#[async_trait]
impl ToolHost for NoTools {
    async fn tools(&self) -> Result<Vec<chausar_kernel::ToolSpec>> {
        Ok(vec![])
    }
    async fn call(&self, name: &str, _: Value) -> Result<Value> {
        Err(Error::not_found("tool", name))
    }
}

#[cfg(test)]
mod tests;
