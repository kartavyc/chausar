//! The kernel's own tables and operations: workspaces, permissions, requests, receipts, work, audit.

use crate::approval::{self, Answer, Approval, ApprovalMachine, ApprovalState};
use crate::clock::Ms;
use crate::db::{Migration, new_id};
use crate::error::{Error, Result};
use crate::event::{Event, NewEvent};
use crate::external::{self, Receipt, ReceiptMachine, ReceiptState};
use crate::job::{self, Job, JobMachine, JobState};
use crate::kernel::{Actor, Ctx, Kernel, Role, Setup};
use crate::machine::MachineInfo;
use crate::op::{ById, DONE, Done, Effect, Empty, Facts, Op, ToolSpec};
use crate::people::actions;
use crate::policy::{self, PolicyInput};
use crate::provisioning;
use rusqlite::{OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub(crate) const MIGRATIONS: &[Migration] = &[
    Migration { module: "kernel", version: 1, sql: include_str!("base.sql") },
    Migration {
        module: "kernel",
        version: 2,
        sql: "ALTER TABLE receipts ADD COLUMN run_id TEXT; ALTER TABLE receipts ADD COLUMN step TEXT; CREATE INDEX receipts_run ON receipts(run_id) WHERE run_id IS NOT NULL;",
    },
    // Forgotten people, as slow salted hashes of their addresses (see `forget::mark`).
    Migration {
        module: "kernel",
        version: 3,
        sql: "CREATE TABLE forgotten_addresses(workspace_id TEXT NOT NULL, hash TEXT NOT NULL, at INTEGER NOT NULL, PRIMARY KEY(workspace_id, hash)) STRICT;",
    },
    // When a yes also answered for the later half of what it agreed to (`Ctx::call_under`).
    Migration {
        module: "kernel",
        version: 4,
        sql: "ALTER TABLE approvals ADD COLUMN used_later_at INTEGER;",
    },
    // Which agents had a hand in what was asked (`Ctx::hands`).
    Migration {
        module: "kernel",
        version: 5,
        sql: "ALTER TABLE approvals ADD COLUMN agents TEXT NOT NULL DEFAULT '[]';",
    },
    // Workspaces held asleep, and events kept for subscribers until they wake (`hold`).
    Migration { module: "kernel", version: 6, sql: crate::hold::MIGRATION },
    // Which tool call made which attempt at an outside action (`external::of_call`).
    Migration {
        module: "kernel",
        version: 7,
        sql: "CREATE TABLE receipt_calls(call_id TEXT NOT NULL, receipt_id TEXT NOT NULL REFERENCES receipts(id) ON DELETE CASCADE, attempt INTEGER NOT NULL, run_id TEXT NOT NULL, workspace_id TEXT NOT NULL, at INTEGER NOT NULL, PRIMARY KEY(call_id, receipt_id)) STRICT; CREATE INDEX receipt_calls_receipt ON receipt_calls(receipt_id);",
    },
    Migration {
        module: "kernel",
        version: 8,
        sql: "ALTER TABLE approvals ADD COLUMN native_permission_delivery TEXT CHECK(native_permission_delivery IN ('waiting','withheld','cancelled','uncertain','sent'));",
    },
    Migration { module: "kernel", version: 9, sql: include_str!("policy/spending.sql") },
];

crate::machine! {
    /// A space for one business or one side of life. Everything belongs to exactly one.
    WorkspaceMachine: "workspace" on "workspaces";
    states WorkspaceState { Active = "active" ("In use."), Archived = "archived" ("Put away. Nothing runs here until you bring it back.") }
    events WorkspaceEvent { Archive = "archive", Restore = "restore" }
    Active: Archive => Archived;
    Archived: Restore => Active;
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Workspace {
    pub id: String,
    pub name: String,
    /// `personal` or `business`.
    pub kind: WorkspaceKind,
    pub currency: String,
    /// IANA time zone, such as Asia/Kolkata.
    pub timezone: String,
    /// `en` or `hi`.
    pub language: String,
    pub icon: Option<String>,
    pub color: Option<String>,
    pub state: WorkspaceState,
    pub settings: Value,
    pub created_at: Ms,
    pub updated_at: Ms,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum WorkspaceKind {
    Personal,
    Business,
}
fn load_ws(r: &rusqlite::Row) -> rusqlite::Result<Workspace> {
    Ok(Workspace {
        id: r.get("id")?,
        name: r.get("name")?,
        kind: crate::db::enum_col(r, "kind")?,
        currency: r.get("currency")?,
        timezone: r.get("timezone")?,
        language: r.get("language")?,
        icon: r.get("icon")?,
        color: r.get("color")?,
        state: crate::db::enum_col(r, "state")?,
        settings: crate::db::json_col(r, "settings")?,
        created_at: r.get("created_at")?,
        updated_at: r.get("updated_at")?,
    })
}
pub fn workspace(c: &rusqlite::Connection, id: &str) -> Result<Workspace> {
    c.query_row("SELECT * FROM workspaces WHERE id=?", [id], load_ws)
        .optional()?
        .ok_or_else(|| Error::not_found("workspace", id))
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
pub struct WorkspaceCreate {
    pub name: String,
    pub kind: WorkspaceKind,
    #[serde(default)]
    pub currency: Option<String>,
    #[serde(default)]
    pub timezone: Option<String>,
    #[serde(default)]
    pub language: Option<String>,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub color: Option<String>,
}
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
pub struct WorkspaceUpdate {
    pub id: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub currency: Option<String>,
    #[serde(default)]
    pub timezone: Option<String>,
    #[serde(default)]
    pub language: Option<String>,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub color: Option<String>,
    /// Merged into the saved settings, key by key.
    #[serde(default)]
    pub settings: Option<serde_json::Map<String, Value>>,
}
pub(crate) fn check_place(currency: &str, timezone: &str, language: &str) -> Result<()> {
    crate::money::Money::zero(currency)?;
    if timezone.parse::<chrono_tz::Tz>().is_err() {
        return Err(Error::invalid(format!("\"{timezone}\" is not a time zone we know."))
            .recovery("Use a name like Asia/Kolkata."));
    }
    if !matches!(language, "en" | "hi") {
        return Err(Error::invalid("Choose English or Hindi."));
    }
    Ok(())
}
/// Optional provisioner for the lead agent. A workspace returned to a caller
/// must be usable before the first asynchronous subscriber catches up.
pub struct WorkspaceLead(pub fn(&crate::db::Tx, &str) -> Result<()>);

/// Prepare any engine-wide tool server offers for a newly created workspace.
pub struct WorkspaceOffers(pub fn(&crate::db::Tx, &str) -> Result<()>);

/// A module can reserve a workspace name for a separately reviewed control.
pub struct WorkspaceNameGuard(pub fn(&Ctx, &rusqlite::Connection, &Workspace) -> Result<()>);

/// Resolve the active workspaces in a saved team within the caller's read snapshot.
pub struct ManagedWorkspaces(pub fn(&rusqlite::Connection, &str) -> Result<Vec<ManagedWorkspace>>);

pub struct ManagedWorkspace {
    pub id: String,
    /// The personal workspace is the team's stable member slot, regardless of paired devices.
    pub personal: bool,
}

/// Used by both single and team setup, in the transaction creating the rooms.
pub fn create_ready_workspace(k: &Kernel, tx: &crate::db::Tx, w: WorkspaceCreate) -> Result<Workspace> {
    let result = create_workspace(tx, w)?;
    if let Some(lead) = k.ext::<WorkspaceLead>() {
        (lead.0)(tx, &result.id)?;
    }
    if let Some(offers) = k.ext::<WorkspaceOffers>() {
        (offers.0)(tx, &result.id)?;
    }
    Ok(result)
}

/// Bootstrap also works before any modules have been started.
pub fn create_workspace(tx: &crate::db::Tx, w: WorkspaceCreate) -> Result<Workspace> {
    let name = w.name.trim();
    if name.is_empty() {
        return Err(Error::invalid("Give the workspace a name."));
    }
    let config = provisioning::read(tx)?;
    config.admit_workspace(tx)?;
    let defaults = config.workspace_defaults;
    let (currency, tz, lang) = (
        w.currency.unwrap_or(defaults.currency).to_uppercase(),
        w.timezone.unwrap_or(defaults.timezone),
        w.language.unwrap_or(defaults.language),
    );
    check_place(&currency, &tz, &lang)?;
    let id = new_id("ws");
    tx.execute(
        "INSERT INTO workspaces(id,name,kind,currency,timezone,language,icon,color,state,settings,created_at,updated_at,workspace_id) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,'active','{}',?9,?9,?1)",
        params![id, name, crate::db::enum_str(&w.kind)?, currency, tz, lang, w.icon, w.color, tx.now],
    )?;
    tx.emit(NewEvent::new(&id, "workspaces", "created", &id, json!({"name": name})))?;
    workspace(tx, &id)
}
pub(crate) fn ensure_first_workspace(k: &Kernel) -> Result<()> {
    k.db().write(|tx| {
        let n: i64 = tx.query_row("SELECT count(*) FROM workspaces", [], |r| r.get(0))?;
        if n == 0 {
            create_workspace(
                tx,
                WorkspaceCreate {
                    name: "Personal".into(),
                    kind: WorkspaceKind::Personal,
                    currency: None,
                    timezone: None,
                    language: None,
                    icon: None,
                    color: None,
                },
            )?;
        }
        Ok(())
    })
}

#[derive(Debug, Clone, Default, Deserialize, Serialize, JsonSchema)]
#[serde(default)]
pub struct PolicySave {
    /// Leave out to create a new one.
    pub id: Option<String>,
    pub policy: Option<PolicyInput>,
    /// `playbook:<id>` when a playbook the owner installed brings it. Only the owner's own side may
    /// say so; otherwise it is recorded under whoever saved it.
    pub origin: Option<String>,
    /// Save a reviewed inbox email rule for one agent.
    pub agent_email: bool,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct PolicyRemove {
    id: String,
    /// Remove only a permission created for this agent's email settings.
    agent_email_for: Option<String>,
}

// One rule for agents, workflows and people at paired devices: `people`.
fn bound(c: &Ctx) -> bool {
    c.bound()
}
fn limited_to(c: &Ctx) -> Result<Option<String>> {
    c.limited_to()
}
fn here(c: &Ctx, ws: Option<&str>, what: &str, id: &str) -> Result<()> {
    c.here(ws, what, id)
}
/// Chausar's own work carries the owner's answers, so nobody else can stop or repeat it.
fn own_work(c: &Ctx, j: &Job) -> Result<()> {
    here(c, j.workspace_id.as_deref(), "job", &j.id)?;
    let owner = matches!(c.actor, Actor::Owner | Actor::System { .. });
    if !owner && j.kind.starts_with("kernel.") {
        return Err(Error::new(crate::Code::Denied, "Only the owner can stop or repeat this work."));
    }
    Ok(())
}
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
pub struct Me {
    /// This is the host owner's own connection, never a paired or relayed login.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub host_owner: bool,
    /// The paired participant, absent on the administrator's own devices.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_id: Option<String>,
    pub role: Role,
    /// The workspaces this device may see; absent when that is every one, also those made later.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspaces: Option<Vec<String>>,
    /// The operations this device may call; absent when that is all of them. One that is here can
    /// still be refused for what a particular call would do.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub may: Option<Vec<String>>,
    /// The agents the owner chose for this device in the open workspace, and how far it may go with
    /// each. Absent when the owner has not chosen, and its role alone decides.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agents: Option<BTreeMap<String, crate::people::agents::AgentLevel>>,
}
#[derive(Debug, Clone, Default, Deserialize, Serialize, JsonSchema)]
#[serde(default)]
pub struct ApprovalsList {
    pub state: Option<ApprovalState>,
    /// Include every workspace, not only the open one.
    pub all_workspaces: bool,
}
#[derive(Debug, Clone, Default, Deserialize, Serialize, JsonSchema)]
#[serde(default)]
pub struct ReceiptsList {
    pub state: Option<ReceiptState>,
}
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
pub struct ReceiptSettle {
    pub id: String,
    pub happened: bool,
    #[serde(default)]
    pub note: Option<String>,
    /// `attempts` of the receipt as the person read it. An answer about an earlier attempt is
    /// refused, never taken for the one that is open now.
    #[serde(default)]
    pub attempt: Option<u32>,
}
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
pub struct ActivityQuery {
    /// Only events before this sequence number, for paging back.
    #[serde(default)]
    pub before: Option<i64>,
    #[serde(default)]
    pub topics: Vec<String>,
    #[serde(default)]
    pub entity_id: Option<String>,
    #[serde(default = "fifty")]
    pub limit: u32,
}
fn fifty() -> u32 {
    50
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Transition {
    pub machine: String,
    pub entity_id: String,
    pub from: String,
    pub event: String,
    pub to: String,
    pub reason: Option<String>,
    pub actor: String,
    pub at: Ms,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct DecisionRow {
    pub actor: String,
    pub tool: String,
    pub effect: Effect,
    pub rule: policy::Rule,
    pub policy_id: Option<String>,
    pub because: String,
    pub summary: Option<String>,
    pub at: Ms,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review: Option<crate::review::ReviewAudit>,
}
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
pub struct ToolSearch {
    /// What you want to do, in a few words.
    pub query: String,
    #[serde(default = "twelve")]
    pub limit: u32,
}
fn twelve() -> u32 {
    12
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ToolHit {
    pub name: String,
    pub title: String,
    pub description: String,
    pub effect: Effect,
    pub input_schema: Value,
}
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
pub struct ToolCall {
    pub name: String,
    #[serde(default)]
    pub input: Value,
}

async fn show_tool_call(c: Ctx, input: Value) -> Result<Vec<crate::shown::Shown>> {
    let Some(name) = input["name"].as_str() else { return Ok(crate::shown::as_written(&input)) };
    if name == "tools.call" {
        return Err(Error::invalid("Name the tool you want to run."));
    }
    let Some(op) = c.k.ops().get(name).filter(|op| op.has_discovery_predicate()) else {
        return Ok(crate::shown::as_written(&input));
    };
    // The wrapper can be asked about before dispatch. Use the scoped operation's own preview
    // so it can refuse a saved approval without exposing its private input.
    crate::shape::check(&op.spec.input_schema, &input["input"])?;
    let mut shown = crate::shown::input_in_words(&json!({"name": name}));
    shown.extend(op.try_shown(&c, &input["input"]).await?);
    Ok(shown)
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
pub struct SettingKey {
    pub key: String,
}
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
pub struct Setting {
    pub key: String,
    pub value: Value,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Backup {
    pub path: String,
    pub bytes: u64,
    pub created_at: Ms,
}
/// An operation this engine has, so a screen can tell what is available before offering it.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct OperationInfo {
    pub name: String,
    pub title: String,
    pub description: String,
    pub effect: Effect,
    pub input_schema: Value,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Health {
    pub version: String,
    pub database: String,
    pub last_seq: i64,
    pub jobs: std::collections::BTreeMap<String, i64>,
    pub uncertain_receipts: i64,
    pub pending_approvals: i64,
    /// Only the owner sees whether an update would disrupt an active sign-in or send.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restart: Option<RestartActivity>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct RestartActivity {
    pub signing_in: bool,
    pub sending: bool,
}

/// Default delivery while an agent is busy, managed by the chat queue.
pub const CHAT_DELIVERY: &str = "messages.delivery_default";
/// The private server default and agent exceptions are managed by the agents module.
pub const COMMIT_ATTRIBUTION: &str = "agents.commit_attribution";
/// Server consent and exceptions for agent-requested fresh chat context.
pub const AGENT_STARTED_CHATS: &str = "agents.agent_started_chats";
/// Optional outlines and reading time for longer work.
pub const OPENING_PLANS: &str = "agents.opening_plans";
/// The owner's text for every agent on this server, also managed by the agents module.
pub const SERVER_GUIDANCE: &str = "agents.server_guidance";

/// Read a machine-wide setting.
pub fn setting(c: &rusqlite::Connection, key: &str) -> Result<Option<Value>> {
    let raw: Option<String> =
        c.query_row("SELECT value FROM settings WHERE key=?", [key], |r| r.get(0)).optional()?;
    raw.map(|s| serde_json::from_str(&s).map_err(Into::into)).transpose()
}
pub fn set_setting(tx: &crate::db::Tx, key: &str, value: &Value) -> Result<()> {
    tx.execute("INSERT INTO settings(key,value,updated_at) VALUES(?1,?2,?3) ON CONFLICT(key) DO UPDATE SET value=?2, updated_at=?3", params![key, value.to_string(), tx.now])?;
    tx.emit(NewEvent {
        workspace_id: None,
        topic: "settings".into(),
        kind: "updated".into(),
        entity_id: key.into(),
        data: json!({}),
    })?;
    Ok(())
}

/// Rank tools for a plain-words request: name and title hits count more than description hits.
pub fn rank_tools(tools: Vec<ToolSpec>, query: &str, limit: usize) -> Vec<ToolSpec> {
    let words: Vec<String> = query
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.len() > 1)
        .map(str::to_string)
        .collect();
    let mut scored: Vec<(usize, ToolSpec)> = tools
        .into_iter()
        .filter_map(|t| {
            let (n, ti, d) = (t.name.to_lowercase(), t.title.to_lowercase(), t.description.to_lowercase());
            let hit = |w: &String| {
                let stem = w.strip_suffix('s').unwrap_or(w);
                if n.contains(stem) {
                    5
                } else if ti.contains(stem) {
                    3
                } else {
                    usize::from(d.contains(stem))
                }
            };
            let s: usize = words.iter().map(hit).sum();
            (s > 0).then_some((s, t))
        })
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.name.cmp(&b.1.name)));
    scored.into_iter().take(limit).map(|(_, t)| t).collect()
}

pub(crate) fn register(s: &mut Setup) {
    s.provide(std::sync::Arc::new(crate::people::Cache::default()));
    s.machine::<JobMachine>();
    s.machine::<ApprovalMachine>();
    // What changed since a request was opened, sent with the refusal (`shown::changed_since`).
    s.ops.export::<crate::shown::Changed>();
    s.machine::<ReceiptMachine>();
    s.machine::<WorkspaceMachine>();
    s.job("kernel.approved_call", approval::ApprovedCall);
    s.job("kernel.approval_expiry", approval::ApprovalExpiry);
    s.job(crate::forget::AGAIN, crate::forget::Again);
    policy::defaults::register(s);
    policy::spending::register(s);
    crate::hold::register(s);
    let o = &mut s.ops;

    o.add(Op::read("workspaces.list", "List workspaces"), |c: Ctx, _: Empty| async move {
        let mut all = c.read(|db| {
            let mut q = db.prepare("SELECT * FROM workspaces ORDER BY created_at")?;
            Ok(q.query_map([], load_ws)?.collect::<rusqlite::Result<Vec<Workspace>>>()?)
        })?;
        // A person knows only the workspaces they were given.
        if matches!(c.actor, Actor::Person { .. }) {
            let theirs = c.k.theirs(&c.actor, None)?;
            all.retain(|w| theirs.contains(&w.id));
        }
        // An agent, workflow or routine sees the workspace it works in and no other, not even by
        // name: work a limited teammate has a hand in sees no more than that teammate.
        if c.bound() && !matches!(c.actor, Actor::Person { .. }) {
            let me = c.workspace_opt();
            all.retain(|w| me.as_deref() == Some(w.id.as_str()));
        }
        Ok(all)
    });
    o.add(Op::write("workspaces.create", "Create a workspace").describe("Create a separate space for a business or a side of life. Each has its own customers, agents, permissions and money."), |c: Ctx, i: WorkspaceCreate| async move {
        c.write(|tx| create_ready_workspace(&c.k, tx, i))
    });
    // Limits are kept in the workspace's time zone and currency, and every area keeps its own rules in
    // its settings, so changing those is changing what may be done.
    let governs = |v: &Value| {
        let touched = ["settings", "timezone", "currency"].into_iter().filter(|k| !v[*k].is_null());
        let what = touched.map(|k| if k == "timezone" { "time zone" } else { k }).collect::<Vec<_>>();
        Facts {
            effect: (!what.is_empty()).then_some(Effect::Admin),
            object_id: v["id"].as_str().map(str::to_string),
            summary: (!what.is_empty()).then(|| format!("Change this workspace's {}", what.join(", "))),
            ..Default::default()
        }
    };
    o.add(Op::write("workspaces.update", "Change a workspace").describe("Change the name, language, icon or colour of this workspace. Its time zone, currency and settings decide what may be done here, so the owner is always asked about those.").facts(governs), |c: Ctx, i: WorkspaceUpdate| async move {
        here(&c, Some(&i.id), "workspace", &i.id)?;
        c.write(|tx| {
            let mut w = workspace(tx, &i.id)?;
            if i.name.as_ref().is_some_and(|name| name.trim() != w.name)
                && let Some(guard) = c.k.ext::<WorkspaceNameGuard>()
            {
                (guard.0)(&c, tx, &w)?;
            }
            w.name = i.name.unwrap_or(w.name);
            w.currency = i.currency.unwrap_or(w.currency).to_uppercase();
            w.timezone = i.timezone.unwrap_or(w.timezone);
            w.language = i.language.unwrap_or(w.language);
            w.icon = i.icon.or(w.icon);
            w.color = i.color.or(w.color);
            check_place(&w.currency, &w.timezone, &w.language)?;
            if let (Some(mut new), Value::Object(old)) = (i.settings, &mut w.settings) {
                // Validate incoming fields only. A legacy typo must not lock the rest of the workspace.
                if let Some(value) = new.get_mut("gstin").filter(|v| !v.is_null()) {
                    let number = value.as_str().ok_or_else(|| Error::invalid("This is not a valid GSTIN. Check each character."))?.trim().to_ascii_uppercase();
                    if !number.is_empty() {
                        crate::money::gstin_state(&number)?;
                    }
                    *value = Value::String(number);
                }
                old.extend(new);
                old.retain(|_, v| !v.is_null());
            }
            tx.execute(
                "UPDATE workspaces SET name=?, currency=?, timezone=?, language=?, icon=?, color=?, settings=?, updated_at=? WHERE id=?",
                params![w.name.trim(), w.currency, w.timezone, w.language, w.icon, w.color, w.settings.to_string(), tx.now, w.id],
            )?;
            tx.emit(NewEvent::new(&w.id, "workspaces", "updated", &w.id, json!({})))?;
            workspace(tx, &w.id)
        })
    });
    o.add(Op::write("workspaces.archive", "Archive a workspace").ui_only(), |c: Ctx, i: ById| async move {
        c.write(|tx| {
            tx.advance::<WorkspaceMachine>(&i.id, WorkspaceEvent::Archive, None)?;
            workspace(tx, &i.id)
        })
    });
    o.add(
        Op::write("workspaces.restore", "Bring back a workspace").ui_only(),
        |c: Ctx, i: ById| async move {
            c.write(|tx| {
                tx.advance::<WorkspaceMachine>(&i.id, WorkspaceEvent::Restore, None)?;
                workspace(tx, &i.id)
            })
        },
    );

    o.add(
        Op::read("permissions.list", "List standing permissions")
            .describe("What agents may do here without asking, with limits."),
        |c: Ctx, _: Empty| async move {
            let ws = c.workspace()?.to_string();
            c.read(|db| policy::list(db, &ws))
        },
    );
    o.add(Op::new(Effect::Admin, "permissions.save", "Save a standing permission").describe("Propose or change a standing permission: which tools, for whom, with what limits. When an agent calls this the owner is always asked.").shows_in(|c: Ctx, v: Value| async move {
        // The permission in full, as `decide` will match it; and, for a change, what it was.
        let Ok(p) = serde_json::from_value::<PolicyInput>(v["policy"].clone()) else {
            return crate::shown::input_in_words(&v);
        };
        let Ok(ws) = c.workspace().map(str::to_string) else { return crate::shown::input_in_words(&v) };
        let mut out = vec![crate::shown::Shown::new("Name", p.title.clone())];
        let now = c.read(|db| Ok(policy::in_full(&c.k, db, &ws, p.rule, &p.scope, &p.limits))).unwrap_or_default();
        let was = v["id"].as_str().and_then(|id| c.read(|db| policy::get(db, id)).ok()).filter(|o| o.workspace_id == ws);
        match was {
            Some(old) => {
                let before = c.read(|db| Ok(policy::in_full(&c.k, db, &ws, old.rule, &old.scope, &old.limits))).unwrap_or_default();
                for s in now {
                    match before.iter().find(|b| b.label == s.label) {
                        Some(b) if b.text != s.text => out.push(crate::shown::Shown::change(s.label, b.text.clone(), s.text)),
                        _ => out.push(s),
                    }
                }
            }
            None => out.extend(now),
        }
        out.push(crate::shown::Shown::new("Switched on", if p.enabled { "yes" } else { "no" }));
        out
    }).facts(|v| {
        let p = serde_json::from_value::<PolicyInput>(v["policy"].clone()).ok();
        Facts {
            object_id: v["id"].as_str().map(str::to_string),
            summary: p.map(|p| policy::describe(p.rule, &p.scope, &p.limits)),
            ..Default::default()
        }
    }), |c: Ctx, i: PolicySave| async move {
        let ws = c.workspace()?.to_string();
        let p = i.policy.ok_or_else(|| Error::invalid("Describe the permission."))?;
        if i.agent_email {
            if !policy::agent_email::owner(&c.actor) {
                return Err(Error::new(crate::Code::Denied, "Only the owner can save this email permission."));
            }
            if i.id.is_some() || i.origin.is_some() {
                return Err(Error::invalid("Create a new rule for this email permission."));
            }
            return c.write(|tx| policy::agent_email::create(&c, tx, &ws, p));
        }
        let origin = match i.origin {
            Some(o) if !matches!(c.actor, Actor::Owner | Actor::System { .. }) || !o.starts_with("playbook:") => {
                return Err(Error::invalid("Only an installed playbook can be named as where a permission came from."));
            }
            Some(o) => o,
            None => c.actor.to_string(),
        };
        c.write(|tx| policy::save(tx, &ws, i.id.as_deref(), p, &origin))
    });
    o.add(
        Op::new(Effect::Admin, "permissions.remove", "Remove a standing permission")
            .shows_in(|c: Ctx, v: Value| async move {
                let p = v["id"].as_str().and_then(|id| c.read(|db| policy::get(db, id)).ok());
                match p.filter(|p| here(&c, Some(&p.workspace_id), "permission", &p.id).is_ok()) {
                    Some(p) => {
                        let mut out = vec![crate::shown::Shown::new("Remove", p.title.clone())];
                        out.extend(
                            c.read(|db| {
                                Ok(policy::in_full(&c.k, db, &p.workspace_id, p.rule, &p.scope, &p.limits))
                            })
                            .unwrap_or_default(),
                        );
                        out
                    }
                    None => crate::shown::input_in_words(&v),
                }
            })
            .facts_in(|c: Ctx, v: Value| async move {
                let id = v["id"].as_str().map(str::to_string);
                let p = id.as_deref().and_then(|id| c.read(|db| policy::get(db, id)).ok());
                let p = p.filter(|p| here(&c, Some(&p.workspace_id), "permission", &p.id).is_ok());
                let summary = p.map(|p| {
                    format!("Remove \"{}\" ({})", p.title, policy::describe(p.rule, &p.scope, &p.limits))
                });
                Facts { object_id: id, summary, ..Default::default() }
            }),
        |c: Ctx, i: PolicyRemove| async move {
            c.write(|tx| {
                let p = policy::get(tx, &i.id)?;
                here(&c, Some(&p.workspace_id), "permission", &i.id)?;
                if let Some(agent) = &i.agent_email_for
                    && (!policy::agent_email::owner(&c.actor)
                        || p.workspace_id != c.workspace()?
                        || !policy::agent_email::belongs_to(&p, agent))
                {
                    return Err(Error::not_found("permission", &i.id));
                }
                tx.execute("DELETE FROM policies WHERE id=?", [&i.id])?;
                tx.emit(NewEvent::new(
                    &p.workspace_id,
                    "policies",
                    "deleted",
                    &i.id,
                    json!({"title": p.title}),
                ))?;
                Ok(DONE)
            })
        },
    );
    o.add(
        Op::read("permissions.decisions", "Recent permission decisions").ui_only(),
        |c: Ctx, _: Empty| async move {
            let ws = c.workspace()?.to_string();
            c.read(|db| {
                let mut q = db.prepare(
                    "SELECT d.*, (SELECT e.data FROM events e WHERE e.entity_id=CAST(d.id AS TEXT)
                     AND e.topic=?2 AND e.workspace_id=d.workspace_id ORDER BY e.seq DESC LIMIT 1) AS review
                     FROM decisions d WHERE d.workspace_id=?1 ORDER BY d.id DESC LIMIT 200",
                )?;
                let rows = q.query_map(rusqlite::params![ws, crate::review::TOPIC], |r| {
                    let tool: String = r.get("tool")?;
                    let hide = actions::private(&c, &tool);
                    Ok(DecisionRow {
                        actor: r.get("actor")?,
                        tool,
                        effect: crate::db::enum_col(r, "effect")?,
                        rule: crate::db::enum_col(r, "rule")?,
                        policy_id: r.get("policy_id")?,
                        because: if hide { String::new() } else { r.get("because")? },
                        summary: if hide { None } else { r.get("summary")? },
                        at: r.get("at")?,
                        review: if hide {
                            None
                        } else {
                            r.get::<_, Option<String>>("review")?
                                .and_then(|data| serde_json::from_str(&data).ok())
                        },
                    })
                })?;
                Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
            })
        },
    );

    o.add(
        Op::read("approvals.list", "List requests waiting for the owner"),
        |c: Ctx, i: ApprovalsList| async move {
            let ws = if i.all_workspaces && !bound(&c) { None } else { Some(c.workspace()?.to_string()) };
            let rows = c.read(|db| approval::list_at(db, ws.as_deref(), i.state, Some(c.k.now())))?;
            Ok(rows.into_iter().map(|a| actions::request(&c, a)).collect::<Vec<_>>())
        },
    );
    o.add(Op::read("approvals.get", "Look at one request"), |c: Ctx, i: ById| async move {
        let a = c.read(|db| approval::get(db, &i.id))?;
        here(&c, Some(&a.workspace_id), "request", &i.id)?;
        Ok(actions::request(&c, approval::at_deadline(a, c.k.now())))
    });
    o.add(
        Op::write("approvals.watch", "Keep a request open while reviewing it").ui_only().owner_only(),
        |c: Ctx, i: approval::WatchApproval| async move { approval::watch(&c, i) },
    );
    // The same look `approvals.answer` takes, early enough for the owner to see the new price.
    o.add(
        Op::read("approvals.preview", "Look at an edited request").ui_only(),
        |c: Ctx, i: approval::EditedRequest| async move {
            // Bound, so a yes to the edited call names what was on the screen (`Answer::seen`).
            let req = c.read(|db| approval::get(db, &i.id))?;
            here(&c, Some(&req.workspace_id), "request", &i.id)?;
            if actions::private(&c, &req.tool) {
                return Err(crate::people::nothing_here());
            }
            let f: crate::op::Facts = approval::now(&c, &req, &i.input).await?;
            Ok(f)
        },
    );
    o.add(
        Op::new(Effect::Admin, "approvals.answer", "Answer a request").ui_only(),
        |c: Ctx, i: Answer| async move {
            let a: Approval = approval::answer(&c, i).await?;
            Ok(a)
        },
    );

    o.add(
        Op::read("receipts.list", "List external actions")
            .describe("Everything Chausar did outside itself, with proof or the reason it failed."),
        |c: Ctx, i: ReceiptsList| async move {
            let ws = c.workspace()?.to_string();
            let rows = c.read(|db| external::list(db, &ws, i.state, 200))?;
            Ok(rows.into_iter().map(|r| r.for_reader(&c)).collect::<Vec<_>>())
        },
    );
    o.add(Op::read("receipts.get", "Look at one receipt"), |c: Ctx, i: ById| async move {
        let r = c.read(|db| external::get(db, &i.id))?;
        here(&c, r.workspace_id.as_deref(), "receipt", &i.id)?;
        Ok(r.for_reader(&c))
    });
    o.add(
        Op::write("receipts.settle", "Settle an uncertain action").ui_only().owner_only(),
        |c: Ctx, i: ReceiptSettle| async move {
            // Inbox mirrors the owner's decision. Connectors use their own evidence to settle.
            if !matches!(c.actor, Actor::Owner) {
                return Err(Error::new(crate::Code::Denied, "Only the owner can use this.")
                    .recovery("Ask the owner if you need it."));
            }
            let r: Receipt = c.write(|tx| {
                let now = external::get(tx, &i.id)?;
                here(&c, now.workspace_id.as_deref(), "receipt", &i.id)?;
                // Only the connector may reconcile actions which require provider proof.
                if now.key.starts_with("verified:") {
                    return Err(Error::conflict("Only the connected service can confirm this receipt."));
                }
                if i.attempt.is_some_and(|read| read != now.attempts) {
                    return Err(crate::shown::changed_since(&[], None));
                }
                external::settle(tx, &i.id, i.happened, i.note.as_deref())
            })?;
            Ok(r)
        },
    );

    o.add(Op::read("jobs.list", "List background work"), |c: Ctx, _: Empty| async move {
        let ws = limited_to(&c)?;
        c.read(|db| job::list(db, ws.as_deref(), 200))
    });
    o.add(Op::read("jobs.get", "Look at one piece of background work"), |c: Ctx, i: ById| async move {
        let j: Job = c.read(|db| job::get(db, &i.id))?;
        here(&c, j.workspace_id.as_deref(), "job", &i.id)?;
        Ok(j)
    });
    o.add(Op::write("jobs.cancel", "Stop background work"), |c: Ctx, i: ById| async move {
        own_work(&c, &c.read(|db| job::get(db, &i.id))?)?;
        let s: JobState = c.write(|tx| tx.cancel_job(&i.id, "asked to stop"))?;
        Ok(s)
    });
    o.add(Op::write("jobs.retry", "Try background work again"), |c: Ctx, i: ById| async move {
        own_work(&c, &c.read(|db| job::get(db, &i.id))?)?;
        let s: JobState = c.write(|tx| tx.retry_job(&i.id))?;
        Ok(s)
    });

    o.add(Op::read("people.me", "What this device may do").ui_only(), |c: Ctx, _: Empty| async move {
        let role = if let Actor::Person { role, .. } = c.actor { role } else { Role::Owner };
        let workspaces = match c.k.theirs(&c.actor, None)? {
            crate::people::Theirs::Every => None,
            crate::people::Theirs::These(w) => Some(w.into_iter().collect::<Vec<_>>()),
        };
        // What is refused for having no workspace is left out for someone limited to some.
        let refused = |o: &crate::op::Operation| {
            workspaces.is_some()
                && matches!(crate::people::decided(&o.spec.name), Some((crate::people::Without::Refused, _)))
        };
        let agents = c.k.agent_scope(&c.actor, c.workspace_opt().as_deref())?.map(|s| s.0);
        let closed = |o: &crate::op::Operation| {
            agents.is_some() && crate::people::agents::with_chosen(&o.spec.name).is_none()
        };
        let may = (role != Role::Owner).then(|| {
            c.k.ops()
                .iter()
                .filter(|o| {
                    (role.may_call(o) || c.delegated_team_access(o, o.spec.effect))
                        && !refused(o)
                        && !closed(o)
                })
                .map(|o| o.spec.name.clone())
                .collect()
        });
        let device_id = match &c.actor {
            Actor::Person { device_id, .. } => Some(device_id.clone()),
            _ => None,
        };
        Ok(Me { host_owner: c.is_host_owner(), role, device_id, may, workspaces, agents })
    });
    o.add(Op::read("activity.list", "Recent activity").describe("What happened in this workspace, newest first. Filter by topic or by one record's id."), |c: Ctx, i: ActivityQuery| async move {
        let ws = limited_to(&c)?;
        c.read(|db| {
            let topics = serde_json::to_string(&i.topics)?;
            let mut q = db.prepare_cached(
                "SELECT * FROM events WHERE (?1 IS NULL OR workspace_id=?1) AND (?2 IS NULL OR seq<?2) AND (json_array_length(?3)=0 OR topic IN (SELECT value FROM json_each(?3))) AND (?4 IS NULL OR entity_id=?4)
                 AND topic<>'chat_follow_ups' AND (?6 OR topic NOT GLOB 'browser_*') ORDER BY seq DESC LIMIT ?5",
            )?;
            let owner = matches!(c.actor, Actor::Owner | Actor::System { .. });
            let rows = q.query_map(params![ws, i.before, topics, i.entity_id, i.limit.min(500), owner], Event::from_row)?;
            let mut events = rows.collect::<rusqlite::Result<Vec<Event>>>()?;
            if !owner {
                for e in &mut events {
                    if actions::has_note(e) {
                        actions::redact(db, e)?;
                    }
                }
            }
            Ok(events)
        })
    });
    o.add(Op::read("activity.states", "State history of one record"), |c: Ctx, i: ById| async move {
        let only = if bound(&c) { Some(c.workspace()?.to_string()) } else { None };
        c.read(|db| {
            let owner = matches!(c.actor, Actor::Owner | Actor::System { .. });
            let mut q = db.prepare_cached(
                "SELECT * FROM transitions WHERE entity_id=?1 AND (?2 IS NULL OR workspace_id=?2)
              AND machine<>'chat_follow_up' AND (?3 OR machine NOT GLOB 'browser_*') ORDER BY id",
            )?;
            let rows = q.query_map(params![i.id, only, owner], |r| {
                Ok(Transition {
                    machine: r.get("machine")?,
                    entity_id: r.get("entity_id")?,
                    from: r.get("from_state")?,
                    event: r.get("event")?,
                    to: r.get("to_state")?,
                    reason: r.get("reason")?,
                    actor: r.get("actor")?,
                    at: r.get("at")?,
                })
            })?;
            let mut history = rows.collect::<rusqlite::Result<Vec<_>>>()?;
            if !owner {
                for change in &mut history {
                    if change.reason.is_some()
                        && actions::private_note(db, &change.machine, &change.entity_id)?
                    {
                        change.reason = None;
                    }
                }
            }
            Ok(history)
        })
    });
    o.add(Op::read("system.machines", "List state machines").ui_only(), |c: Ctx, _: Empty| async move {
        let m: Vec<MachineInfo> = c.k.machines();
        Ok(m)
    });

    o.add(
        Op::read("system.operations", "List every operation")
            .describe("What this engine can do, for clients that may be newer or older than it.")
            .ui_only(),
        |c: Ctx, _: Empty| async move {
            Ok(c.k
                .ops()
                .iter()
                .map(|o| OperationInfo {
                    name: o.spec.name.clone(),
                    title: o.spec.title.clone(),
                    description: o.spec.description.clone(),
                    effect: o.spec.effect,
                    input_schema: o.spec.input_schema.clone(),
                })
                .collect::<Vec<_>>())
        },
    );
    o.add(Op::read("tools.search", "Find a tool").describe("Search everything you can do here by describing it in a few words. Returns names, descriptions and input schemas. Call a result directly by name, or with tools.call if it is not in your tool list."), |c: Ctx, i: ToolSearch| async move {
        let tools = c.k.tools(&c).await?;
        Ok(rank_tools(tools, &i.query, i.limit.clamp(1, 40) as usize).into_iter()
            .map(|t| ToolHit { name: t.name, title: t.title, description: t.description, effect: t.effect, input_schema: t.input_schema })
            .collect::<Vec<_>>())
    });
    o.add(
        Op::read("tools.call", "Use a tool by name")
            .describe(
                "Run any tool found with tools.search. The same permissions apply as calling it directly.",
            )
            .shows_or(show_tool_call)
            .timeout(3600),
        |c: Ctx, i: ToolCall| async move {
            if i.name == "tools.call" {
                return Err(Error::invalid("Name the tool you want to run."));
            }
            Box::pin(c.call(&i.name, i.input)).await
        },
    );

    o.add(Op::read("settings.get", "Read a setting").ui_only(), |c: Ctx, i: SettingKey| async move {
        if i.key == provisioning::KEY {
            provisioning::require_operator(&c)?;
        }
        if i.key == crate::agent_limit::KEY
            || i.key == CHAT_DELIVERY
            || i.key == COMMIT_ATTRIBUTION
            || i.key == AGENT_STARTED_CHATS
            || i.key == OPENING_PLANS
            || i.key == SERVER_GUIDANCE
            || i.key.starts_with(crate::check_in::SIGN_IN_EXPIRY_PREFIX)
            || i.key == crate::review::BUDGET_KEY
            || i.key == crate::mark::browser_signins::GENERATION
            || i.key.starts_with("account:")
            || (i.key.starts_with("chausar.follow-ups.") && !matches!(c.actor, Actor::Owner))
        {
            return Err(Error::not_found("setting", &i.key));
        }
        if i.key == crate::review::KEY && !matches!(c.actor, Actor::Owner) {
            return Err(Error::new(
                crate::Code::Denied,
                "Only the owner can access automatic review settings.",
            ));
        }
        if i.key.starts_with("experiments.") {
            return Err(Error::new(crate::Code::Denied, "Use experimental features in server settings."));
        }
        c.read(|db| Ok(setting(db, &i.key)?.unwrap_or(Value::Null)))
    });
    o.add(Op::write("settings.set", "Change a setting").ui_only(), |c: Ctx, i: Setting| async move {
        if i.key == provisioning::KEY {
            provisioning::require_operator(&c)?;
            provisioning::parse(i.value.clone())?;
        }
        if i.key == crate::agent_limit::KEY
            || i.key == CHAT_DELIVERY
            || i.key == COMMIT_ATTRIBUTION
            || i.key == AGENT_STARTED_CHATS
            || i.key == OPENING_PLANS
            || i.key == SERVER_GUIDANCE
            || i.key.starts_with(crate::check_in::SIGN_IN_EXPIRY_PREFIX)
            || i.key == crate::review::BUDGET_KEY
            || i.key == crate::mark::browser_signins::GENERATION
            || i.key.starts_with("account:")
            || i.key.starts_with("chausar.follow-ups.")
        {
            return Err(Error::not_found("setting", &i.key));
        }
        if i.key == crate::review::KEY {
            if !matches!(c.actor, Actor::Owner) {
                return Err(Error::new(
                    crate::Code::Denied,
                    "Only the owner can access automatic review settings.",
                ));
            }
            crate::review::validate(&i.value)?;
        }
        if i.key.starts_with("experiments.") {
            return Err(Error::new(crate::Code::Denied, "Use experimental features in server settings."));
        }
        c.write(|tx| set_setting(tx, &i.key, &i.value))?;
        Ok::<Done, Error>(DONE)
    });

    o.add(
        Op::read("system.health", "Check the engine")
            .describe("Version, database integrity, queue sizes and anything stuck."),
        |c: Ctx, _: Empty| async move {
            let database = c.k.db().check()?;
            let owner = matches!(c.actor, Actor::Owner);
            // Never take provider locks while holding a database read lock.
            let signing_in = owner
                && (c.k.ext::<crate::kernel::AiSignIn>().is_some_and(|f| (f.0)())
                    || c.k.ext::<crate::kernel::AppSignIn>().is_some_and(|f| (f.0)()));
            c.read(|db| {
                let count = |sql: &str| -> Result<i64> { Ok(db.query_row(sql, [], |r| r.get(0))?) };
                let mut q = db.prepare("SELECT state, count(*) FROM jobs GROUP BY state")?;
                Ok(Health {
                    version: crate::VERSION.into(),
                    database,
                    restart: if owner {
                        Some(RestartActivity {
                            signing_in,
                            sending: count("SELECT EXISTS(SELECT 1 FROM receipts WHERE state='sending')")?
                                != 0,
                        })
                    } else {
                        None
                    },
                    last_seq: count("SELECT coalesce(max(seq),0) FROM events")?,
                    jobs: q
                        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                        .collect::<rusqlite::Result<_>>()?,
                    uncertain_receipts: count("SELECT count(*) FROM receipts WHERE state='uncertain'")?,
                    pending_approvals: count("SELECT count(*) FROM approvals WHERE state='pending'")?,
                })
            })
        },
    );
    o.add(
        Op::write("system.backup", "Back up now")
            .describe("Save a consistent copy of the database (not the files) on this computer."),
        |c: Ctx, _: Empty| async move {
            let at = c.k.now();
            let path = c.k.home().dir("backups")?.join(format!("chausar-{at}.sqlite"));
            c.k.db().backup_to(&path)?;
            Ok(Backup {
                bytes: std::fs::metadata(&path)?.len(),
                path: path.to_string_lossy().into(),
                created_at: at,
            })
        },
    );
}
