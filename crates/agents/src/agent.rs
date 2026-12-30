//! Agents: who they are, what they may use, and whether they are working.

use crate::conversation::read_key;
use crate::types::*;
use chausar_kernel::base::workspace;
use chausar_kernel::{Autonomy, Ctx, Error, Ms, NewEvent, Result, Tx, enum_col, json_col, new_id};
use chausar_providers::Choice;
use chausar_providers::runtime::Effort;
use rusqlite::{Connection, OptionalExtension, Row, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::{Component, Path, PathBuf};

pub(crate) mod commit_attribution;
mod defaults;
pub(crate) mod dirs;
pub(crate) mod first_task;
pub(crate) mod guidance;
mod instruction_history;
pub(crate) mod management;
pub use management::{AgentManagement, ManagementMode};
pub(crate) mod opening;
mod ops;
pub(crate) mod portrait;
pub(crate) mod profile_proposal;
mod removal;
pub(crate) mod required_ai;
pub(crate) mod script_access;
pub(crate) mod server_guidance;
pub(crate) mod workspace_rules;
pub(crate) mod yes;
pub(crate) use ops::register;
pub use ops::{AgentCreate, AgentDuplicate, AgentUpdate, AgentsArrange, AgentsList};

chausar_kernel::machine! {
    /// Whether an agent takes work.
    AgentMachine: "agent" on "agents";
    states AgentState {
        Active = "active" ("Ready to work."),
        Paused = "paused" ("Paused. New work waits until you resume it."),
        Archived = "archived" ("Put away. Its history is kept."),
    }
    events AgentEvent { Pause = "pause", Resume = "resume", Archive = "archive", Restore = "restore" }
    Active: Pause => Paused, Archive => Archived;
    Paused: Resume => Active, Archive => Archived;
    Archived: Restore => Active;
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Avatar {
    /// Icon name from Chausar's set.
    #[serde(default)]
    pub icon: Option<String>,
    /// `#rrggbb`.
    #[serde(default)]
    pub color: Option<String>,
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Notify {
    Everything,
    #[default]
    NeedsYou,
    Nothing,
}

/// Skill IDs are generated with the prefix skl. A reserved singleton is safe
/// even in an older engine: it matches no ID and never enables implicit access.
/// Existing profiles need no migration. Never persist a cleared list to mean off.
pub(crate) const NO_SKILLS: &str = "@none";
pub(crate) fn no_skills(ids: &[String]) -> bool {
    matches!(ids, [only] if only == NO_SKILLS)
}

/// Everything about an agent that is a setting rather than a state.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Profile {
    /// Job title, such as "Sales assistant".
    pub role: String,
    /// One line for lists and for teammates deciding whom to ask.
    pub description: String,
    /// Standing instructions from the owner.
    pub instructions: String,
    /// How it talks.
    pub personality: String,
    pub avatar: Avatar,
    /// Optional reply tint. Separate from the avatar, so older clients changing
    /// the agent icon and colour never accidentally reset it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chat_color: Option<String>,
    pub provider_id: Option<String>,
    pub model: Option<String>,
    pub effort: Option<Effort>,
    /// Tried in order when the first choice is out of quota, signed out or down.
    pub fallbacks: Vec<Choice>,
    /// Keep the assigned AI when it cannot reply. This also disables installation-wide backups.
    #[serde(default)]
    pub wait_for_ai: bool,
    pub autonomy: Autonomy,
    /// Operations it may use, such as `objects.query` or `inbox.*`. Empty means everything its
    /// permissions allow.
    pub tools: Vec<String>,
    /// Which owner requests can use the existing agent management tools.
    pub management: AgentManagement,
    /// Empty allows ordinary active skills. ["@none"] allows none. Otherwise
    /// only these IDs, including any explicitly assigned playbook skills.
    pub skills: Vec<String>,
    /// Let commands it runs in its own folder use the internet.
    pub network: bool,
    /// More folders on this computer it may read and write.
    pub extra_dirs: Vec<String>,
    pub browser_profile: Option<String>,
    /// Default limits for each piece of work.
    pub budget: Budget,
    pub notify: Notify,
    /// Require the owner to approve the plan before making changes.
    pub plan_first: bool,
    /// New messages join the work in progress instead of waiting their turn.
    pub steer: bool,
    /// Its folder, relative to the workspace's files.
    pub dir: String,
    /// Ask the AI to show a short plan at the start of longer work. Does not grant permission.
    #[serde(default)]
    pub brief_plan: bool,
    /// Explicitly opted out of the server's opening plans.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub brief_plan_off: bool,
    /// Flag possible gaps after a tool reply. AI checks also need background review consent. No retries.
    #[serde(default)]
    pub finish_check: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Activity {
    Idle,
    Working,
    /// Something is in progress but it needs an answer, a sign-in or a teammate first.
    Waiting,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Agent {
    pub id: String,
    pub workspace_id: String,
    pub name: String,
    #[serde(flatten)]
    pub profile: Profile,
    /// The owner's choice waiting for work already in progress to finish.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_ai: Option<Choice>,
    /// The AI the owner chose for every agent here. It is used instead of this agent's own choice,
    /// a chat's or a routine's, and nothing backs it up.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub required_ai: Option<Choice>,
    /// The effective backup while the primary is out of quota. Shown to the owner.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fallback_ai: Option<Choice>,
    /// Owner review from agents.get. Changes to chat activity do not invalidate it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copy_revision: Option<String>,
    /// Personal override for the current reader, only on agents.list.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reader_notify: Option<Notify>,
    /// Only an opaque revision. Pixels are never part of a profile or model tool.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub portrait: Option<String>,
    pub folder: Option<String>,
    /// The built-in lead agent called Chausar.
    pub lead: bool,
    pub pinned: bool,
    pub hidden: bool,
    pub position: i64,
    pub state: AgentState,
    pub origin: String,
    pub activity: Activity,
    /// The run it is busy with, if any.
    pub run_id: Option<String>,
    /// Work still waiting, even when a different run has the floor. From agents.list.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub waiting: Vec<chausar_kernel::kernel::AgentWait>,
    /// Eligible shared channel work awaiting a turn, from agents.list.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub queued_channel_work: Option<u32>,
    /// Messages from it that the current reader has not read.
    pub unread: u32,
    pub created_at: Ms,
    pub updated_at: Ms,
}

// Agent cards and model discovery are shared. Private replies show their activity in the chat.
const SELECT: &str = "WITH RECURSIVE model_chats(id) AS (
    SELECT id FROM conversations WHERE origin GLOB 'model-client:*'
    UNION SELECT p.value FROM conversations c, json_each(json_array(c.parent_id,c.channel_id)) p
      WHERE p.value IS NOT NULL AND EXISTS(SELECT 1 FROM events e WHERE e.entity_id=p.value
        AND e.topic='conversations' AND e.kind='deleted' AND e.data->>'$.model_client'=1)
    UNION SELECT c.id FROM conversations c JOIN model_chats m ON c.parent_id=m.id OR c.channel_id=m.id
  ), shared_runs AS NOT MATERIALIZED (
    SELECT id,workspace_id,agent_id,state,updated_at FROM runs
    WHERE state IN ('queued','working','checking','waiting','blocked') AND conversation_id NOT IN model_chats
  )
  SELECT a.*, coalesce((SELECT choice FROM agent_next_ai WHERE agent_id=a.id),'null') AS next_ai,
  (SELECT settings->'$.required_ai' FROM workspaces WHERE id=a.workspace_id) AS required_ai,
  (SELECT revision FROM agent_portraits WHERE agent_id=a.id) AS portrait,
  (SELECT id FROM shared_runs r WHERE r.workspace_id=a.workspace_id AND r.agent_id=a.id ORDER BY r.state IN ('working','checking') DESC, r.updated_at DESC, r.id DESC LIMIT 1) AS run_id,
  (SELECT state FROM shared_runs r WHERE r.workspace_id=a.workspace_id AND r.agent_id=a.id ORDER BY r.state IN ('working','checking') DESC, r.updated_at DESC, r.id DESC LIMIT 1) AS run_state,
  (SELECT count(*) FROM messages m JOIN conversations c ON c.id=m.conversation_id
    LEFT JOIN conversation_reads person ON person.conversation_id=c.id AND person.device_id=?1
    WHERE m.agent_id=a.id AND m.seq>CASE WHEN ?1 IS NULL THEN c.read_upto ELSE coalesce(person.read_upto,0) END AND c.state<>'archived'
      AND c.id NOT IN model_chats
      AND (c.kind<>'work' OR (c.routine_run_id IS NOT NULL AND
        CASE WHEN ?1 IS NULL THEN c.owner_visited_at ELSE person.visited_at END IS NOT NULL))) AS unread FROM agents a";

fn load(r: &Row) -> rusqlite::Result<Agent> {
    let run_state: Option<String> = r.get("run_state")?;
    Ok(Agent {
        id: r.get("id")?,
        workspace_id: r.get("workspace_id")?,
        name: r.get("name")?,
        profile: json_col(r, "profile")?,
        next_ai: json_col(r, "next_ai")?,
        required_ai: required_ai::parse(r.get::<_, Option<String>>("required_ai")?.as_deref()),
        fallback_ai: None,
        copy_revision: None,
        reader_notify: None,
        portrait: r.get("portrait")?,
        folder: r.get("folder")?,
        lead: r.get("lead")?,
        pinned: r.get("pinned")?,
        hidden: r.get("hidden")?,
        position: r.get("position")?,
        state: enum_col(r, "state")?,
        origin: r.get("origin")?,
        activity: match run_state.as_deref() {
            None => Activity::Idle,
            Some("queued" | "waiting" | "blocked") => Activity::Waiting,
            Some(_) => Activity::Working,
        },
        run_id: r.get("run_id")?,
        waiting: vec![],
        queued_channel_work: None,
        unread: r.get("unread")?,
        created_at: r.get("created_at")?,
        updated_at: r.get("updated_at")?,
    })
}
pub fn get(c: &Connection, id: &str) -> Result<Agent> {
    get_for(c, id, None)
}
fn get_for(c: &Connection, id: &str, device: Option<&str>) -> Result<Agent> {
    c.query_row(&format!("{SELECT} WHERE a.id=?2"), params![device, id], load)
        .optional()?
        .ok_or_else(|| Error::not_found("agent", id))
}
pub fn in_workspace(c: &Connection, ws: &str, id: &str) -> Result<Agent> {
    in_workspace_for(c, ws, id, None)
}
fn in_workspace_for(c: &Connection, ws: &str, id: &str, device: Option<&str>) -> Result<Agent> {
    let a = get_for(c, id, device)?;
    if a.workspace_id == ws { Ok(a) } else { Err(Error::not_found("agent", id)) }
}
pub fn list(c: &Connection, ws: &str, include_archived: bool) -> Result<Vec<Agent>> {
    list_for(c, ws, include_archived, None)
}
fn list_for(c: &Connection, ws: &str, include_archived: bool, device: Option<&str>) -> Result<Vec<Agent>> {
    let mut q = c.prepare_cached(&format!(
        "{SELECT} WHERE a.workspace_id=?2 AND (?3 OR a.state<>'archived') ORDER BY a.lead DESC, a.pinned DESC, a.position, a.created_at"
    ))?;
    Ok(q.query_map(params![device, ws, include_archived], load)?.collect::<rusqlite::Result<_>>()?)
}
/// By id, or by name without regard to case. Models often use names.
pub fn find(c: &Connection, ws: &str, who: &str) -> Result<Agent> {
    let name = who.trim().trim_start_matches('@');
    let id: Option<String> = c
        .query_row(
            "SELECT id FROM agents WHERE workspace_id=?1 AND state<>'archived' AND (id=?2 OR lower(name)=lower(?2)) ORDER BY id=?2 DESC LIMIT 1",
            [ws, name],
            |r| r.get(0),
        )
        .optional()?;
    match id {
        Some(id) => get(c, &id),
        None => Err(Error::not_found("agent", who).recovery("See who is here with agents.list.")),
    }
}

/// Where a workspace's files live. Agents have `Agents/<name>/` in it.
pub fn files_root(home: &chausar_kernel::Home, ws: &str) -> Result<PathBuf> {
    Ok(home.dir("files")?.join(ws))
}
fn bad_agent_dir() -> Error {
    Error::new(chausar_kernel::Code::Denied, "The agent needs its own folder inside this workspace.")
        .recovery("Restore the original folder and remove any shortcuts in its place.")
}

fn agent_dir_parts(a: &Agent) -> Result<[&str; 4]> {
    let name = a.profile.dir.strip_prefix("Agents/").ok_or_else(bad_agent_dir)?;
    let parts = ["files", a.workspace_id.as_str(), "Agents", name];
    if parts.iter().any(|v| {
        v.contains(['/', '\\']) || !matches!(Path::new(v).components().next(), Some(Component::Normal(_)))
    }) {
        return Err(bad_agent_dir());
    }
    Ok(parts)
}

pub fn agent_dir(home: &chausar_kernel::Home, a: &Agent) -> Result<PathBuf> {
    let parts = agent_dir_parts(a)?;
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        chausar_providers::workspace_rules::managed_directory(home.root(), parts)
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        let root = home.root().canonicalize()?;
        let mut p = root.clone();
        for part in parts {
            p.push(part);
            match std::fs::create_dir(&p) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e.into()),
            }
            let meta = std::fs::symlink_metadata(&p)?;
            if !meta.is_dir() || meta.is_symlink() || !p.canonicalize()?.starts_with(&root) {
                return Err(bad_agent_dir());
            }
        }
        Ok(p)
    }
}
fn folder_name(tx: &Tx, ws: &str, name: &str) -> Result<String> {
    use chausar_files::paths::key_of;

    let clean: String =
        name.chars().map(|c| if c.is_alphanumeric() || " -_".contains(c) { c } else { ' ' }).collect();
    let clean = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    let base = if clean.is_empty() { "Agent".to_string() } else { clean };
    let mut q = tx.prepare_cached("SELECT json_extract(profile,'$.dir') FROM agents WHERE workspace_id=?")?;
    let mut used = q
        .query_map([ws], |r| Ok(key_of(&r.get::<_, String>(0)?)))?
        .collect::<rusqlite::Result<std::collections::HashSet<_>>>()?;
    // Removed profiles leave their files behind. Never give a new agent the old
    // working directory (including unindexed AGENTS.md and CLAUDE.md drafts).
    if let Some(home) = dirs::database_home(tx) {
        dirs::reserve_existing(&home, ws, |name| {
            used.insert(key_of(&format!("Agents/{name}")));
        })?;
    }
    let mut dir = format!("Agents/{base}");
    let mut n = 2;
    while used.contains(&key_of(&dir)) {
        dir = format!("Agents/{base} {n}");
        n += 1;
    }
    Ok(dir)
}
fn check(c: &Connection, ws: &str, name: &str, p: &mut Profile) -> Result<()> {
    if name.chars().count() > 60 {
        return Err(Error::invalid("Use a shorter name."));
    }
    for color in [&p.avatar.color, &p.chat_color].into_iter().flatten() {
        let hex =
            color.strip_prefix('#').is_some_and(|h| h.len() == 6 && h.chars().all(|c| c.is_ascii_hexdigit()));
        if !hex {
            return Err(Error::invalid("Use a colour like #3366ff."));
        }
    }
    dirs::resolve(c, &mut p.extra_dirs)?;
    if no_skills(&p.skills) {
        return Ok(());
    }
    for s in &p.skills {
        if s == NO_SKILLS {
            return Err(Error::invalid("Choose either no skills or a list of skills."));
        }
        let known: bool =
            c.query_row("SELECT EXISTS(SELECT 1 FROM skills WHERE id=? AND workspace_id=?)", [s, ws], |r| {
                r.get(0)
            })?;
        if !known {
            return Err(Error::not_found("skill", s));
        }
    }
    Ok(())
}
fn name_free(c: &Connection, ws: &str, name: &str, but: &str) -> Result<()> {
    let taken: bool = c.query_row(
        "SELECT EXISTS(SELECT 1 FROM agents WHERE workspace_id=? AND lower(name)=lower(?) AND id<>? AND state<>'archived')",
        [ws, name, but],
        |r| r.get(0),
    )?;
    if taken {
        return Err(Error::conflict(format!("There is already an agent called {name}."))
            .recovery("Choose another name."));
    }
    Ok(())
}
/// `name`, or `name 2`, `name 3` and so on.
pub fn free_name(c: &Connection, ws: &str, name: &str) -> Result<String> {
    let mut n = 1;
    loop {
        let try_name = if n == 1 { name.to_string() } else { format!("{name} {n}") };
        if name_free(c, ws, &try_name, "").is_ok() {
            return Ok(try_name);
        }
        n += 1;
    }
}

/// The settings a new agent gets: the same for what the owner is shown and for what is kept.
pub(crate) fn profile_of(i: &AgentCreate) -> Profile {
    let text = |o: &Option<String>| o.clone().unwrap_or_default().trim().to_string();
    let some = |o: &Option<String>| o.as_ref().map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    Profile {
        role: text(&i.role),
        description: text(&i.description),
        instructions: text(&i.instructions),
        personality: text(&i.personality),
        avatar: i.avatar.clone().unwrap_or_default(),
        chat_color: some(&i.chat_color),
        provider_id: some(&i.provider_id),
        model: some(&i.model),
        effort: i.effort,
        fallbacks: i.fallbacks.clone(),
        wait_for_ai: i.wait_for_ai,
        autonomy: i.autonomy.unwrap_or_default(),
        tools: i.tools.clone(),
        management: AgentManagement::default(),
        skills: i.skills.clone(),
        network: i.network,
        extra_dirs: i.extra_dirs.clone(),
        browser_profile: some(&i.browser_profile),
        budget: i.budget.clone().unwrap_or_default(),
        notify: i.notify.unwrap_or_default(),
        plan_first: i.plan_first.unwrap_or(false),
        brief_plan: i.brief_plan.unwrap_or(false),
        brief_plan_off: i.brief_plan == Some(false),
        finish_check: i.finish_check,
        steer: i.steer.unwrap_or(true),
        dir: String::new(),
    }
}

/// An agent's settings after a change: the same for what the owner is shown and for what is kept.
pub(crate) fn patched(old: &Agent, i: &AgentUpdate) -> (String, Option<String>, Profile) {
    let (mut folder, mut p) = (old.folder.clone(), old.profile.clone());
    let name = i.name.as_deref().map_or_else(|| old.name.clone(), |n| n.trim().to_string());
    let text = |slot: &mut String, new: &Option<String>| {
        if let Some(v) = new {
            *slot = v.trim().to_string();
        }
    };
    text(&mut p.role, &i.role);
    text(&mut p.description, &i.description);
    text(&mut p.instructions, &i.instructions);
    text(&mut p.personality, &i.personality);
    patch(&mut folder, i.folder.clone());
    patch(&mut p.chat_color, i.chat_color.clone());
    patch(&mut p.provider_id, i.provider_id.clone());
    patch(&mut p.model, i.model.clone());
    patch(&mut p.browser_profile, i.browser_profile.clone());
    p.avatar = i.avatar.clone().unwrap_or(p.avatar);
    p.effort = i.effort.or(p.effort);
    if let Some(ai) = &i.ai {
        set_ai(&mut p, ai);
    }
    p.fallbacks = i.fallbacks.clone().unwrap_or(p.fallbacks);
    p.wait_for_ai = i.wait_for_ai.unwrap_or(p.wait_for_ai);
    p.autonomy = i.autonomy.unwrap_or(p.autonomy);
    p.tools = i.tools.clone().unwrap_or(p.tools);
    if let Some(edit) = &i.management {
        p.management.mode = edit.mode;
    }
    p.skills = i.skills.clone().unwrap_or(p.skills);
    p.network = i.network.unwrap_or(p.network);
    p.extra_dirs = i.extra_dirs.clone().unwrap_or(p.extra_dirs);
    p.budget = i.budget.clone().unwrap_or(p.budget);
    p.notify = i.notify.unwrap_or(p.notify);
    p.plan_first = i.plan_first.unwrap_or(p.plan_first);
    if let Some(on) = i.brief_plan {
        p.brief_plan = on;
        p.brief_plan_off = !on;
    }
    p.finish_check = i.finish_check.unwrap_or(p.finish_check);
    p.steer = i.steer.unwrap_or(p.steer);
    (name, folder, p)
}

pub fn create(tx: &Tx, ws: &str, i: AgentCreate, lead: bool) -> Result<Agent> {
    workspace(tx, ws)?;
    let name = needed(&i.name, "Give the agent a name.")?;
    name_free(tx, ws, &name, "")?;
    let some = |o: Option<String>| o.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    let mut profile = Profile { dir: folder_name(tx, ws, &name)?, ..profile_of(&i) };
    check(tx, ws, &name, &mut profile)?;
    if !lead {
        chausar_kernel::agent_limit::admit_agent(tx)?;
    }
    let id = new_id("agt");
    let position: i64 =
        tx.query_row("SELECT coalesce(max(position),0)+1 FROM agents WHERE workspace_id=?", [ws], |r| {
            r.get(0)
        })?;
    tx.execute(
        "INSERT INTO agents(id,workspace_id,name,folder,lead,pinned,hidden,position,profile,state,origin,created_at,updated_at) VALUES(?1,?2,?3,?4,?5,0,0,?6,?7,'active',?8,?9,?9)",
        params![id, ws, name, some(i.folder), lead, position, serde_json::to_string(&profile)?, i.origin.unwrap_or_else(|| tx.actor().into()), tx.now],
    )?;
    tx.emit(NewEvent::new(ws, "agents", "created", &id, json!({"name": name})))?;
    get(tx, &id)
}

fn validated_patch(
    db: &Connection,
    ws: &str,
    old: &Agent,
    i: &AgentUpdate,
) -> Result<(String, Option<String>, Profile)> {
    if let Some(n) = &i.name {
        let name = needed(n, "Give the agent a name.")?;
        if old.lead && name != old.name {
            return Err(Error::invalid("Chausar keeps its name."));
        }
        name_free(db, ws, &name, &i.id)?;
    }
    let (name, folder, mut p) = patched(old, i);
    check(db, ws, &name, &mut p)?;
    // An edit to another field must never turn an old shortcut into a new grant.
    if i.extra_dirs.is_none() && p.extra_dirs != old.profile.extra_dirs {
        return Err(Error::conflict("This setting changed elsewhere. Check the latest text before saving."));
    }
    // Going back to the usual AI is always possible. Another choice would be saved and never used.
    let (own, next) = (ai_choice(&old.profile), ai_choice(&p));
    if old.required_ai.is_some() && next != own && (next.provider_id.is_some() || next.model.is_some()) {
        return Err(required_ai::refused());
    }
    Ok((name, folder, p))
}

fn update(tx: &Tx, ws: &str, i: AgentUpdate, device: Option<&str>) -> Result<Agent> {
    let old = in_workspace(tx, ws, &i.id)?;
    apply_update(tx, old, i, device, false)
}

fn apply_update(tx: &Tx, old: Agent, i: AgentUpdate, device: Option<&str>, restored: bool) -> Result<Agent> {
    let ws = old.workspace_id.as_str();
    let active_ai = ai_choice(&old.profile);
    if i.expected_ai.as_ref().is_some_and(|seen| seen != old.next_ai.as_ref().unwrap_or(&active_ai)) {
        return Err(Error::conflict("This setting changed elsewhere. Check the latest text before saving."));
    }
    for (seen, current) in [
        (i.expected_name.as_deref(), old.name.as_str()),
        (i.expected_role.as_deref(), old.profile.role.as_str()),
        (i.expected_description.as_deref(), old.profile.description.as_str()),
        (i.expected_instructions.as_deref(), old.profile.instructions.as_str()),
        (i.expected_personality.as_deref(), old.profile.personality.as_str()),
        (i.expected_folder.as_deref(), old.folder.as_deref().unwrap_or("")),
    ] {
        if seen.is_some_and(|text| text != current) {
            return Err(Error::conflict(
                "This setting changed elsewhere. Check the latest text before saving.",
            ));
        }
    }
    if i.chat_color.is_some()
        && i.expected_chat_color.as_deref() != Some(old.profile.chat_color.as_deref().unwrap_or(""))
    {
        return Err(Error::conflict("The reply colour changed. Open it again before saving."));
    }
    // A change to any of these settings can change which actions the owner is granting.
    if i.expected_autonomy.is_some_and(|seen| seen != old.profile.autonomy)
        || i.expected_network.is_some_and(|seen| seen != old.profile.network)
        || i.expected_extra_dirs.as_ref().is_some_and(|seen| seen != &old.profile.extra_dirs)
        || i.expected_tools.as_ref().is_some_and(|seen| seen != &old.profile.tools)
    {
        return Err(Error::conflict(
            "This setting changed elsewhere. Review the current permissions and try again.",
        ));
    }
    if i.expected_skills.as_ref().is_some_and(|expected| expected != &old.profile.skills) {
        return Err(Error::conflict("This agent’s skills changed. Check them and try again."));
    }
    if i.expected_budget.as_ref().is_some_and(|seen| seen != &old.profile.budget) {
        return Err(Error::conflict("This setting changed elsewhere. Check the latest text before saving."));
    }
    if let Some(edit) = &i.management
        && (old.state == AgentState::Archived || edit.revision != old.profile.management.revision)
    {
        return Err(Error::conflict("This setting changed elsewhere. Check the latest text before saving."));
    }
    let was_plan_first = old.profile.plan_first;
    let (name, folder, mut p) = validated_patch(tx, ws, &old, &i)?;
    if p.management.mode != old.profile.management.mode {
        p.management.revision = new_id("grant");
    }
    if p.instructions != old.profile.instructions {
        instruction_history::remember(tx, &old, restored)?;
    }
    if let Some(ai) = &i.ai {
        if ai != &active_ai && crate::run::model_route::busy(tx, &i.id)? {
            crate::run::model_route::schedule(tx, &i.id, ai)?;
            set_ai(&mut p, &active_ai);
        } else {
            crate::run::model_route::cancel(tx, &i.id)?;
        }
    } else if i.provider_id.is_some() || i.model.is_some() || i.effort.is_some() {
        crate::run::model_route::cancel(tx, &i.id)?;
    }
    tx.execute(
        "UPDATE agents SET name=?, folder=?, pinned=?, hidden=?, profile=?, updated_at=? WHERE id=?",
        params![
            name,
            folder,
            i.pinned.unwrap_or(old.pinned),
            i.hidden.unwrap_or(old.hidden),
            serde_json::to_string(&p)?,
            tx.now,
            i.id
        ],
    )?;
    if (p.provider_id.as_ref(), p.model.as_ref(), p.effort)
        != (old.profile.provider_id.as_ref(), old.profile.model.as_ref(), old.profile.effort)
    {
        crate::background_review::invalidate(tx, ws, Some(&i.id))?;
        crate::run::model_route::clear(tx, &i.id)?;
        if i.ai.is_some() {
            crate::run::model_route::detach_idle_sessions(tx, &i.id)?;
        }
    }
    if p.skills != old.profile.skills {
        crate::skill::folders::revoke(tx, &get(tx, &i.id)?)?;
    }
    if p.plan_first != was_plan_first {
        crate::plan::switched(tx, ws)?;
    }
    let mut changed = json!({"name": name});
    if p.finish_check != old.profile.finish_check {
        // Switching off and back on must not revive a pending review.
        changed["finish_check_changed"] = json!(true);
    }
    if p.tools != old.profile.tools {
        // A held review must see an intervening revocation even after the list is restored.
        changed["tools"] = json!(p.tools);
    }
    tx.emit(NewEvent::new(ws, "agents", "updated", &i.id, changed))?;
    get_for(tx, &i.id, device)
}

pub(crate) fn ai_choice(p: &Profile) -> Choice {
    Choice { provider_id: p.provider_id.clone(), model: p.model.clone(), effort: p.effort }
}

impl Agent {
    /// What its next work here runs on, given the choice made in the chat, if any.
    pub(crate) fn ai(&self, chat: Option<&Choice>) -> Choice {
        self.required_ai.as_ref().or(chat).cloned().unwrap_or_else(|| ai_choice(&self.profile))
    }
}

pub(crate) fn set_ai(p: &mut Profile, choice: &Choice) {
    p.provider_id.clone_from(&choice.provider_id);
    p.model.clone_from(&choice.model);
    p.effort = choice.effort;
}

/// The workspace's built-in lead agent, created the first time it is needed.
pub fn lead(tx: &Tx, ws: &str) -> Result<Agent> {
    lead_for(tx, ws, None)
}
fn lead_for(tx: &Tx, ws: &str, device: Option<&str>) -> Result<Agent> {
    if let Some(id) = lead_id(tx, ws)? {
        return get_for(tx, &id, device);
    }
    let a = create(
        tx,
        ws,
        AgentCreate {
            name: "Chausar".into(),
            role: Some("Lead".into()),
            description: Some("Runs things here. Takes any request, does it or hands it to the right teammate, and reports back.".into()),
            personality: Some(guidance::LEAD_STYLE.into()),
            avatar: Some(Avatar { icon: Some("chausar".into()), color: None }),
            origin: Some("chausar".into()),
            ..Default::default()
        },
        true,
    )?;
    tx.execute("UPDATE agents SET pinned=1 WHERE id=?", [&a.id])?;
    get(tx, &a.id)
}

pub(crate) fn lead_id(db: &Connection, ws: &str) -> Result<Option<String>> {
    Ok(db
        .query_row("SELECT id FROM agents WHERE workspace_id=? AND lead=1", [ws], |r| r.get(0))
        .optional()?)
}

/// What an actor may do without asking. Work passed between agents keeps the tightest level of
/// everyone in the chain, so nobody gains reach by delegating.
pub fn autonomy(c: &Connection, agent_id: &str, run_id: &str) -> Result<Autonomy> {
    let run: Option<(String, Autonomy)> = c
        .prepare_cached("SELECT workspace_id, autonomy FROM runs WHERE id=?")?
        .query_row([run_id], |r| Ok((r.get(0)?, enum_col(r, "autonomy")?)))
        .optional()?;
    let workspace = run.as_ref().map(|(ws, _)| ws.as_str());
    let raw: Option<String> = c
        .prepare_cached(
            "SELECT profile->>'$.autonomy' FROM agents WHERE id=?1 AND (?2 IS NULL OR workspace_id=?2)",
        )?
        .query_row(params![agent_id, workspace], |r| r.get::<_, Option<String>>(0))
        .optional()?
        .flatten();
    // An agent that no longer exists may look, and nothing more.
    let own = raw.and_then(|s| serde_json::from_value(Value::String(s)).ok()).unwrap_or(Autonomy::Suggest);
    let Some((ws, saved)) = run else { return Ok(own) };
    Ok(crate::access::run_contributors(c, &ws, run_id)?
        .iter()
        .fold(saved.min(own), |level, a| level.min(a.autonomy)))
}

fn advance(c: &Ctx, id: &str, e: AgentEvent) -> Result<Agent> {
    let ws = c.workspace()?.to_string();
    c.write(|tx| {
        let a = in_workspace(tx, &ws, id)?;
        if a.lead && e == AgentEvent::Archive {
            return Err(Error::invalid("Chausar stays. You can hide it instead."));
        }
        tx.advance::<AgentMachine>(id, e, None)?;
        match e {
            AgentEvent::Archive => {
                let runs =
                    crate::run::many(tx, &format!("agent_id=?1 AND state IN {}", crate::run::OPEN), [id])?;
                crate::run::flow::stop_all(
                    tx,
                    crate::run::for_reader(c, tx, runs)?,
                    "The agent was archived.",
                    false,
                )?;
            }
            AgentEvent::Resume | AgentEvent::Restore => crate::run::resume_agent(tx, id)?,
            AgentEvent::Pause => {}
        }
        get_for(tx, id, read_key(c, tx)?.as_deref())
    })
}
