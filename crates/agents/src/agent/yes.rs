//! What a person reads before an agent is added, changed or imported (docs/design/what-a-yes-covers.md,
//! safety review six, finding 56): what it may do and reach, its level, limits, budget, accounts and
//! its instructions whole. On a change, from what to what, and whatever widens what it may do first.
//! The settings come from the same functions that make the record (`profile_of`, `patched`).

use super::{Agent, AgentCreate, AgentUpdate, Notify, Profile, dirs, in_workspace, patched, profile_of};
use crate::types::Budget;
use chausar_kernel::shown::Shown;
use chausar_kernel::{Autonomy, Ctx, Result};
use serde_json::Value;
use std::collections::BTreeMap;

fn level(a: Autonomy) -> String {
    match a {
        Autonomy::Suggest => "Suggest: looks and recommends, changes nothing",
        Autonomy::Prepare => "Prepare: does the work inside Chausar, asks before anything leaves it",
        Autonomy::WithinLimits => "Within limits: also acts outside Chausar where a rule allows it",
        Autonomy::Autonomous => "Autonomous: asks only for spending, deleting and new permissions",
    }
    .into()
}
fn listed(all: &[String], none: &str) -> String {
    if all.is_empty() { none.into() } else { all.join(", ") }
}
fn budget(b: &Budget) -> String {
    let mut out = vec![];
    if let Some(t) = b.tokens {
        out.push(format!("{t} tokens"));
    }
    if let Some(c) = b.cost_micros {
        out.push(format!("US${:.2}", c as f64 / 1_000_000.0));
    }
    if let Some(s) = b.seconds {
        out.push(format!("{} minutes of work", s.div_ceil(60)));
    }
    if let Some(n) = b.tool_calls {
        out.push(format!("{n} tool calls including delegated work"));
    }
    if let Some(n) = b.turns {
        out.push(format!("{n} turns"));
    }
    if out.is_empty() { "No limit".into() } else { format!("At most {}", out.join(", ")) }
}
fn account(p: &Profile) -> String {
    let one = |provider: &Option<String>, model: &Option<String>| match (provider, model) {
        (Some(p), Some(m)) => format!("{p}, {m}"),
        (Some(p), None) => p.clone(),
        (None, Some(m)) => m.clone(),
        (None, None) => "the workspace's default".into(),
    };
    let mut s = one(&p.provider_id, &p.model);
    if let Some(e) = p.effort {
        s.push_str(&format!(
            ", effort {}",
            serde_json::to_value(e).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default()
        ));
    }
    for f in &p.fallbacks {
        s.push_str(&format!("; then {}", one(&f.provider_id, &f.model)));
    }
    s
}
fn folders(p: &Profile) -> String {
    let own =
        if p.dir.is_empty() { "Its own folder".to_string() } else { format!("Its own folder ({})", p.dir) };
    std::iter::once(own).chain(p.extra_dirs.iter().cloned()).collect::<Vec<_>>().join(", ")
}
fn notify(n: Notify) -> String {
    match n {
        Notify::Everything => "Everything it does",
        Notify::NeedsYou => "Only when it needs you",
        Notify::Nothing => "Nothing",
    }
    .into()
}
fn yes_no(b: bool, yes: &str, no: &str) -> String {
    if b { yes.into() } else { no.into() }
}
pub(super) fn backup_setting(wait_for_ai: bool) -> String {
    yes_no(wait_for_ai, "Off", "Use configured backups")
}
fn skills(p: &Profile, names: &BTreeMap<String, String>) -> String {
    if super::no_skills(&p.skills) {
        return "None".into();
    }
    let named: Vec<String> =
        p.skills.iter().map(|id| names.get(id).cloned().unwrap_or_else(|| id.clone())).collect();
    listed(&named, "All active skills except playbook skills")
}

/// Every setting, as a person reads it, with whether it would let the agent do more than `was`.
/// The labels are written out here, one by one, so they are Chausar's words in every language.
fn settings(p: &Profile, was: Option<&Profile>, names: &BTreeMap<String, String>) -> Vec<(Shown, bool)> {
    let more = |new: &[String], old: &[String]| {
        !old.is_empty() && (new.is_empty() || new.iter().any(|x| !old.contains(x)))
    };
    let looser =
        |new: Option<u64>, old: Option<u64>| old.is_some() && new.is_none_or(|n| n > old.unwrap_or(0));
    let w = was.cloned().unwrap_or_default();
    let opening = |p: &Profile| match p.own_plan() {
        Some(on) => yes_no(on, "Yes", "No"),
        None => "Server default".into(),
    };
    let scope = |profile: &Profile| match profile.management.mode {
        super::ManagementMode::Off => Shown::new("Note", "This agent cannot manage other agents."),
        super::ManagementMode::Chat => Shown::new(
            "Note",
            "This agent can manage other agents only in your direct chats on this computer, subject to its permissions.",
        ),
        super::ManagementMode::ChatAndCheckIns => Shown::new(
            "Note",
            "This agent can manage other agents in your direct chats on this computer and your recurring check-ins, subject to its permissions.",
        ),
    };
    let line = |mut s: Shown, before: String, widens: bool| {
        if was.is_some() {
            s.before = Some(before);
        }
        (s, widens)
    };
    vec![
        line(
            Shown::new("Level", level(p.autonomy)),
            level(w.autonomy),
            was.is_some() && p.autonomy > w.autonomy,
        ),
        line(
            Shown::new("May use", listed(&p.tools, "Everything its permissions allow")),
            listed(&w.tools, "Everything its permissions allow"),
            was.is_some() && more(&p.tools, &w.tools),
        ),
        line(scope(p), scope(&w).text, was.is_some() && p.management.mode > w.management.mode),
        line(
            Shown::new("Skills", skills(p, names)),
            skills(&w, names),
            was.is_some()
                && !super::no_skills(&p.skills)
                && (more(&p.skills, &w.skills) || (w.skills.is_empty() && !p.skills.is_empty())),
        ),
        line(
            Shown::new("Internet for its commands", yes_no(p.network, "Yes", "No")),
            yes_no(w.network, "Yes", "No"),
            was.is_some() && p.network && !w.network,
        ),
        line(
            dirs::shown(folders(p), &p.extra_dirs),
            folders(&w),
            was.is_some() && p.extra_dirs.iter().any(|d| !w.extra_dirs.contains(d)),
        ),
        line(
            Shown::new("Browser profile", p.browser_profile.clone().unwrap_or_else(|| "None".into())),
            w.browser_profile.clone().unwrap_or_else(|| "None".into()),
            was.is_some() && p.browser_profile.is_some() && p.browser_profile != w.browser_profile,
        ),
        line(
            Shown::new("AI account", account(p)),
            account(&w),
            was.is_some()
                && std::iter::once(&p.provider_id)
                    .chain(p.fallbacks.iter().map(|f| &f.provider_id))
                    .flatten()
                    .any(|x| {
                        w.provider_id.as_ref() != Some(x)
                            && !w.fallbacks.iter().any(|f| f.provider_id.as_ref() == Some(x))
                    }),
        ),
        line(
            Shown::new("Automatic AI backups", backup_setting(p.wait_for_ai)),
            backup_setting(w.wait_for_ai),
            was.is_some() && w.wait_for_ai && !p.wait_for_ai,
        ),
        line(
            Shown::new("Budget for each piece of work", budget(&p.budget)),
            budget(&w.budget),
            was.is_some()
                && (looser(p.budget.tokens, w.budget.tokens)
                    || looser(p.budget.cost_micros, w.budget.cost_micros)
                    || looser(p.budget.seconds, w.budget.seconds)
                    || looser(p.budget.tool_calls.map(u64::from), w.budget.tool_calls.map(u64::from))
                    || looser(p.budget.turns.map(u64::from), w.budget.turns.map(u64::from))),
        ),
        line(
            Shown::new(
                "Before long work",
                yes_no(p.plan_first, "Shows its plan and waits for your yes", "No plan approval required"),
            ),
            yes_no(w.plan_first, "Shows its plan and waits for your yes", "No plan approval required"),
            was.is_some() && w.plan_first && !p.plan_first,
        ),
        line(Shown::new("Ask for a short opening plan", opening(p)), opening(&w), false),
        line(
            Shown::new("Check replies before marking work finished", yes_no(p.finish_check, "Yes", "No")),
            yes_no(w.finish_check, "Yes", "No"),
            false,
        ),
        line(Shown::new("Tells you about", notify(p.notify)), notify(w.notify), false),
        line(
            Shown::new("New messages", yes_no(p.steer, "Join the work in progress", "Wait their turn")),
            yes_no(w.steer, "Join the work in progress", "Wait their turn"),
            false,
        ),
        line(
            Shown::new("Reply colour", p.chat_color.clone().unwrap_or_default()),
            w.chat_color.clone().unwrap_or_default(),
            false,
        ),
        line(Shown::new("Role", p.role.clone()), w.role.clone(), false),
        line(Shown::new("Description", p.description.clone()), w.description.clone(), false),
        line(Shown::new("Personality", p.personality.clone()), w.personality.clone(), false),
        line(Shown::new("Instructions", p.instructions.clone()), w.instructions.clone(), false),
    ]
}

fn skill_names(c: &Ctx) -> BTreeMap<String, String> {
    let Ok(ws) = c.workspace().map(str::to_string) else { return BTreeMap::new() };
    c.read(|db| {
        let mut q = db.prepare("SELECT id, name FROM skills WHERE workspace_id=?")?;
        let all = q.query_map([&ws], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        Ok(all.collect::<rusqlite::Result<BTreeMap<_, _>>>()?)
    })
    .unwrap_or_default()
}

/// A new agent: everything it will be told and may do, as it will be kept.
pub(crate) fn new_agent(i: &AgentCreate, names: &BTreeMap<String, String>) -> Vec<Shown> {
    let mut out = vec![Shown::new("Agent", i.name.trim())];
    let p = profile_of(i);
    out.extend(settings(&p, None, names).into_iter().map(|(s, _)| s).filter(|s| !s.text.is_empty()));
    out
}

/// `agents.create`.
pub(crate) async fn create(c: Ctx, v: Value) -> Result<Vec<Shown>> {
    super::management::review(&c, "agents.create")?;
    let mut i: AgentCreate = chausar_kernel::op::parse(v)?;
    c.read(|db| dirs::resolve(db, &mut i.extra_dirs))?;
    Ok(new_agent(&i, &skill_names(&c)))
}

/// A change, from what to what: what lets it do more comes first, then the rest that changes.
pub(crate) fn change(old: &Agent, i: &AgentUpdate, names: &BTreeMap<String, String>) -> Vec<Shown> {
    let (name, _, p) = patched(old, i);
    let mut out = vec![if name == old.name {
        Shown::new("Agent", &old.name)
    } else {
        Shown::change("Agent", &old.name, &name)
    }];
    let all: Vec<(Shown, bool)> = settings(&p, Some(&old.profile), names)
        .into_iter()
        .filter(|(s, _)| {
            s.before.as_deref() != Some(s.text.as_str()) || (s.digest.is_some() && i.extra_dirs.is_some())
        })
        .collect();
    let wider: Vec<String> = all.iter().filter(|(_, w)| *w).map(|(s, _)| s.label.clone()).collect();
    if !wider.is_empty() {
        out.push(Shown::new("It may do more than now", wider.join(", ")));
    }
    let (first, rest): (Vec<_>, Vec<_>) = all.into_iter().partition(|(_, w)| *w);
    out.extend(first.into_iter().chain(rest).map(|(s, _)| s));
    if out.len() == 1 {
        out.push(Shown::new("Change", "Only how it looks in the list"));
    }
    out
}

/// `agents.update`.
pub(crate) async fn update(c: Ctx, v: Value) -> Result<Vec<Shown>> {
    super::management::check_update(&c, &v, true)?;
    let mut i: AgentUpdate = chausar_kernel::op::parse(v)?;
    let ws = c.workspace()?.to_string();
    let old = c.read(|db| {
        let old = in_workspace(db, &ws, &i.id)?;
        if let Some(dirs) = &mut i.extra_dirs {
            dirs::resolve(db, dirs)?;
        }
        Ok(old)
    })?;
    Ok(change(&old, &i, &skill_names(&c)))
}

/// `agents.import`: each agent as it will be kept, after what is changed to keep the import safe,
/// and the skills it brings, which wait for the owner to accept them.
pub(crate) async fn import(c: Ctx, v: Value) -> Result<Vec<Shown>> {
    super::management::review(&c, "agents.import")?;
    let i: crate::bundle::AgentsImport = chausar_kernel::op::parse(v)?;
    let mut out = vec![];
    for b in &i.bundle.agents {
        let (a, notes) = crate::bundle::imported(b.agent.clone());
        let names: BTreeMap<String, String> = BTreeMap::new();
        let mut lines = new_agent(&AgentCreate { skills: vec![], ..a }, &names);
        if let Some(s) = lines.iter_mut().find(|s| s.label == "Skills") {
            s.text = if super::no_skills(&b.skills) {
                "None".into()
            } else {
                listed(&b.skills, "All active skills except playbook skills")
            };
        }
        out.extend(lines);
        for n in notes {
            out.push(Shown::new("Changed to keep it safe", n));
        }
    }
    for s in &i.bundle.skills {
        out.push(Shown::new(
            "Skill, waiting for you to accept it",
            format!("{}: {}\n\n{}", s.name, s.description, s.body),
        ));
    }
    Ok(out)
}

/// `agents.resume`: the agent as it will work again, with every setting, and the work that has
/// been waiting for it, which starts at once.
pub(crate) async fn resume(c: Ctx, v: Value) -> Result<Vec<Shown>> {
    super::management::review(&c, "agents.resume")?;
    let id = v.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
    let ws = c.workspace()?.to_string();
    let a = c.read(|db| in_workspace(db, &ws, &id))?;
    if a.state != super::AgentState::Paused {
        return Err(chausar_kernel::Error::new(
            chausar_kernel::Code::NotAllowedNow,
            "This agent is not paused, so there is nothing to resume.",
        ));
    }
    // The same conversations `run::resume_agent` sets going, by name.
    let waiting: Vec<String> = c.read(|db| {
        let mut q = db.prepare(
            "SELECT c.id,c.title FROM conversations c WHERE c.id IN (
               SELECT conversation_id FROM runs WHERE agent_id=?1 AND state='queued'
               UNION SELECT q.conversation_id FROM queued_messages q JOIN conversations room ON room.id=q.conversation_id JOIN conversation_agents x ON x.conversation_id=coalesce(room.channel_id,room.id) WHERE x.agent_id=?1 AND q.state='waiting')
             ORDER BY c.title, c.id",
        )?;
        let mut waiting = Vec::new();
        let mut rows = q.query([&id])?;
        while let Some(row) = rows.next()? {
            let chat: String = row.get(0)?;
            if c.k.reader_can_see(db, &c.actor, &chat)? {
                waiting.push(row.get(1)?);
            }
        }
        Ok(waiting)
    })?;
    let mut out = vec![Shown::new("Agent", &a.name)];
    out.extend(
        settings(&a.profile, None, &skill_names(&c))
            .into_iter()
            .map(|(s, _)| s)
            .filter(|s| !s.text.is_empty()),
    );
    out.push(if waiting.is_empty() {
        Shown::new("Starts at once", "Nothing is waiting for it. It takes new work from now on.")
    } else {
        Shown::new(
            "Starts at once",
            format!("The work waiting in these conversations: {}", waiting.join("; ")),
        )
    });
    out.push(Shown::new(
        "After your yes",
        "It works again with the settings above. What it does still goes by its level and your rules.",
    ));
    Ok(out)
}
