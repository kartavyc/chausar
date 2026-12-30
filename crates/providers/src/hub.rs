//! Where the agent harness gets something to think with: `k.ext::<ProviderHub>()`.

mod backup;
mod pool;
pub use pool::PoolMember;

use crate::backend::Backend;
use crate::fault;
use crate::manage::store::{self, Provider, ProviderState};
use crate::manage::usage;
use crate::runtime::*;
use chausar_kernel::rusqlite::{Connection, OptionalExtension};
use chausar_kernel::{Code, Error, Kernel, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::{Arc, RwLock};

/// What an agent or a caller asked for. Anything left out comes from the owner's default.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Choice {
    pub provider_id: Option<String>,
    pub model: Option<String>,
    pub effort: Option<Effort>,
}

/// A provider that is ready to take a turn.
#[derive(Clone)]
pub struct Resolved {
    pub provider_id: String,
    pub provider_name: String,
    pub model: Option<String>,
    pub effort: Option<Effort>,
    pub runtime: Arc<dyn Runtime>,
    base_runtime: Arc<dyn Runtime>,
    // Lifetime of a resolution, including preparation before the first prompt.
    _using: std::sync::Weak<()>,
    workspace: String,
    /// The client doing the work, including while a replacement is being tested.
    pub client_id: String,
}

/// One turn's cost, kept for `usage.summary`. Recording the same `run_id` and `turn` again
/// replaces the earlier figures, so it is safe to call as totals grow.
#[derive(Debug, Clone)]
pub struct RunUsage {
    pub workspace_id: String,
    pub run_id: String,
    pub turn: u32,
    pub agent_id: Option<String>,
    pub provider_id: String,
    pub model: Option<String>,
    pub usage: Usage,
}

#[derive(Clone)]
pub(crate) struct Entry {
    pub name: String,
    pub runtime: Arc<dyn Runtime>,
    /// The client doing the work, including while a replacement is being tested.
    pub client_id: String,
    /// Missing for runtimes added by hand, which are simply there.
    pub backend: Option<Arc<dyn Backend>>,
    // Only resolved work takes a weak reference. Roster reads and health checks do not.
    activity: Arc<()>,
    /// One check at a time.
    pub looking: Arc<tokio::sync::Mutex<()>>,
    /// Most recent installation scan, shared by lists and named requests.
    pub presence_checked: Arc<std::sync::Mutex<Option<std::time::Instant>>>,
    /// One test at a time.
    pub trying: Arc<tokio::sync::Mutex<()>>,
    /// The workspace from which the owner started to sign in, until that is finished.
    pub signing_in: Arc<std::sync::Mutex<Option<String>>>,
}
impl Entry {
    pub(crate) fn in_use(&self) -> bool {
        Arc::weak_count(&self.activity) != 0
    }

    fn resolve(self, id: String, workspace: &str, choice: Choice) -> Resolved {
        let runtime = self
            .backend
            .as_ref()
            .and_then(|b| b.in_workspace(workspace))
            .map_or_else(|| self.runtime.clone(), |b| b as Arc<dyn Runtime>);
        Resolved {
            provider_id: id,
            provider_name: self.name,
            model: choice.model,
            effort: choice.effort,
            runtime,
            base_runtime: self.runtime,
            _using: Arc::downgrade(&self.activity),
            workspace: workspace.into(),
            client_id: self.client_id,
        }
    }
}
pub struct ProviderHub {
    entries: RwLock<BTreeMap<String, Entry>>,
    /// What the owner connected decides, as kept in the database.
    managed: bool,
}

impl ProviderHub {
    /// A hub that looks for nothing by itself. `add` runtimes to it.
    pub fn empty() -> Self {
        Self { entries: RwLock::default(), managed: false }
    }
    pub(crate) fn managed() -> Self {
        Self { entries: RwLock::default(), managed: true }
    }
    fn put(&self, id: &str, e: Entry) {
        self.entries.write().unwrap_or_else(|p| p.into_inner()).insert(id.into(), e);
    }
    /// Make a runtime available under `id`.
    pub fn add(&self, id: &str, name: &str, runtime: Arc<dyn Runtime>) {
        let client_id = self.entry(id).map_or_else(String::new, |_| chausar_kernel::new_id("client"));
        self.put(
            id,
            Entry {
                name: name.into(),
                runtime,
                client_id,
                backend: None,
                activity: Arc::default(),
                looking: Arc::default(),
                presence_checked: Arc::default(),
                trying: Arc::default(),
                signing_in: Arc::default(),
            },
        );
    }
    pub(crate) fn add_backend(&self, id: &str, name: &str, client_id: &str, b: Arc<dyn Backend>) {
        let old = self.entry(id);
        let e = Entry {
            name: name.into(),
            runtime: b.clone(),
            client_id: client_id.into(),
            backend: Some(b),
            activity: old
                .as_ref()
                .filter(|e| e.client_id == client_id)
                .map(|e| e.activity.clone())
                .unwrap_or_default(),
            looking: old.as_ref().map(|e| e.looking.clone()).unwrap_or_default(),
            presence_checked: Arc::default(),
            trying: old.as_ref().map(|e| e.trying.clone()).unwrap_or_default(),
            signing_in: old.map(|e| e.signing_in).unwrap_or_default(),
        };
        self.put(id, e);
    }
    pub(crate) fn remove(&self, id: &str) -> Option<Entry> {
        self.entries.write().unwrap_or_else(|p| p.into_inner()).remove(id)
    }
    pub(crate) fn signing_in(&self) -> bool {
        self.entries
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .values()
            .any(|e| e.signing_in.lock().unwrap_or_else(|p| p.into_inner()).is_some())
    }

    pub(crate) fn entry(&self, id: &str) -> Option<Entry> {
        self.entries.read().unwrap_or_else(|p| p.into_inner()).get(id).cloned()
    }
    pub(crate) fn all(&self) -> Vec<(String, Entry)> {
        let all = self.entries.read().unwrap_or_else(|p| p.into_inner());
        all.iter().map(|(id, e)| (id.clone(), e.clone())).collect()
    }

    /// The runtime that does work for a workspace, or a structured error saying what the owner has to
    /// do: `auth_required` and `missing` carry `data.provider`.
    pub fn resolve(&self, k: &Kernel, workspace: &str, want: &Choice) -> Result<Resolved> {
        k.db().read(|db| self.resolve_from(db, workspace, want))
    }

    /// Resolve within the same snapshot that authorizes a background request.
    pub fn resolve_in(&self, db: &Connection, workspace: &str, want: &Choice) -> Result<Resolved> {
        let resolved = self.resolve_from(db, workspace, want)?;
        if self.managed && store::get(db, &resolved.provider_id)?.reach.client_id != resolved.client_id {
            return Err(Self::removed_since(&resolved.provider_id));
        }
        Ok(resolved)
    }

    /// Read only the saved catalogue. Opening Voice mode must never contact a provider.
    pub fn voice_model(&self, db: &Connection, r: &Resolved) -> Result<Option<String>> {
        if !self.managed {
            return Ok(None);
        }
        let p = store::get(db, &r.provider_id)?;
        if p.reach.client_id != r.client_id {
            return Ok(None);
        }
        let mut candidates =
            p.models.iter().filter(|m| r.model.as_ref().map_or(m.is_default, |id| id == &m.id));
        let Some(model) = candidates.next() else { return Ok(None) };
        if candidates.next().is_some()
            || !model.capabilities.audio
            || !crate::VoiceAttachment::named_model(&model.id)
            || p.models.iter().filter(|m| m.id == model.id).count() != 1
        {
            return Ok(None);
        }
        Ok(Some(model.id.clone()))
    }

    /// Read the provider's sign-in warning for this local selection without starting its runtime.
    pub fn sign_in_warning(
        &self,
        db: &Connection,
        workspace: &str,
        want: &Choice,
        now: chausar_kernel::Ms,
    ) -> Result<Option<(chausar_kernel::check_in::ModelSignInNotice, chausar_kernel::Ms)>> {
        if !self.managed {
            return Ok(None);
        }
        let p = match self.resolve_in(db, workspace, want) {
            Ok(r) => store::get(db, &r.provider_id)?,
            Err(e) if e.code == Code::Internal => return Err(e),
            Err(_) => return Ok(None),
        };
        Ok(crate::manage::sign_in_expiry::warning(db, &p, now)?.map(|w| {
            (
                chausar_kernel::check_in::ModelSignInNotice {
                    provider_id: p.id,
                    provider_name: p.name,
                    revision: w.revision,
                    from: w.from,
                },
                w.expires_at,
            )
        }))
    }

    /// The caller has rechecked the currently affected routine in this transaction.
    pub fn claim_sign_in_warning(&self, tx: &chausar_kernel::Tx, id: &str, revision: &str) -> Result<bool> {
        crate::manage::sign_in_expiry::claim(tx, id, revision)
    }

    /// Saved, unambiguous text models for a named, tested account. No discovery,
    /// defaults or backups. Only the runtime can establish a review price.
    pub fn review_models(
        &self,
        db: &Connection,
        r: &Resolved,
        now: chausar_kernel::Ms,
    ) -> Result<Vec<String>> {
        if !self.managed || !self.review_available(db, r, now)? {
            return Ok(vec![]);
        }
        let p = store::get(db, &r.provider_id)?;
        if !p.connected
            || p.state != ProviderState::Ready
            || p.answered_at.is_none()
            || p.reach.client_id != r.client_id
            || !self.may_work(db, &p, &r.workspace)?
            || p.manual_model.is_some()
            || p.capabilities.is_some_and(|c| c.sessions || c.executes)
        {
            return Ok(vec![]);
        }
        let mut models = BTreeMap::new();
        for m in p.models {
            let safe = !m.capabilities.sessions && !m.capabilities.executes && !m.id.trim().is_empty();
            models.entry(m.id).and_modify(|unique| *unique = false).or_insert(safe);
        }
        Ok(models.into_iter().filter_map(|(id, safe)| safe.then_some(id)).collect())
    }

    pub fn review_available(&self, db: &Connection, r: &Resolved, now: chausar_kernel::Ms) -> Result<bool> {
        if !self.managed {
            return Ok(true);
        }
        let p = store::get(db, &r.provider_id)?;
        Ok(!p.disabled
            && !p.spent
            && !p.limits.iter().any(|l| l.used_percent >= 100.0 && l.resets_at.is_none_or(|end| end > now)))
    }

    /// A saved plan reading can delay a due retry, never authorize one. Leave
    /// sign-in, removal and grant changes to the ordinary turn checks. Revisit
    /// long or undated windows locally without probing the account.
    pub fn quota_recheck_at(
        &self,
        db: &Connection,
        workspace: &str,
        id: &str,
        client: &str,
        now: chausar_kernel::Ms,
    ) -> Result<Option<chausar_kernel::Ms>> {
        if !self.managed || !recent_plan(db, id, now)? {
            return Ok(None);
        }
        let p = match store::get(db, id) {
            Err(e) if e.code == Code::NotFound => return Ok(None),
            p => p?,
        };
        if !p.connected || p.reach.client_id != client || !self.may_work(db, &p, workspace)? {
            return Ok(None);
        }
        let next = now.saturating_add(5 * chausar_kernel::MINUTE);
        Ok(p.limits
            .iter()
            .filter(|l| l.used_percent >= 100.0)
            .map(|l| l.resets_at.unwrap_or(next).min(next))
            .filter(|&at| at > now)
            .max())
    }

    /// Use only current plan windows reported for the selected client. An expired,
    /// incomplete or missing reading cannot establish headroom for background work.
    pub fn review_plan_remaining(
        &self,
        db: &Connection,
        r: &Resolved,
        now: chausar_kernel::Ms,
    ) -> Result<Option<u8>> {
        if !self.managed {
            return Ok(None);
        }
        let p = store::get(db, &r.provider_id)?;
        if !p.connected
            || p.state != ProviderState::Ready
            || p.reach.client_id != r.client_id
            || !recent_plan(db, &r.provider_id, now)?
        {
            return Ok(None);
        }
        let mut remaining = None;
        for window in &p.limits {
            if !(0.0..=100.0).contains(&window.used_percent) || !window.resets_at.is_some_and(|end| end > now)
            {
                return Ok(None);
            }
            let left = (100.0 - window.used_percent).floor() as u8;
            remaining = Some(remaining.map_or(left, |n: u8| n.min(left)));
        }
        Ok(remaining)
    }

    /// An account change seen by the same client also retires prior review consent.
    pub fn review_account_revision(&self, db: &Connection, r: &Resolved) -> Result<Option<i64>> {
        if !self.managed {
            return Ok(None);
        }
        Ok(db.query_row(
            "SELECT max(seq) FROM events WHERE topic='providers' AND kind='review_account_changed' AND entity_id=?",
            [&r.provider_id],
            |row| row.get(0),
        )?)
    }

    fn resolve_from(&self, db: &Connection, workspace: &str, want: &Choice) -> Result<Resolved> {
        let mut want = want.clone();
        if self.managed {
            let (choices, all) = (store::choices(db)?, store::list(db)?);
            let only = || {
                all.iter()
                    .find(|p| p.default)
                    .map(|p| Choice { provider_id: Some(p.id.clone()), ..Choice::default() })
            };
            if let Some(d) = choices.default.or_else(only)
                && (want.provider_id.is_none() || want.provider_id == d.provider_id)
            {
                want.provider_id = d.provider_id;
                // A thinking level from a different model may not be supported by this one.
                if want.model.is_none() || want.model == d.model {
                    want.effort = want.effort.or(d.effort);
                }
                want.model = want.model.or(d.model);
            }
            let Some(id) = &want.provider_id else { return Err(nothing_chosen(&all)) };
            let p = all.iter().find(|p| p.id == *id).ok_or_else(|| Error::not_found("provider", id))?;
            usable(p)?;
            if !self.may_work(db, p, workspace)? {
                if p.reach.scoped {
                    return Err(fault::no_access(id));
                }
                let name: String = db
                    .query_row("SELECT name FROM workspaces WHERE id=?", [workspace], |r| r.get(0))
                    .unwrap_or_else(|_| "this business".to_string());
                return Err(fault::not_for_work(id, &p.name, &name));
            }
        }
        let (id, e) = match &want.provider_id {
            Some(id) => self.entry(id).map(|e| (id.clone(), e)),
            None => self.all().into_iter().next(),
        }
        .ok_or_else(|| nothing_chosen(&[]))?;
        Ok(e.resolve(id, workspace, want))
    }
    /// One with tools Chausar cannot control works for a business only where the owner allowed it.
    pub(crate) fn may_work(&self, db: &Connection, p: &Provider, workspace: &str) -> Result<bool> {
        let id = &p.id;
        if p.reach.scoped {
            return store::granted(db, id, workspace);
        }
        let beyond = self.entry(id).and_then(|e| e.backend).is_some_and(|b| b.caution().is_some());
        Ok(!beyond || store::allowed(db, id, workspace)? != Some(false))
    }
    /// Whether the owner took this account away from a workspace since it was resolved: switched off,
    /// removed, or no longer allowed there. The error says so. A new key for the same account is not
    /// a removal, and neither is trouble of its own.
    pub fn taken_away(&self, db: &Connection, workspace: &str, r: &Resolved) -> Result<Option<Error>> {
        if !self.managed {
            return Ok(None);
        }
        let gone = match store::get(db, &r.provider_id) {
            Ok(p) if p.connected && self.may_work(db, &p, workspace)? => return Ok(None),
            Ok(_) => false,
            Err(e) if e.code == Code::NotFound => true,
            Err(e) => return Err(e),
        };
        Ok(Some(fault::removed(&r.provider_id, &r.provider_name, gone)))
    }
    /// For work whose account was removed for good while it was between two turns.
    pub fn removed_since(id: &str) -> Error {
        fault::removed_since(id)
    }
    /// Whether `e` comes from one of these two.
    pub fn is_removal(e: &Error) -> bool {
        fault::why(e) == Some(fault::reason::REMOVED)
    }
    /// Whether this work would move to another account that nobody chose. With one account left, the
    /// hub gives it new work. Work that began on another one may only follow the owner's choice.
    pub fn unasked(&self, db: &Connection, run_id: &str, agent_id: &str, provider_id: &str) -> Result<bool> {
        if !self.managed || store::choices(db)?.default.is_some() {
            return Ok(false);
        }
        let last: Option<String> = db
            .query_row(
                "SELECT provider_id FROM usage_records WHERE run_id=? AND agent_id=? ORDER BY turn DESC LIMIT 1",
                [run_id, agent_id],
                |r| r.get(0),
            )
            .optional()?;
        Ok(last.is_some_and(|l| l != provider_id))
    }
    fn resolve_backup(&self, db: &Connection, ws: &str, pick: &Choice) -> Option<Resolved> {
        let resolved = self.resolve_in(db, ws, pick).ok()?;
        // A backup may inherit the default model and effort. Validate those
        // actual choices against the latest catalogue before handing work over.
        self.check_pick(
            db,
            ws,
            &Choice {
                provider_id: Some(resolved.provider_id.clone()),
                model: resolved.model.clone(),
                effort: resolved.effort,
            },
        )
        .ok()?;
        Some(resolved)
    }
    /// Resolve a held backup using the current list and workspace permissions.
    pub fn quota_backup(
        &self,
        db: &Connection,
        ws: &str,
        own: &[Choice],
        primary: &str,
        preferred: &str,
    ) -> Result<Option<Resolved>> {
        // Keep the current route while it is still permitted and usable.
        if preferred != primary {
            let global = if self.managed { store::choices(db)?.fallback } else { vec![] };
            if let Some(held) = own
                .iter()
                .chain(&global)
                .filter(|pick| pick.provider_id.as_deref() == Some(preferred))
                .find_map(|pick| self.resolve_backup(db, ws, pick))
            {
                return Ok(Some(held));
            }
        }
        self.fallback_in(db, ws, own, true, &[primary.to_owned()])
    }
    /// Validate a human's pick against this installation without starting a model or sending text.
    /// The run still checks availability and workspace permission each time it takes a turn.
    pub fn check_pick(
        &self,
        db: &chausar_kernel::rusqlite::Connection,
        ws: &str,
        pick: &Choice,
    ) -> Result<()> {
        let Some(id) = pick.provider_id.as_deref() else {
            return Err(Error::invalid("Choose a connected AI."));
        };
        let entry = self.entry(id).ok_or_else(|| Error::not_found("provider", id))?;
        if !self.managed {
            return Ok(());
        }
        let p = store::get(db, id)?;
        usable(&p)?;
        if p.state != ProviderState::Ready {
            return Err(Error::invalid("Choose an AI that is ready to answer."));
        }
        if p.reach.scoped && !store::granted(db, id, ws)? {
            return Err(fault::no_access(id));
        }
        if entry.backend.is_some_and(|b| b.caution().is_some()) && store::allowed(db, id, ws)? == Some(false)
        {
            return Err(fault::not_for_work(id, &p.name, ws));
        }
        let usual =
            store::choices(db)?.default.filter(|d| d.provider_id == pick.provider_id).and_then(|d| d.model);
        let model = match pick.model.as_deref().or(usual.as_deref()) {
            Some(name) => Some(
                p.models
                    .iter()
                    .find(|m| m.id == name)
                    .ok_or_else(|| Error::invalid("This AI no longer lists that model."))?,
            ),
            None => p.models.iter().find(|m| m.is_default),
        };
        if let Some(effort) = pick.effort
            && !model.is_some_and(|m| m.efforts.contains(&effort))
        {
            return Err(Error::invalid("That thinking level is not available for this model."));
        }
        Ok(())
    }
    /// A provider that can be reached, wherever it may work. Only for telling it to forget something.
    pub fn runtime(&self, k: &Kernel, id: &str) -> Result<Arc<dyn Runtime>> {
        if self.managed {
            usable(&k.db().read(|c| store::get(c, id))?)?;
        }
        self.entry(id).map(|e| e.runtime).ok_or_else(|| Error::not_found("provider", id))
    }
    /// Local removal needs the configured private home but does not need a sign-in.
    pub fn history_runtime(&self, k: &Kernel, id: &str, session: &str) -> Result<Arc<dyn Runtime>> {
        if let Some(e) = self.entry(id)
            && e.runtime.removes_session_files(session)
        {
            return Ok(e.runtime);
        }
        self.runtime(k, id)
    }
    /// One temporary, sessionless answer. Programs can keep local transcripts or have
    /// tools outside Chausar. Only the model API adapters can do this on a managed hub.
    /// Do not stream to a run or retry with a provider error that might quote the input.
    pub async fn temporary_answer(&self, r: &Resolved, req: TurnRequest) -> Option<Result<Ended>> {
        let caps = r.runtime.capabilities();
        if caps.executes || caps.sessions {
            return None;
        }
        let entry = self.entry(&r.provider_id)?;
        if !Arc::ptr_eq(&entry.runtime, &r.base_runtime) {
            return None;
        }
        let events = tokio::sync::mpsc::channel(1).0;
        match entry.backend {
            Some(backend) => {
                backend.in_workspace(&r.workspace).unwrap_or(backend).temporary_answer(req, events).await
            }
            None if !self.managed => Some(r.runtime.turn(req, events).await),
            _ => None,
        }
    }
    /// After a turn failed: the next provider from the owner's fallback list, if they made one and
    /// the error is the kind another provider would not hit. `tried` are provider ids already used.
    pub fn fallback(
        &self,
        k: &Kernel,
        workspace: &str,
        tried: &[String],
        error: &Error,
    ) -> Result<Option<Resolved>> {
        if !Self::worth_falling_back(error) {
            return Ok(None);
        }
        k.db().read(|db| self.fallback_in(db, workspace, &[], true, tried))
    }

    /// Select the exact account, model and effort in the transaction that hands work over.
    pub fn fallback_in(
        &self,
        db: &Connection,
        workspace: &str,
        own: &[Choice],
        include_shared: bool,
        tried: &[String],
    ) -> Result<Option<Resolved>> {
        let next = |pick: &Choice| {
            let id = pick.provider_id.as_ref()?;
            if tried.contains(id) {
                return None;
            }
            self.resolve_backup(db, workspace, pick)
        };
        // An agent's order takes precedence. A chat's own list is exclusive.
        let personal = own.iter().find_map(next);
        if personal.is_some() || !include_shared || !self.managed {
            return Ok(personal);
        }
        let shared = store::choices(db)?.fallback;
        let mut candidates = shared.iter().filter_map(next);
        let Some(first) = candidates.next() else { return Ok(None) };
        if shared.len() < 2 || !store::quota_order(db)? {
            return Ok(Some(first));
        }
        Ok(Some(self.prefer_quota(db, first, candidates)))
    }
    /// Return the installed, verified client allowed to retry this work. Before
    /// expiry it must specifically supersede the client that imposed the limit.
    pub fn verified_client(
        &self,
        db: &chausar_kernel::rusqlite::Connection,
        ws: &str,
        pick: &Choice,
        replaces: Option<&str>,
        now: chausar_kernel::Ms,
    ) -> Result<Option<String>> {
        let Some(id) = &pick.provider_id else { return Ok(None) };
        let Some(entry) = self.entry(id) else { return Ok(None) };
        if !self.managed || replaces == Some(&entry.client_id) || self.check_pick(db, ws, pick).is_err() {
            return Ok(None);
        }
        let p = store::get(db, id)?;
        let ready = p.reach.client_id == entry.client_id
            && replaces.is_none_or(|old| p.reach.replaces.as_deref() == Some(old))
            && p.answered_at.is_some()
            && !p.spent
            && p.reason.is_none()
            && !p.limits.iter().any(|l| l.used_percent >= 100.0 && l.resets_at.is_none_or(|t| t > now));
        Ok(ready.then_some(entry.client_id))
    }

    /// Report only for the client that actually took the turn.
    pub fn report_turn(&self, k: &Kernel, r: &Resolved, error: Option<&Error>) -> Result<()> {
        if !self.managed {
            return Ok(());
        }
        k.db().write(|tx| store::outcome(tx, &r.provider_id, Some(&r.client_id), error))
    }
    /// Tell the hub how a turn went, so its health reflects real use.
    pub fn report(&self, k: &Kernel, provider_id: &str, error: Option<&Error>) -> Result<()> {
        if !self.managed {
            return Ok(());
        }
        k.db().write(|tx| store::outcome(tx, provider_id, None, error))
    }
    /// Has this optional model turn already incurred usage, even in another window?
    pub fn has_usage(&self, k: &Kernel, ws: &str, run_id: &str, turn: u32) -> Result<bool> {
        if !self.managed {
            return Ok(false);
        }
        k.db().read(|db| {
            Ok(db.query_row(
                "SELECT EXISTS(SELECT 1 FROM usage_records WHERE workspace_id=? AND run_id=? AND turn=?)",
                (ws, run_id, turn),
                |r| r.get(0),
            )?)
        })
    }
    pub fn record(&self, k: &Kernel, u: RunUsage) -> Result<()> {
        self.record_turn(k, u, false)
    }
    /// A workflow model step is reported separately, but still belongs to its original agent.
    pub fn record_turn(&self, k: &Kernel, u: RunUsage, workflow_model: bool) -> Result<()> {
        if !self.managed {
            return Ok(());
        }
        k.db().write(|tx| usage::record_turn(tx, &u, workflow_model))
    }
    /// Errors where trying someone else makes sense. A bad request or a refusal does not qualify.
    pub fn worth_falling_back(e: &Error) -> bool {
        matches!(
            e.code,
            Code::RateLimited | Code::Unavailable | Code::Timeout | Code::AuthRequired | Code::Missing
        ) || Self::is_removal(e)
    }
}

fn nothing_chosen(all: &[Provider]) -> Error {
    let first = |state| all.iter().find(|p| p.state == state && !p.disabled).map(|p| &p.name);
    let next = match (first(ProviderState::Ready), first(ProviderState::Off)) {
        (Some(name), _) => format!("{name} is ready. Choose it in Settings, AI."),
        (_, Some(name)) => format!("{name} is on this computer. Connect it in Settings, AI."),
        _ => "Open Settings, AI and connect one.".into(),
    };
    Error::missing("provider", "Choose which AI does the work first.").recovery(next)
}

fn recent_plan(db: &Connection, id: &str, now: chausar_kernel::Ms) -> Result<bool> {
    Ok(store::review_plan_checked(db, id)?
        .and_then(|at| now.checked_sub(at))
        .is_some_and(|age| (0..chausar_kernel::HOUR).contains(&age)))
}

/// Whether it may be used, and is worth trying. One that failed lately is: the next turn tells.
pub(crate) fn usable(p: &Provider) -> Result<()> {
    let name = &p.name;
    if !p.connected {
        return Err(Error::new(Code::Missing, format!("{name} is not connected."))
            .recovery(format!("Open Settings, AI and connect {name}, or choose another one."))
            .data(serde_json::json!({ "provider": p.id, "need": "connection" })));
    }
    // Discovering models after a host/key change is not a successful test.
    // A waiting agent must never send work to an untested replacement.
    if matches!(p.id.as_str(), "lmstudio" | "ollama" | "opencode" | "hermes" | "antigravity")
        && !p.custom
        && p.answered_at.is_none()
        && !matches!(p.state, ProviderState::NeedsSignIn | ProviderState::NotInstalled)
    {
        return Err(Error::new(Code::Missing, "Choose an AI that is ready to answer.")
            .data(serde_json::json!({ "provider": p.id, "need":"connection" })));
    }
    match p.state {
        ProviderState::NeedsSignIn => Err(fault::auth(&p.id, name)),
        ProviderState::NotInstalled => Err(fault::not_installed(&p.id, name)),
        _ => Ok(()),
    }
}
