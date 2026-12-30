//! What is known about each provider, and the one place that changes it.

use super::Look;
use super::service::AccountService;
use super::why::{explain, needs_an_answer};
use crate::backend::*;
use crate::hub::Choice;
use crate::models::ServerProtocol;
use crate::runtime::{Capabilities, ModelInfo};
use chausar_kernel::rusqlite::{self, OptionalExtension, params};
use chausar_kernel::{
    Code, Error, Migration, Ms, NewEvent, Result, Tx, enum_col, enum_str, json_col, machine,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const MIGRATIONS: &[Migration] = &[
    Migration { module: "providers", version: 1, sql: include_str!("schema.sql") },
    Migration { module: "providers", version: 2, sql: include_str!("answers.sql") },
    Migration { module: "providers", version: 3, sql: include_str!("allowed.sql") },
    Migration { module: "providers", version: 4, sql: include_str!("prompt_cache.sql") },
    Migration { module: "providers", version: 5, sql: include_str!("workflow_usage.sql") },
];

machine! {
    /// What the owner sees about a provider. Every state can follow every other, because programs
    /// are installed, signed out and broken without asking us.
    ProviderMachine: "provider" on "providers";
    states ProviderState {
        NotInstalled = "not_installed" ("It is not installed on this computer."),
        Off = "off" ("It is not in use."),
        NeedsSignIn = "needs_sign_in" ("It needs you to sign in or enter a key."),
        Unhealthy = "unhealthy" ("It is not working, or has not been shown to work yet."),
        Ready = "ready" ("It has answered, and nothing says it stopped working."),
    }
    events ProviderEvent {
        Missing = "missing", Rest = "rest", AskSignIn = "ask_sign_in", Fail = "fail", Prove = "prove",
    }
    NotInstalled: Rest => Off, AskSignIn => NeedsSignIn, Fail => Unhealthy, Prove => Ready;
    Off: Missing => NotInstalled, AskSignIn => NeedsSignIn, Fail => Unhealthy, Prove => Ready;
    NeedsSignIn: Missing => NotInstalled, Rest => Off, Fail => Unhealthy, Prove => Ready;
    Unhealthy: Missing => NotInstalled, Rest => Off, AskSignIn => NeedsSignIn, Prove => Ready;
    Ready: Missing => NotInstalled, Rest => Off, AskSignIn => NeedsSignIn, Fail => Unhealthy;
}
impl ProviderState {
    fn event(self) -> ProviderEvent {
        match self {
            ProviderState::NotInstalled => ProviderEvent::Missing,
            ProviderState::Off => ProviderEvent::Rest,
            ProviderState::NeedsSignIn => ProviderEvent::AskSignIn,
            ProviderState::Unhealthy => ProviderEvent::Fail,
            ProviderState::Ready => ProviderEvent::Prove,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ProviderKind {
    /// A program on this computer with its own sign-in, such as Codex.
    Program,
    /// A company's service, paid with a key.
    Api,
    /// Models that run on this computer or the owner's own server.
    Local,
}

/// How to reach a provider that is not in the list, or has moved.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Reach {
    /// Explicit grants are required even for a personal workspace. Existing setups are unchanged.
    pub scoped: bool,
    /// A dedicated Codex home. Initially unbound, then permanently tied to
    /// the first verified personal account, even across a disconnect.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub codex_owner: Option<String>,
    /// Opaque identity of an explicit client replacement. Independent of health checks,
    /// timestamps and vault rewrites, including re-entering the same credential.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub client_id: String,
    /// Only a direct replacement of a connected client can retire its wait.
    /// Disconnecting and entering the same key again is not a replacement.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub replaces: Option<String>,
    /// A key replacement invalidates the previous runtime, even mid-turn. This is an opaque
    /// vault slot identifier. No credential is included in provider settings.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub service: Option<AccountService>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub protocol: Option<ServerProtocol>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub manual_model: Option<String>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub base_url: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub command: String,
    /// Local ACP copy, pinned to the executable checked during installation.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) registry: Option<super::registry::Installed>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<String>,
    /// Random private folder per Google sign-in. Independent of host-list edits.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub antigravity_account: Option<[u8; 16]>,
    /// More addresses a program may reach than those of its service.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub hosts: Vec<String>,
    /// The owner added it, so the owner can remove it.
    pub custom: bool,
}

impl Reach {
    pub fn replace_client(&mut self, connected: bool) {
        self.replaces = connected.then(|| self.client_id.clone());
        self.client_id = chausar_kernel::new_id("client");
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Provider {
    /// An additional Codex sign-in with its own history and workspace grants.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub codex_account: Option<bool>,
    /// Extra named key using that service's native protocol and locked address.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub service: Option<AccountService>,
    /// The request format of a custom server. Existing servers use Chat Completions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub protocol: Option<ServerProtocol>,
    /// Owner-entered model instead of server discovery.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manual_model: Option<String>,
    pub id: String,
    pub name: String,
    pub kind: ProviderKind,
    pub state: ProviderState,
    /// The owner said it may be used. Agents only ever use connected providers.
    pub connected: bool,
    /// Used when an agent has no choice of its own.
    pub default: bool,
    /// Added by the owner, so it can be removed.
    pub custom: bool,
    pub version: Option<String>,
    /// Who is signed in. Hidden from agents.
    pub account: Option<String>,
    pub base_url: Option<String>,
    /// Impact of changing this saved connection, shown only to the owner.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) continuity: Option<super::continuity::ConnectionReview>,
    /// Owner-only review of this account for automatic backups in the current workspace.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backup_revision: Option<String>,
    /// Owner-only review of a program for a grant in the current workspace.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub work_revision: Option<String>,
    pub models: Vec<ModelInfo>,
    /// Exact models that can make a single decision under a known price bound.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub approval_review_models: Vec<String>,
    pub capabilities: Option<Capabilities>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) prompt_cache: Option<super::prompt_cache::PromptCache>,
    /// How much of the plan is used, where the provider tells.
    pub limits: Vec<Limit>,
    /// Why it is not ready, or what to expect, in plain words.
    pub reason: Option<String>,
    /// The next thing to do about it.
    pub fix: Option<Fix>,
    /// What Chausar cannot control about it. Show it before it is chosen.
    #[serde(default)]
    pub note: Option<String>,
    /// For one with a `note`, in a business: whether the owner lets it work there
    /// (`providers.allow_work`). Empty where that needs no permission.
    #[serde(default)]
    pub works_here: Option<bool>,
    /// Raw warning about what connecting does outside Chausar. Show it before connecting or signing
    /// in, then pass it as `reviewed_access` after the owner says yes.
    #[serde(default)]
    pub before_connect: Option<String>,
    /// Addresses the owner lets it reach besides those of its service. Only for programs.
    #[serde(default)]
    pub hosts: Vec<String>,
    /// Where the owner makes a key for it. Empty when it needs none.
    #[serde(default)]
    pub key_page: Option<String>,
    /// When it was last asked how it is. Empty if never.
    pub checked_at: Option<Ms>,
    /// When a model last really answered with this key, address and account. Empty if never, and
    /// then it is not ready.
    pub answered_at: Option<Ms>,
    #[serde(skip)]
    pub glanced_at: Option<Ms>,
    #[serde(skip)]
    pub known_as: Option<String>,
    #[serde(skip)]
    pub disabled: bool,
    #[serde(skip)]
    pub spent: bool,
    #[serde(skip)]
    pub reach: Reach,
}

/// With a single connected provider there is nothing to choose, so it is the default.
const COLUMNS: &str = "*, CASE WHEN EXISTS(SELECT 1 FROM provider_choices WHERE position=0)
    THEN EXISTS(SELECT 1 FROM provider_choices c WHERE c.position=0 AND c.provider_id=providers.id)
    ELSE connected_at IS NOT NULL AND (SELECT COUNT(*) FROM providers WHERE connected_at IS NOT NULL)=1 END AS is_default";
fn row(r: &rusqlite::Row) -> rusqlite::Result<Provider> {
    let reach: Reach = json_col(r, "setup")?;
    let json = |name: &str| -> rusqlite::Result<Option<Value>> {
        let raw: Option<String> = r.get(name)?;
        Ok(raw.and_then(|t| serde_json::from_str(&t).ok()))
    };
    Ok(Provider {
        codex_account: reach.codex_owner.as_ref().map(|_| true),
        service: reach.service,
        protocol: (reach.custom
            && reach.codex_owner.is_none()
            && reach.service.is_none()
            && reach.command.is_empty())
        .then(|| reach.protocol.unwrap_or_default()),
        manual_model: reach.manual_model.clone(),
        id: r.get("id")?,
        name: r.get("name")?,
        kind: enum_col(r, "kind")?,
        state: enum_col(r, "state")?,
        connected: r.get::<_, Option<Ms>>("connected_at")?.is_some(),
        default: r.get("is_default")?,
        custom: reach.custom,
        version: r.get("version")?,
        account: r.get("account")?,
        base_url: Some(reach.base_url.clone()).filter(|u| !u.is_empty()),
        continuity: None,
        backup_revision: None,
        work_revision: None,
        models: json_col(r, "models")?,
        approval_review_models: vec![],
        capabilities: json("capabilities")?.and_then(|v| serde_json::from_value(v).ok()),
        prompt_cache: None,
        limits: json_col(r, "limits")?,
        reason: r.get("reason")?,
        fix: json("fix")?.and_then(|v| serde_json::from_value(v).ok()),
        note: None,
        works_here: None,
        before_connect: None,
        hosts: reach.hosts.clone(),
        key_page: None,
        checked_at: r.get("checked_at")?,
        glanced_at: r.get("glanced_at")?,
        answered_at: r.get("answered_at")?,
        known_as: r.get("known_as")?,
        disabled: r.get("disabled")?,
        spent: r.get("spent")?,
        reach,
    })
}
pub fn list(c: &rusqlite::Connection) -> Result<Vec<Provider>> {
    let mut q = c.prepare_cached(&format!("SELECT {COLUMNS} FROM providers ORDER BY created_at, rowid"))?;
    let all = q.query_map([], row)?.collect::<rusqlite::Result<_>>()?;
    Ok(all)
}
pub fn get(c: &rusqlite::Connection, id: &str) -> Result<Provider> {
    c.query_row(&format!("SELECT {COLUMNS} FROM providers WHERE id=?"), [id], row)
        .optional()?
        .ok_or_else(|| Error::not_found("provider", id))
}

/// Make sure a provider has a row. The name follows the program, the rest is the owner's.
pub fn ensure(tx: &Tx, id: &str, name: &str, kind: ProviderKind, reach: &Reach) -> Result<()> {
    tx.execute(
        "INSERT INTO providers(id,name,kind,state,setup,created_at,updated_at) VALUES(?1,?2,?3,'not_installed',?4,?5,?5)
         ON CONFLICT(id) DO UPDATE SET name=?2, kind=?3",
        params![id, name, enum_str(&kind)?, serde_json::to_string(reach)?, tx.now],
    )?;
    Ok(())
}
pub fn set_reach(tx: &Tx, id: &str, reach: &Reach) -> Result<()> {
    let before = get(tx, id)?.reach;
    if reach.client_id != before.client_id || reach.manual_model != before.manual_model {
        retire_backup(tx, id)?;
    }
    tx.execute("UPDATE providers SET setup=? WHERE id=?", params![serde_json::to_string(reach)?, id])?;
    Ok(())
}

fn go(tx: &Tx, p: &Provider, to: ProviderState, reason: Option<&str>) -> Result<()> {
    if p.state != to {
        tx.advance::<ProviderMachine>(&p.id, to.event(), reason)?;
    }
    Ok(())
}
pub(super) fn told(tx: &Tx, id: &str) -> Result<()> {
    tx.emit(NewEvent {
        workspace_id: None,
        topic: "providers".into(),
        kind: "updated".into(),
        entity_id: id.into(),
        data: json!({}),
    })?;
    Ok(())
}
// A replacement can retain the same provider ID and display name. It does not
// inherit the old account's place in the shared backup list.
pub(super) fn retire_backup(tx: &Tx, id: &str) -> Result<()> {
    if tx.execute("DELETE FROM provider_choices WHERE position>0 AND provider_id=?", [id])? > 0 {
        set_quota_order(tx, false)?;
        told(tx, "fallback")?;
    }
    Ok(())
}
fn review_account_changed(tx: &Tx, id: &str) -> Result<()> {
    retire_backup(tx, id)?;
    tx.emit(NewEvent {
        workspace_id: None,
        topic: "providers".into(),
        kind: "review_account_changed".into(),
        entity_id: id.into(),
        data: json!({}),
    })?;
    Ok(())
}

fn review_plan_key(id: &str) -> String {
    format!("account:review-plan:{id}")
}

pub(crate) fn review_plan_checked(db: &rusqlite::Connection, id: &str) -> Result<Option<Ms>> {
    Ok(db
        .query_row("SELECT updated_at FROM settings WHERE key=?", [review_plan_key(id)], |r| r.get(0))
        .optional()?)
}

pub(super) fn clear_review_plan(tx: &Tx, id: &str) -> Result<()> {
    tx.execute("DELETE FROM settings WHERE key=?", [review_plan_key(id)])?;
    Ok(())
}
/// Whoever waits for this provider can go on. `default` is what runs wait for when nothing was chosen.
fn wake(tx: &Tx, p: &Provider) -> Result<()> {
    if p.state == ProviderState::Ready && p.connected {
        tx.wake_jobs(&format!("provider:{}", p.id))?;
        if p.default {
            tx.wake_jobs("provider:default")?;
        }
    }
    Ok(())
}

/// Who is signed in, as a short mark. A changed plan behind the comma is still the same account.
pub(crate) fn mark(account: &str) -> String {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut h = DefaultHasher::new();
    account.split(", ").next().hash(&mut h);
    format!("{:08x}", h.finish() as u32)
}

/// Take in what a check found. A check never makes anything `ready` that has not answered.
pub fn apply(tx: &Tx, id: &str, h: &Health, how: Look) -> Result<Provider> {
    apply_health(tx, id, h, how, false)
}

/// A requested catalogue replaces the old one, including on failure or an empty reply.
pub(super) fn connect_catalog(tx: &Tx, id: &str, h: &Health) -> Result<Provider> {
    connect(tx, id)?;
    apply_health(tx, id, h, Look::Check, true)
}

fn apply_health(tx: &Tx, id: &str, h: &Health, how: Look, catalog: bool) -> Result<Provider> {
    let before = get(tx, id)?;
    if before.disabled {
        return Ok(before);
    }
    if let Some(owner) = &before.reach.codex_owner
        && h.found == Found::Proven
        && how == Look::Check
    {
        let key = crate::codex::owner_key(h.account.as_deref().ok_or_else(|| crate::fault::no_access(id))?);
        if owner.is_empty() {
            let reach = Reach { codex_owner: Some(key), ..before.reach.clone() };
            set_reach(tx, id, &reach)?;
        } else if *owner != key {
            return Err(crate::fault::no_access(id));
        }
    }
    super::sign_in_expiry::observe(tx, &before, h, how)?;
    let now_as = h.account.as_deref().map(mark);
    // These programs do not identify the signed-in accounts. A different inventory
    // cannot inherit a previous successful answer or its backup approval.
    let changed_catalog = catalog && before.answered_at.is_some() && h.models != before.models;
    let different_login = now_as.is_some() && before.known_as.is_some() && now_as != before.known_as;
    let other = changed_catalog || different_login;
    if id == crate::claude::ID
        && (different_login || (h.found == Found::NeedsSignIn && before.state != ProviderState::NeedsSignIn))
    {
        super::prompt_cache::reset_account(tx, id, None)?;
    }
    if different_login && before.kind == ProviderKind::Program {
        // A business approved the previous account. Use the ordinary revocation
        // path so work on that account and open access reviews are retired too.
        let workspaces = tx
            .prepare_cached("SELECT workspace_id FROM provider_allowed WHERE provider_id=?")?
            .query_map([id], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for workspace in workspaces {
            allow(tx, id, &workspace, false)?;
        }
    }
    if changed_catalog
        || (now_as.is_some() && now_as != before.known_as)
        || (h.found == Found::NeedsSignIn && before.state != ProviderState::NeedsSignIn)
    {
        review_account_changed(tx, id)?;
    }
    // Signed out, and it never says who it is: whoever signs in next may be someone else.
    let anyone =
        h.found == Found::NeedsSignIn && before.kind == ProviderKind::Program && before.known_as.is_none();
    let lost_program =
        matches!(id, crate::acp::antigravity::ID | "opencode" | "hermes") && h.found == Found::NotInstalled;
    let answered = before.answered_at.is_some() && !other && !anyone && !lost_program;
    let spent = before.spent && !other;
    let known_trouble = before.state == ProviderState::Unhealthy && !other && needs_an_answer(&before.fix);
    let test = || Some(Fix::new(FixKind::Test, format!("Test {}", before.name)));

    let found = |to: ProviderState| (to, h.reason.clone(), h.fix.clone());
    let (to, reason, fix) = match h.found {
        Found::NeedsSignIn => found(ProviderState::NeedsSignIn),
        Found::NotInstalled => found(ProviderState::NotInstalled),
        Found::Broken => found(ProviderState::Unhealthy),
        // Discovery can queue behind a sign-in check. Finding an executable says nothing
        // about the account, so keep the result and the action that lets the owner sign in.
        Found::Unproven if how == Look::Glance && before.state == ProviderState::NeedsSignIn => {
            (ProviderState::NeedsSignIn, before.reason.clone(), before.fix.clone())
        }
        Found::Proven | Found::Unproven if !before.connected && !answered => {
            let there = format!("{} can be used once you connect it.", before.name);
            (ProviderState::Off, h.reason.clone().or(Some(there)), None)
        }
        Found::Unproven if catalog && !answered && !spent => found(ProviderState::Unhealthy),
        // Being signed in does not end trouble that only an answer can end.
        Found::Proven | Found::Unproven if spent || known_trouble => {
            (ProviderState::Unhealthy, before.reason.clone(), before.fix.clone())
        }
        Found::Proven if answered => (ProviderState::Ready, None, None),
        Found::Unproven if answered => match before.state {
            ProviderState::Unhealthy => (ProviderState::Unhealthy, before.reason.clone(), test()),
            ProviderState::Ready => (ProviderState::Ready, before.reason.clone(), before.fix.clone()),
            _ => (ProviderState::Ready, None, None),
        },
        Found::Proven => {
            let quiet = format!("{} is set up, but no model has answered yet.", before.name);
            (ProviderState::Unhealthy, Some(quiet), test())
        }
        Found::Unproven => (ProviderState::Unhealthy, h.reason.clone(), h.fix.clone().or_else(test)),
    };
    let gone = matches!(to, ProviderState::NotInstalled | ProviderState::NeedsSignIn);
    let keep =
        |new: &Option<String>, old: &Option<String>| new.clone().or_else(|| old.clone().filter(|_| !gone));
    // A custom server's list belongs to this check and credential. An empty or failed check
    // must not keep advertising routes from an earlier address or key.
    let checked_custom_server = how == Look::Check && before.custom && before.kind == ProviderKind::Local;
    let models = if h.models.is_empty() && !gone && !other && !checked_custom_server && !catalog {
        &before.models
    } else {
        &h.models
    };
    // A full Codex check without a subscription must retire the old balance.
    let keep_limits = !other
        && h.limits.is_empty()
        && h.found == Found::Unproven
        && (how == Look::Glance || (id != crate::codex::ID && before.codex_account.is_none()));
    let limits = if keep_limits { &before.limits } else { &h.limits };
    // Keep the existing limits for ordinary provider health. A full check
    // without plan usage cannot refresh that evidence for background reviews.
    if how == Look::Check && h.found == Found::Proven && !h.limits.is_empty() {
        tx.execute(
            "INSERT INTO settings(key,value,updated_at) VALUES(?1,'true',?2)
             ON CONFLICT(key) DO UPDATE SET updated_at=?2",
            params![review_plan_key(id), tx.now],
        )?;
    } else if how == Look::Check || !keep_limits || (now_as.is_some() && now_as != before.known_as) {
        clear_review_plan(tx, id)?;
    }
    let version = h.version.clone().or(before.version.clone().filter(|_| to != ProviderState::NotInstalled));
    tx.execute(
        "UPDATE providers SET version=?, account=?, reason=?, fix=?, models=?, limits=?, capabilities=COALESCE(?,capabilities),
            answered_at=CASE WHEN ? THEN answered_at END, known_as=COALESCE(?,known_as), spent=?, glanced_at=?,
            checked_at=CASE WHEN ? THEN ? ELSE checked_at END WHERE id=?",
        params![
            version,
            keep(&h.account, &before.account),
            reason,
            fix.map(|f| serde_json::to_string(&f)).transpose()?,
            serde_json::to_string(models)?,
            serde_json::to_string(limits)?,
            h.capabilities.as_ref().map(serde_json::to_string).transpose()?,
            answered,
            now_as,
            spent,
            tx.now,
            how == Look::Check,
            tx.now,
            id
        ],
    )?;
    settle(tx, &before, to)
}
/// An unconnected program was found by reading its installation metadata.
pub(super) fn note_program_found(tx: &Tx, p: &Provider, version: Option<&str>) -> Result<()> {
    tx.execute(
        "UPDATE providers SET version=?, reason=NULL, fix=NULL, glanced_at=? WHERE id=?",
        params![version, tx.now, p.id],
    )?;
    settle(tx, p, ProviderState::Off)?;
    Ok(())
}

/// Move to `to`, tell the screens if anything they show changed, and wake whoever waited.
fn settle(tx: &Tx, before: &Provider, to: ProviderState) -> Result<Provider> {
    let reason = get(tx, &before.id)?.reason;
    go(tx, before, to, reason.as_deref())?;
    let after = get(tx, &before.id)?;
    let shown = |p: &Provider| Provider {
        checked_at: None,
        glanced_at: None,
        answered_at: p.answered_at.map(|_| 0),
        ..p.clone()
    };
    if shown(&after) != shown(before) {
        if after.state == before.state {
            told(tx, &after.id)?;
        }
        if before.state != ProviderState::Ready || !before.connected {
            wake(tx, &after)?;
        }
    }
    Ok(after)
}

/// How a real turn went. An answer is the only thing that makes a provider `ready`.
pub fn outcome(tx: &Tx, id: &str, client: Option<&str>, error: Option<&Error>) -> Result<()> {
    let p = match get(tx, id) {
        Err(e) if e.code == Code::NotFound => return Ok(()), // removed while it worked
        p => p?,
    };
    // An old response cannot prove or discredit the client that replaced it.
    if p.disabled || client.is_some_and(|id| id != p.reach.client_id) {
        return Ok(());
    }
    // A late turn cannot restore a signed-out or replaced subscription.
    if id == crate::acp::antigravity::ID && (!p.connected || p.models.is_empty()) {
        return Ok(());
    }
    let Some(e) = error else {
        tx.execute(
            "UPDATE providers SET reason=NULL, fix=NULL, spent=0, answered_at=? WHERE id=?",
            params![tx.now, id],
        )?;
        settle(tx, &p, ProviderState::Ready)?;
        if p.connected && p.answered_at.is_none() && p.reach.replaces.is_some() {
            tx.wake_jobs(&format!("provider-limit:{id}"))?;
        }
        return Ok(());
    };
    let Some(why) = explain(&p, e) else { return Ok(()) };
    if why.state == ProviderState::NeedsSignIn && p.state != ProviderState::NeedsSignIn {
        if id == crate::claude::ID {
            super::prompt_cache::reset_account(tx, id, None)?;
        }
        review_account_changed(tx, id)?;
    }
    if why.state == ProviderState::NeedsSignIn && p.kind == ProviderKind::Program {
        super::sign_in_expiry::suspend(tx, id)?;
        if matches!(id, "hermes" | "antigravity" | "opencode") {
            tx.execute("UPDATE providers SET models='[]', answered_at=NULL WHERE id=?", [id])?;
        }
    }
    tx.execute(
        "UPDATE providers SET reason=?, fix=?, spent=MAX(spent,?) WHERE id=?",
        params![why.reason, serde_json::to_string(&why.fix)?, e.code == Code::BudgetExceeded, id],
    )?;
    settle(tx, &p, why.state)?;
    Ok(())
}
/// Another key or address: nothing known about the old one counts.
pub fn start_over(tx: &Tx, id: &str) -> Result<()> {
    super::sign_in_expiry::forget(tx, id)?;
    clear_review_plan(tx, id)?;
    tx.execute(
        "UPDATE providers SET answered_at=NULL, known_as=NULL, spent=0, reason=NULL, fix=NULL WHERE id=?",
        [id],
    )?;
    Ok(())
}

/// A new Google sign-in may be a different account even with the same list of models.
pub(super) fn new_sign_in(tx: &Tx, id: &str, reach: &Reach) -> Result<()> {
    set_reach(tx, id, reach)?;
    // Preserve the sign-in action until the owner explicitly checks the new account.
    tx.execute("UPDATE providers SET spent=0, answered_at=NULL, models='[]' WHERE id=?", [id])?;
    review_account_changed(tx, id)?;
    tx.execute("DELETE FROM provider_choices WHERE provider_id=?", [id])?;
    tx.execute("DELETE FROM provider_allowed WHERE provider_id=?", [id])?;
    told(tx, id)
}

/// The owner says it may be used.
pub fn connect(tx: &Tx, id: &str) -> Result<Provider> {
    let before = get(tx, id)?;
    if before.codex_account.is_some() && !before.connected {
        keep_default(tx)?;
    }
    tx.execute(
        "UPDATE providers SET connected_at=COALESCE(connected_at,?), disabled=0 WHERE id=?",
        params![tx.now, id],
    )?;
    let after = get(tx, id)?;
    if !before.connected || before.disabled {
        told(tx, id)?;
        wake(tx, &after)?;
    }
    Ok(after)
}
/// The owner says it may not be used any more.
pub fn disconnect(tx: &Tx, id: &str) -> Result<Provider> {
    let p = get(tx, id)?;
    super::prompt_cache::reset_account(tx, id, None)?;
    clear_review_plan(tx, id)?;
    if p.connected {
        review_account_changed(tx, id)?;
    }
    super::sign_in_expiry::forget(tx, id)?;
    if id == crate::acp::antigravity::ID {
        // Retire the folder even if a CLI is still closing or an old login
        // command finishes after disconnect. Never attach it on reconnect.
        let mut reach = Reach { antigravity_account: None, ..p.reach.clone() };
        reach.replace_client(false);
        set_reach(tx, id, &reach)?;
    } else if p.reach.key_id.is_some() || p.reach.replaces.is_some() {
        set_reach(tx, id, &Reach { key_id: None, replaces: None, ..p.reach.clone() })?;
    }
    tx.execute(
        "UPDATE providers SET connected_at=NULL, answered_at=NULL, known_as=NULL, disabled=1, spent=0, account=NULL, limits='[]', fix=NULL,
            reason='You switched it off.' WHERE id=?",
        [id],
    )?;
    if matches!(id, "hermes" | "antigravity" | "opencode") {
        tx.execute("UPDATE providers SET models='[]' WHERE id=?", [id])?;
    }
    tx.execute("DELETE FROM provider_choices WHERE provider_id=?", [id])?;
    tx.execute("DELETE FROM provider_allowed WHERE provider_id=?", [id])?;
    go(tx, &p, ProviderState::Off, Some("switched off"))?;
    told(tx, id)?;
    // If one other is left, it is the default now.
    for other in list(tx)?.iter().filter(|o| o.default) {
        wake(tx, other)?;
    }
    get(tx, id)
}

/// Adding a named account must not unset an implicit default. Otherwise the original account's
/// work starts waiting for the owner to choose it again when a second one connects.
pub fn keep_default(tx: &Tx) -> Result<()> {
    if choices(tx)?.default.is_none()
        && let Some(p) = list(tx)?.into_iter().find(|p| p.default)
    {
        set_default(tx, &Choice { provider_id: Some(p.id), ..Choice::default() })?;
    }
    Ok(())
}

pub fn granted(c: &rusqlite::Connection, id: &str, workspace: &str) -> Result<bool> {
    Ok(c.query_row(
        "SELECT EXISTS (SELECT 1 FROM provider_allowed WHERE provider_id=? AND workspace_id=?)",
        params![id, workspace],
        |r| r.get(0),
    )?)
}

/// The owner lets it work for a business, or no longer does.
pub fn allow(tx: &Tx, id: &str, workspace: &str, allowed: bool) -> Result<()> {
    let p = get(tx, id)?;
    if allowed {
        tx.execute(
            "INSERT OR IGNORE INTO provider_allowed(provider_id,workspace_id,allowed_at) VALUES(?,?,?)",
            params![id, workspace, tx.now],
        )?;
        wake(tx, &p)?;
    } else if tx
        .execute("DELETE FROM provider_allowed WHERE provider_id=? AND workspace_id=?", [id, workspace])?
        > 0
    {
        super::prompt_cache::revoke(tx, &p, workspace)?;
        // Re-granting in the same clock tick must still retire earlier private chats.
        tx.emit(NewEvent::new(workspace, "providers", "access_revoked", id, json!({})))?;
    }
    told(tx, id)
}
/// `None` where nobody has to allow it: a workspace of the owner's own.
pub fn allowed(c: &rusqlite::Connection, id: &str, workspace: &str) -> Result<Option<bool>> {
    let found: Option<(bool, bool)> = c
        .query_row(
            "SELECT kind='personal', EXISTS(SELECT 1 FROM provider_allowed WHERE provider_id=?1 AND workspace_id=w.id)
             FROM workspaces w WHERE id=?2",
            [id, workspace],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    // A workspace nobody knows is no reason to let it in.
    Ok(found.map_or(Some(false), |(own, yes)| (!own).then_some(yes)))
}

/// The owner's default and what to use when it fails.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Choices {
    pub default: Option<Choice>,
    /// Saved order before any opt-in quota comparison. Empty means no shared backups.
    pub fallback: Vec<Choice>,
    /// A preference for the saved shared list only. Absent on older engines.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quota_order: Option<bool>,
    /// Returned to the host owner for edits to that preference.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quota_revision: Option<String>,
}
pub fn choices(c: &rusqlite::Connection) -> Result<Choices> {
    let mut q = c.prepare_cached(
        "SELECT position, provider_id, model, effort FROM provider_choices ORDER BY position",
    )?;
    let mut out = Choices::default();
    let rows = q.query_map([], |r| {
        let effort: Option<String> = r.get("effort")?;
        let choice = Choice {
            provider_id: r.get("provider_id")?,
            model: r.get("model")?,
            effort: effort.and_then(|e| serde_json::from_value(e.into()).ok()),
        };
        Ok((r.get::<_, i64>("position")?, choice))
    })?;
    for r in rows {
        let (position, choice) = r?;
        if position == 0 { out.default = Some(choice) } else { out.fallback.push(choice) }
    }
    Ok(out)
}
fn put_choice(tx: &Tx, position: usize, c: &Choice) -> Result<()> {
    let effort = c.effort.as_ref().map(enum_str).transpose()?;
    tx.execute(
        "INSERT OR REPLACE INTO provider_choices(position,provider_id,model,effort) VALUES(?,?,?,?)",
        params![position as i64, c.provider_id, c.model, effort],
    )?;
    Ok(())
}
pub fn set_default(tx: &Tx, c: &Choice) -> Result<()> {
    put_choice(tx, 0, c)?;
    let id = c.provider_id.as_deref().unwrap_or_default();
    told(tx, id)?;
    wake(tx, &get(tx, id)?)
}
const QUOTA_ORDER: &str = "account:shared-backup-quota";

pub(crate) fn quota_order(db: &rusqlite::Connection) -> Result<bool> {
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM settings WHERE key=? AND value='true')",
        [QUOTA_ORDER],
        |r| r.get(0),
    )?)
}

pub(super) fn set_quota_order(tx: &Tx, enabled: bool) -> Result<()> {
    if enabled {
        tx.execute(
            "INSERT OR REPLACE INTO settings(key,value,updated_at) VALUES(?,'true',?)",
            params![QUOTA_ORDER, tx.now],
        )?;
    } else {
        tx.execute("DELETE FROM settings WHERE key=?", [QUOTA_ORDER])?;
    }
    Ok(())
}

pub fn set_fallback(tx: &Tx, all: &[Choice]) -> Result<()> {
    tx.execute("DELETE FROM provider_choices WHERE position>0", [])?;
    for (i, c) in all.iter().enumerate() {
        put_choice(tx, i + 1, c)?;
    }
    told(tx, "fallback")
}
