//! What can be asked of agents, what the owner is shown when one is to be changed, and what an agent
//! may change by itself.

use super::management;
use super::{
    Agent, AgentEvent, AgentMachine, AgentState, Avatar, Notify, advance, create, dirs, free_name, get,
    in_workspace, in_workspace_for, lead_for, list_for, read_key, update,
};
use crate::plan::free::Bar;
use crate::types::*;
use chausar_kernel::kernel::{BrowserProfileGrant, CheckInCopy, CopyBrowserProfile, CopyCheckIns};
use chausar_kernel::{Actor, Autonomy, ById, Ctx, Effect, Empty, Error, Facts, NewEvent, Op, Setup};
use chausar_providers::runtime::Effort;
use chausar_providers::{Choice, ProviderHub};
use rusqlite::params;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

/// A new agent. Only the name is needed; the rest has sensible defaults.
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct AgentCreate {
    pub name: String,
    pub role: Option<String>,
    pub description: Option<String>,
    pub instructions: Option<String>,
    pub personality: Option<String>,
    pub avatar: Option<Avatar>,
    /// Optional #rrggbb for this agent's replies. Empty restores the default.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chat_color: Option<String>,
    pub folder: Option<String>,
    pub provider_id: Option<String>,
    pub model: Option<String>,
    pub effort: Option<Effort>,
    pub fallbacks: Vec<Choice>,
    /// Keep the assigned AI when it cannot reply. This also disables installation-wide backups.
    #[serde(default)]
    pub wait_for_ai: bool,
    pub autonomy: Option<Autonomy>,
    pub tools: Vec<String>,
    /// Empty for ordinary active skills, ["@none"] for none, or a list of allowed skill IDs.
    pub skills: Vec<String>,
    pub network: bool,
    pub extra_dirs: Vec<String>,
    pub browser_profile: Option<String>,
    pub budget: Option<Budget>,
    pub notify: Option<Notify>,
    /// An explicit choice takes precedence over the owner’s workspace default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan_first: Option<bool>,
    pub steer: Option<bool>,
    pub origin: Option<String>,
    /// Ask for a brief opening plan in longer work. The stricter plan_first still takes priority.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brief_plan: Option<bool>,
    /// Flag possible gaps after a tool reply. AI checks also need background review consent. No retries.
    #[serde(default)]
    pub finish_check: bool,
}
/// Leave a field out to keep it. An empty text clears it.
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct AgentUpdate {
    pub id: String,
    pub name: Option<String>,
    pub role: Option<String>,
    pub description: Option<String>,
    pub instructions: Option<String>,
    pub personality: Option<String>,
    pub avatar: Option<Avatar>,
    /// Optional #rrggbb for this agent's replies. Empty restores the default.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chat_color: Option<String>,
    pub folder: Option<String>,
    pub provider_id: Option<String>,
    pub model: Option<String>,
    pub effort: Option<Effort>,
    pub fallbacks: Option<Vec<Choice>>,
    /// Replace the agent's complete AI choice, including its optional thinking level.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ai: Option<Choice>,
    /// The agent choice seen when opening the picker.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expected_ai: Option<Choice>,
    pub wait_for_ai: Option<bool>,
    pub autonomy: Option<Autonomy>,
    pub tools: Option<Vec<String>>,
    /// The level and tool list shown when the owner reviewed an access change.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expected_autonomy: Option<Autonomy>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expected_tools: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expected_network: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expected_extra_dirs: Option<Vec<String>>,
    /// Host owner only. Include the revision received with the agent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub management: Option<super::AgentManagement>,
    /// Empty for ordinary active skills, ["@none"] for none, or a list of allowed skill IDs.
    pub skills: Option<Vec<String>>,
    pub network: Option<bool>,
    pub extra_dirs: Option<Vec<String>>,
    pub browser_profile: Option<String>,
    pub budget: Option<Budget>,
    pub notify: Option<Notify>,
    /// The notification level the owner saw. Compared only when saving a level.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expected_notify: Option<Notify>,
    pub plan_first: Option<bool>,
    pub steer: Option<bool>,
    pub pinned: Option<bool>,
    pub hidden: Option<bool>,
    /// Reject a stale edit if the saved selection no longer matches what the owner saw.
    pub expected_skills: Option<Vec<String>>,
    /// All limits shown when editing one of them. An empty object means no limits were set.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expected_budget: Option<Budget>,
    /// Required with chat_color. Use the agent's current colour, or empty for the default.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expected_chat_color: Option<String>,
    // Only compare the fields being edited. Changes to another field can safely coexist.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expected_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expected_role: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expected_description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expected_instructions: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expected_personality: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expected_folder: Option<String>,
    /// Change the opening plan preference without changing the approval requirement.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub brief_plan: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub finish_check: Option<bool>,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct AgentsList {
    pub include_archived: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct AgentsArrange {
    /// Agent ids in the order to show them.
    pub ids: Vec<String>,
    /// Move them all into this folder. Empty takes them out of folders.
    #[serde(default)]
    pub folder: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct AgentDuplicate {
    pub id: String,
    #[serde(default)]
    pub name: Option<String>,
    /// Owner review from agents.get. Use the exact name or fail if it is taken.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected: Option<String>,
    /// Only the owner may select recurring check-ins. Routine ID to reviewed revision.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub check_ins: std::collections::BTreeMap<String, String>,
    /// Owner only. Grant access to the reviewed named profile and use it for new tabs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grant_browser_profile: Option<BrowserProfileGrant>,
}

fn copy_revision(a: &Agent) -> String {
    let all =
        json!([a.workspace_id, a.id, a.name, a.profile, a.folder, a.lead, a.hidden, a.state, a.updated_at]);
    hex::encode(Sha256::digest(all.to_string()))
}

fn require_profile_review(c: &Ctx, reviewed: bool) -> chausar_kernel::Result<()> {
    if !matches!(c.actor, Actor::Owner) || c.approval().is_some() || !reviewed {
        return Err(Error::new(
            chausar_kernel::Code::Denied,
            "Only the owner can grant browser access when reviewing a copy.",
        ));
    }
    Ok(())
}

fn duplicate(c: Ctx, i: AgentDuplicate) -> chausar_kernel::Result<Agent> {
    let ws = c.workspace()?;
    if i.grant_browser_profile.is_some() {
        require_profile_review(&c, i.expected.is_some())?;
    }
    if (i.expected.is_some() || !i.check_ins.is_empty())
        && (!matches!(c.actor, chausar_kernel::Actor::Owner) || c.approval().is_some())
    {
        return Err(Error::new(chausar_kernel::Code::Denied, "Only the owner can copy check-ins."));
    }
    if i.expected.is_none() && !i.check_ins.is_empty() {
        return Err(Error::invalid("Review this agent before copying check-ins."));
    }
    let (copy, invalidate) = c.write(|tx| {
        let a = in_workspace(tx, ws, &i.id)?;
        if a.state == super::AgentState::Archived
            || i.expected.as_ref().is_some_and(|v| v != &copy_revision(&a))
        {
            return Err(Error::conflict("This agent changed. Review the agent before copying it."));
        }
        // Two submissions from the same review cannot create two copies. Older
        // callers can continue asking for an automatically numbered name.
        let name = match i.expected {
            Some(_) => i.name.ok_or_else(|| Error::invalid("Give the agent a name."))?,
            None => free_name(tx, ws, &i.name.unwrap_or_else(|| format!("{} copy", a.name)))?,
        };
        let mut settings = crate::bundle::as_create(&a, name);
        settings.browser_profile = None;
        let copy = create(tx, ws, settings, false)?;
        if copy.profile.extra_dirs != a.profile.extra_dirs {
            return Err(Error::conflict("This agent changed. Review the agent before copying it."));
        }
        if !i.check_ins.is_empty() {
            let save =
                c.k.ext::<CopyCheckIns>()
                    .ok_or_else(|| Error::conflict("Check-ins are unavailable on this server."))?;
            (save.0)(
                tx,
                CheckInCopy {
                    workspace: ws,
                    source: &a.id,
                    lead: a.lead,
                    target: &copy.id,
                    name: &copy.name,
                    selected: &i.check_ins,
                },
            )?;
        }
        let invalidate = if let Some(profile) = &i.grant_browser_profile {
            let grant =
                c.k.ext::<CopyBrowserProfile>()
                    .filter(|_| crate::toolbox::profile_allows(&copy.profile.tools, "browser.open"))
                    .ok_or_else(|| Error::conflict("Browser access is unavailable for this copy."))?;
            Some((grant.0)(&c, tx, &a.id, &copy.id, profile)?)
        } else {
            None
        };
        Ok((copy, invalidate))
    })?;
    if let Some(invalidate) = invalidate {
        invalidate();
    }
    Ok(copy)
}

/// What an agent may change about itself or a teammate without the owner: how it looks in the list.
/// Every other setting changes what an agent can do, what it is told or what the owner hears of it,
/// and one added later counts as such until it is listed here.
const LOOKS: [&str; 6] = ["id", "avatar", "folder", "expected_folder", "pinned", "expected_ai"];

/// What is being set, with the words themselves, so the owner sees what they say yes to.
fn settings(v: &Value, but: &[&str]) -> Vec<String> {
    let set = |x: &Value| !x.is_null() && *x != json!("") && *x != json!([]) && *x != json!({});
    let all = v.as_object().into_iter().flatten();
    all.filter(|(k, x)| !k.starts_with("expected_") && !but.contains(&k.as_str()) && set(x))
        .map(|(k, x)| {
            if k == "skills" && *x == json!([super::NO_SKILLS]) {
                return "Skills: None".into();
            }
            let x = x.as_str().map_or_else(|| x.to_string(), str::to_string);
            format!("{}: {}", k.replace('_', " "), brief(&x, 400))
        })
        .collect()
}
fn update_facts(v: &Value) -> Facts {
    // Emptying a field changes it too, so only a missing one or null is no change.
    let touched =
        v.as_object().is_none_or(|o| o.iter().any(|(k, x)| !LOOKS.contains(&k.as_str()) && !x.is_null()));
    let what = settings(v, &LOOKS);
    Facts {
        object_id: v["id"].as_str().map(Into::into),
        effect: touched.then_some(Effect::Admin),
        summary: touched.then(|| match what.is_empty() {
            true => "Change what an agent is told or may do".into(),
            false => format!("Change an agent. {}", what.join(". ")),
        }),
        ..Default::default()
    }
}
/// The input only names it, so the settings copied must still be the ones the owner agreed to.
fn copy_facts(a: Option<Agent>) -> Facts {
    let revision = a.as_ref().map(copy_revision);
    Facts {
        effect: Some(Effect::Admin),
        summary: Some(format!(
            "Copy {} with all it is told and may do",
            a.map_or_else(|| "an agent".into(), |a| a.name)
        )),
        content: revision,
        ..Default::default()
    }
}
/// A new agent is always the owner's decision: all that is written about it is told to it, and to the
/// others, as the owner's own word.
fn create_facts(v: &Value) -> Facts {
    let who =
        v["name"].as_str().map_or_else(|| "without a name".into(), |n| format!("called {}", brief(n, 60)));
    let what = settings(v, &["name", "avatar", "folder", "pinned", "origin"]);
    let more = if what.is_empty() { String::new() } else { format!(". {}", what.join(". ")) };
    Facts {
        effect: Some(Effect::Admin),
        summary: Some(format!("Add an agent {who}{more}")),
        ..Default::default()
    }
}

async fn refresh_requested_programs(
    c: &Ctx,
    ws: &str,
    provider: Option<&str>,
    model: Option<&str>,
    backups: &[Choice],
) {
    let requested = std::iter::once((provider, model))
        .chain(backups.iter().map(|pick| (pick.provider_id.as_deref(), pick.model.as_deref())));
    let named = |id: &str| !id.trim().is_empty();
    let ids: Vec<_> =
        requested.clone().filter_map(|(p, _)| p.map(str::trim).filter(|id| named(id))).collect();
    let model_only =
        requested.filter(|(p, _)| p.is_none_or(|id| !named(id))).any(|(_, m)| m.is_some_and(named));
    let Some(hub) = c.k.ext::<ProviderHub>().filter(|_| model_only || !ids.is_empty()) else { return };
    if let Actor::Agent { agent_id, run_id } = &c.actor {
        // An approved profile edit resumes outside the turn's toolbox.
        let may = c.read(|db| {
            let agent = in_workspace(db, ws, agent_id)?;
            let run = crate::run::in_workspace(db, ws, run_id)?;
            let tool = "providers.recheck";
            let tools = &agent.profile.tools;
            Ok(run.agent_id == *agent_id
                && (tools.is_empty() || crate::only::within(Some(tools), tool))
                && crate::only::within(run.tools.as_deref(), tool))
        });
        if !matches!(may, Ok(true)) {
            return;
        }
    }
    hub.refresh_programs(c, (!model_only).then_some(ids.as_slice())).await;
}

pub(crate) fn register(s: &mut Setup) {
    s.provide(std::sync::Arc::new(chausar_kernel::base::WorkspaceLead(|tx, ws| {
        chausar_kernel::agent_limit::admit_workspace(tx)?;
        super::lead(tx, ws).map(|_| ())
    })));
    chausar_kernel::agent_limit::register(s);
    super::defaults::register(s);
    super::opening::register(s);
    super::script_access::register(s);
    super::required_ai::register(s);
    super::guidance::register(s);
    super::server_guidance::register(s);
    super::instruction_history::register(s);
    super::workspace_rules::register(s);
    super::profile_proposal::register(s);
    s.machine::<AgentMachine>();
    let o = &mut s.ops;
    o.add(
        Op::new(Effect::Admin, "agents.create", "Add an agent")
            .describe("Add a teammate with a name, role and standing instructions. Give it only what it needs. It starts with the same autonomy rules as everyone: it asks before anything leaves Chausar.")
            .discover_when(|c| management::available(c, "agents.create"))
            .ready(|c, _| async move { management::before(&c, "agents.create") })
            .facts(create_facts)
            .shows_or(super::yes::create),
        |c: Ctx, i: AgentCreate| async move {
            let c = management::guarded(c, "agents.create")?;
            let ws = c.workspace()?.to_string();
            refresh_requested_programs(&c, &ws, i.provider_id.as_deref(), i.model.as_deref(), &i.fallbacks).await;
            let agreed = c.agreed()?;
            c.write(|tx| {
                let mut i = i;
                // Requests made on someone's behalf use the exact profile shown on the approval.
                if matches!(c.actor, chausar_kernel::Actor::Owner) && c.approval().is_none() {
                    super::defaults::prefill(tx, &ws, &mut i)?;
                }
                let agent = create(tx, &ws, i, false)?;
                dirs::hold(agreed.as_ref(), &agent.profile.extra_dirs)?;
                if c.actor == chausar_kernel::Actor::Owner && c.approval().is_none() {
                    super::first_task::welcome(tx, &agent)?;
                }
                Ok(agent)
            })
        },
    );
    o.add(
        Op::write("agents.update", "Change an agent")
            .describe("Change an agent's name, look, role, instructions, model or limits. Anything that changes what it may do or what it is told needs the owner's yes.")
            .discover_when(|c| management::available(c, "agents.update"))
            .ready(|c, v| async move { management::check_update(&c, &v, false) })
            .facts(update_facts)
            .facts_in(|c, v| async move {
                let mut f = update_facts(&v);
                if let Err(e) = management::check_update(&c, &v, true) {
                    f.unread = Some(e);
                    return f;
                }
                let who = v["id"].as_str().and_then(|id| c.read(|db| get(db, id)).ok());
                if let Some((a, s)) = who.filter(|a| Some(a.workspace_id.as_str()) == c.workspace().ok()).zip(f.summary.as_mut()) {
                    *s = s.replacen("an agent", &a.name, 1);
                }
                f
            })
            .shows_or(super::yes::update),
        |c: Ctx, i: AgentUpdate| async move {
            if i.management.is_some() {
                management::owner(&c)?;
            }
            let c = if c.actor.agent_id() == Some(i.id.as_str()) { c }
                else { management::guarded(c, "agents.update")? };
            let ws = c.workspace()?.to_string();
            let (provider, model) = i.ai.as_ref().map_or(
                (i.provider_id.as_deref(), i.model.as_deref()),
                |ai| (ai.provider_id.as_deref(), ai.model.as_deref()),
            );
            let fallbacks = i.fallbacks.as_deref().unwrap_or_default();
            if provider.is_some() || model.is_some() || !fallbacks.is_empty() {
                c.read(|db| in_workspace(db, &ws, &i.id).map(|_| ()))?;
                refresh_requested_programs(&c, &ws, provider, model, fallbacks).await;
            }
            // Plan first holds from the moment it is saved, so a program that works with tools of
            // its own is stopped before that. Its work goes on without them.
            let before = c.read(|db| in_workspace(db, &ws, &i.id))?;
            let lowering = i.autonomy.is_some_and(|level| level < before.profile.autonomy);
            let _bar = match i.plan_first == Some(true) && !before.profile.plan_first && !lowering {
                true => Some(Bar::put(&c.k, &i.id).await?),
                false => None,
            };
            let changing_dirs = i.extra_dirs.is_some();
            let agreed = c.agreed()?;
            let id = i.id.clone();
            crate::run::revocation::save(&c, &id, i.autonomy.is_some() || i.tools.is_some() || i.management.is_some(), |tx| {
                let previous = in_workspace(tx, &ws, &i.id)?;
                if let Some(seen) = i.expected_notify.filter(|_| i.notify.is_some())
                    && (previous.state == AgentState::Archived || previous.profile.notify != seen)
                {
                    return Err(Error::conflict(
                        "This setting changed elsewhere. Check the latest text before saving.",
                    ));
                }
                if let Some(ai) = &i.ai && *ai != Choice::default() {
                    let hub = c.k.ext::<chausar_providers::ProviderHub>()
                        .ok_or_else(|| Error::internal("missing provider hub"))?;
                    hub.check_pick(tx, &ws, ai)?;
                }
                let agent = update(tx, &ws, i, read_key(&c, tx)?.as_deref())?;
                if changing_dirs {
                    dirs::hold(agreed.as_ref(), &agent.profile.extra_dirs)?;
                }
                Ok((previous, agent))
            }).await
        },
    );
    o.add(
        Op::read("agents.get", "Look at one agent").discover_when(|c| management::available(c, "agents.get")),
        |c: Ctx, i: ById| async move {
            let ws = c.workspace()?.to_string();
            c.read(|db| {
                if c.actor.agent_id() != Some(i.id.as_str()) {
                    management::check(&c, db, "agents.get")?;
                }
                let mut agent = in_workspace_for(db, &ws, &i.id, read_key(&c, db)?.as_deref())?;
                if matches!(c.actor, chausar_kernel::Actor::Owner) {
                    agent.copy_revision = Some(copy_revision(&agent));
                    if let Some(hub) = c.k.ext::<chausar_providers::ProviderHub>() {
                        agent.fallback_ai = crate::run::model_route::current(db, &hub, &agent)?;
                    }
                }
                Ok(agent)
            })
        },
    );
    o.add(
        Op::read("agents.list", "List agents")
            .discover_when(|c| management::available(c, "agents.list"))
            .describe("Everyone on the team here, what each is for and whether they are busy."),
        |c: Ctx, i: AgentsList| async move {
            let ws = c.workspace()?.to_string();
            c.read(|db| {
                let cursor = read_key(&c, db)?;
                // A core roster lookup by a helper can still identify itself, never another profile.
                if management::check(&c, db, "agents.list").is_err() {
                    let Some(id) = c.actor.agent_id() else { return Ok(vec![]) };
                    return Ok(vec![in_workspace_for(db, &ws, id, cursor.as_deref())?]);
                }
                let mut agents = list_for(db, &ws, i.include_archived, cursor.as_deref())?;
                crate::queue::channel_work::apply(&c, db, &ws, &mut agents)?;
                crate::run::notices::apply_reader_levels(&c, db, cursor.as_deref(), &mut agents)?;
                let mut by_agent = std::collections::HashMap::new();
                for wait in crate::run::delays::current(&c, db)?.into_values() {
                    if !c.k.reader_can_see(db, &c.actor, &wait.run_id)?
                        || c.k
                            .check_agent_access(
                                db,
                                &c.actor,
                                &ws,
                                &wait.run_id,
                                chausar_kernel::people::agents::AgentLevel::View,
                            )
                            .is_err()
                    {
                        continue;
                    }
                    by_agent.entry(wait.agent_id.clone()).or_insert_with(Vec::new).push(wait);
                }
                for a in &mut agents {
                    if let Some(mut waits) = by_agent.remove(&a.id) {
                        waits.sort_by(|a, b| a.run_id.cmp(&b.run_id));
                        a.waiting = waits;
                    }
                }
                Ok::<_, Error>(agents)
            })
        },
    );
    o.add(
        Op::read("agents.lead", "Get the lead agent")
            .discover_when(|c| management::available(c, "agents.lead"))
            .describe("The built-in agent called Chausar that leads this workspace."),
        |c: Ctx, _: Empty| async move {
            let ws = c.workspace()?.to_string();
            c.write(|tx| {
                management::check(&c, tx, "agents.lead")?;
                lead_for(tx, &ws, read_key(&c, tx)?.as_deref())
            })
        },
    );
    o.add(
        Op::new(Effect::Admin, "agents.duplicate", "Duplicate an agent")
            .describe("Make a copy with the same settings, its own folder and no history.")
            .discover_when(|c| management::available(c, "agents.duplicate"))
            .ready(|c, v| async move {
                management::before(&c, "agents.duplicate")?;
                if !v["grant_browser_profile"].is_null() {
                    require_profile_review(&c, v["expected"].is_string())?;
                }
                Ok(())
            })
            .facts(|_| copy_facts(None))
            .facts_in(|c, v| async move {
                if let Err(e) = management::review(&c, "agents.duplicate") {
                    return Facts { unread: Some(e), ..Default::default() };
                }
                let who = v["id"].as_str().and_then(|id| c.read(|db| get(db, id)).ok());
                copy_facts(who.filter(|a| Some(a.workspace_id.as_str()) == c.workspace().ok()))
            }),
        |c: Ctx, i: AgentDuplicate| async move { duplicate(management::guarded(c, "agents.duplicate")?, i) },
    );
    o.add(
        Op::write("agents.arrange", "Arrange agents").ui_only().for_team(),
        |c: Ctx, i: AgentsArrange| async move {
            let ws = c.workspace()?.to_string();
            c.write(|tx| {
                for (n, id) in i.ids.iter().enumerate() {
                    in_workspace(tx, &ws, id)?;
                    tx.execute("UPDATE agents SET position=? WHERE id=?", params![n as i64, id])?;
                    if let Some(f) = &i.folder {
                        let f = Some(f.trim()).filter(|f| !f.is_empty());
                        tx.execute("UPDATE agents SET folder=? WHERE id=?", params![f, id])?;
                    }
                }
                tx.emit(NewEvent::new(
                    &ws,
                    "agents",
                    "updated",
                    i.ids.first().map_or("", String::as_str),
                    json!({"arranged": true}),
                ))?;
                list_for(tx, &ws, false, read_key(&c, tx)?.as_deref())
            })
        },
    );
    // An agent may stop a teammate. Setting one going again that was stopped is the owner's to decide.
    for (name, title, event, effect) in [
        ("agents.pause", "Pause an agent", AgentEvent::Pause, Effect::Write),
        ("agents.resume", "Resume an agent", AgentEvent::Resume, Effect::Admin),
        ("agents.archive", "Archive an agent", AgentEvent::Archive, Effect::Write),
        ("agents.restore", "Bring back an agent", AgentEvent::Restore, Effect::Admin),
    ] {
        let op = match event {
            // Setting a stopped agent going again: the agent as it will work, and what starts at once.
            AgentEvent::Resume => Op::new(effect, name, title).shows_or(super::yes::resume),
            _ => Op::new(effect, name, title),
        };
        let discover: fn(&Ctx) -> bool = match event {
            AgentEvent::Pause => |c| management::available(c, "agents.pause"),
            AgentEvent::Resume => |c| management::available(c, "agents.resume"),
            AgentEvent::Archive => |c| management::available(c, "agents.archive"),
            AgentEvent::Restore => |c| management::available(c, "agents.restore"),
        };
        let op = op.discover_when(discover).ready(move |c, _| async move { management::before(&c, name) });
        o.add(
            op,
            move |c: Ctx, i: ById| async move { advance(&management::guarded(c, name)?, &i.id, event) },
        );
    }
    super::removal::register(s);
}
