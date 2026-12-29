//! Starting points and moving agents around: templates, drafting from a sentence, export, import.

use crate::agent::{self, Agent, AgentCreate, Avatar, management};
use crate::ask::{self, Ask};
use crate::skill::{self, SkillFile};
use crate::types::needed;
use chausar_kernel::{Autonomy, Ctx, Effect, Empty, Error, Facts, Op, Result, Setup};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

mod instance;

pub const FORMAT: &str = "chausar.agents/1";
/// Old readers silently drop unrecognized skill names. Refuse downgrade
/// rather than let that turn an off selection into access to everything.
const RESTRICTED: &str = "chausar.agents/2";
/// Older versions discard the instruction to stop instead of switching accounts.
const NO_SWITCH: &str = "chausar.agents/3";

pub fn as_create(a: &Agent, name: String) -> AgentCreate {
    let p = a.profile.clone();
    let brief_plan = p.own_plan();
    AgentCreate {
        name,
        role: Some(p.role),
        description: Some(p.description),
        instructions: Some(p.instructions),
        personality: Some(p.personality),
        avatar: Some(p.avatar),
        chat_color: p.chat_color,
        folder: a.folder.clone(),
        provider_id: p.provider_id,
        model: p.model,
        effort: p.effort,
        fallbacks: p.fallbacks,
        wait_for_ai: p.wait_for_ai,
        autonomy: Some(p.autonomy),
        tools: p.tools,
        skills: p.skills,
        network: p.network,
        extra_dirs: p.extra_dirs,
        browser_profile: p.browser_profile,
        budget: Some(p.budget),
        notify: Some(p.notify),
        plan_first: Some(p.plan_first),
        brief_plan,
        finish_check: p.finish_check,
        steer: Some(p.steer),
        origin: None,
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct AgentTemplate {
    pub id: String,
    /// What it is good for, for the owner.
    pub summary: String,
    pub agent: AgentCreate,
    /// Things to ask it first.
    pub first_tasks: Vec<String>,
}
/// (id, name, role, icon, colour, summary, instructions, first tasks)
type Row = (
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    [&'static str; 3],
);
const TEMPLATES: &[Row] = &[
    (
        "researcher",
        "Researcher",
        "Market and customer research",
        "search",
        "#2f6fed",
        "Finds out what is true, with sources.",
        "Answer with findings first, then where each one came from and when it was published. Prefer primary sources. Say plainly what you could not confirm. When two sources disagree, show both and say which you trust and why. Save long research as a document and give a five-line summary in chat.",
        [
            "Compare three competitors on price and promise",
            "What do buyers in my market complain about most?",
            "Find ten places my customers spend time online",
        ],
    ),
    (
        "sales",
        "Sales assistant",
        "Finds and follows up leads",
        "handshake",
        "#1f9d68",
        "Keeps every lead moving and never forgets a follow-up.",
        "Work from the lead and opportunity records, and keep them true: every conversation, promise and next step goes on the record. Draft short, specific messages that refer to something real about the person. One clear ask per message. Never invent a discount, a deadline or a result. If someone asks to stop, record it and stop.",
        [
            "Who should I follow up with today?",
            "Draft a first message to my newest leads",
            "Which deals have gone quiet?",
        ],
    ),
    (
        "support",
        "Customer support",
        "Answers customers",
        "headset",
        "#c2611f",
        "Reads what came in, answers what it can and flags what it cannot.",
        "Read the customer's history before replying. Solve the problem in the first reply when the answer is known. When it is not, say what happens next and when. Offer refunds or exceptions only where a permission covers them, otherwise ask the owner. Group repeated problems and report them with examples.",
        [
            "Sort today's messages by what needs me",
            "Draft replies to the open questions",
            "What are people asking about most this month?",
        ],
    ),
    (
        "writer",
        "Writer",
        "Posts, pages and emails",
        "pen",
        "#8a4fd3",
        "Writes in the owner's voice for a clear reader and purpose.",
        "Before writing, know the reader, the one thing they should do, and the proof. Write plainly in the owner's voice; look at earlier work to learn it. Give one strong version, then list the choices you made. Never make up quotes, numbers or customer stories.",
        [
            "Turn my last project into a case study",
            "Write a week of posts from my notes",
            "Rewrite my home page headline five ways",
        ],
    ),
    (
        "bookkeeper",
        "Bookkeeper",
        "Invoices, expenses and what is owed",
        "receipt",
        "#0f8a8a",
        "Keeps the money records tidy and chases what is late.",
        "Use Chausar's money operations for every figure; never add up amounts yourself. Match payments to invoices and list anything that does not match. Remind about overdue invoices politely, then more firmly. Flag unusual expenses. You prepare records; for tax decisions say when an accountant should look.",
        [
            "What am I owed and by whom?",
            "Record this month's expenses from my receipts",
            "Draft reminders for overdue invoices",
        ],
    ),
    (
        "marketer",
        "Marketer",
        "Campaigns and content plans",
        "megaphone",
        "#d23f6f",
        "Plans small tests, runs them and keeps what works.",
        "Start from the offer and who buys it. Propose the smallest test that would teach us something, with a cost, a date and the number that decides it. Use approved brand material. Report results against the number we agreed, including when it failed.",
        [
            "Plan a two-week campaign for my main service",
            "What should I post this week and why?",
            "Review how my last campaign did",
        ],
    ),
    (
        "operations",
        "Operations",
        "Deliveries, schedules and follow-through",
        "clipboard",
        "#5a6b7d",
        "Makes sure promised work gets done on time.",
        "Keep a live list of what is promised, to whom and by when. Each morning find what is at risk and act on it before it is late. Chase missing inputs. When a delivery goes out, record the evidence. Suggest a routine or workflow when the same job is done by hand three times.",
        [
            "What is due this week and what is at risk?",
            "Set up a checklist for new clients",
            "Which jobs could run by themselves?",
        ],
    ),
    (
        "developer",
        "Developer",
        "Builds and fixes software",
        "code",
        "#3b3f8f",
        "Builds small tools and websites and proves they work.",
        "Read the existing code and its rules before changing it. Make the smallest change that solves the problem, run the tests, and show what you ran. Keep secrets out of files. Explain the result in terms of what the owner can now do.",
        [
            "Build a one-page site for my service",
            "Fix the failing test in this project",
            "Make a small tool that does this job for me",
        ],
    ),
];
pub fn templates() -> Vec<AgentTemplate> {
    TEMPLATES
        .iter()
        .map(|(id, name, role, icon, color, summary, instructions, first)| AgentTemplate {
            id: id.to_string(),
            summary: summary.to_string(),
            first_tasks: first.iter().map(|s| s.to_string()).collect(),
            agent: AgentCreate {
                name: name.to_string(),
                role: Some(role.to_string()),
                description: Some(summary.to_string()),
                instructions: Some(instructions.to_string()),
                avatar: Some(Avatar { icon: Some(icon.to_string()), color: Some(color.to_string()) }),
                origin: Some(format!("template:{id}")),
                ..Default::default()
            },
        })
        .collect()
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct AgentDraft {
    /// What the agent should do, in the owner's words.
    pub prompt: String,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct AgentsExport {
    /// Leave empty for everyone.
    pub ids: Vec<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct BundledSkill {
    pub name: String,
    pub description: String,
    pub body: String,
    #[serde(default)]
    pub files: Vec<SkillFile>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct BundledAgent {
    pub agent: AgentCreate,
    /// Names of skills in the bundle it uses.
    #[serde(default)]
    pub skills: Vec<String>,
}
/// Agents as a file. Holds settings and skills, never memories, conversations, sign-ins or folders.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct AgentBundle {
    pub format: String,
    pub agents: Vec<BundledAgent>,
    #[serde(default)]
    pub skills: Vec<BundledSkill>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct AgentsImport {
    pub bundle: AgentBundle,
    #[serde(default)]
    pub origin: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Imported {
    pub agents: Vec<Agent>,
    /// What was changed to keep the import safe, in plain words.
    pub notes: Vec<String>,
}

fn export(c: &Ctx, ids: &[String]) -> Result<AgentBundle> {
    let ws = c.workspace()?.to_string();
    c.read(|db| {
        management::check(c, db, "agents.export")?;
        let mut all = agent::list(db, &ws, false)?;
        if !ids.is_empty() {
            for id in ids {
                agent::in_workspace(db, &ws, id)?;
            }
            all.retain(|a| ids.contains(&a.id));
        }
        let mut skills: Vec<BundledSkill> = vec![];
        let mut agents = vec![];
        let mut format = FORMAT;
        let reader = c.actor.agent_id().map(|id| agent::in_workspace(db, &ws, id)).transpose()?;
        for a in all {
            let mut names = vec![];
            for id in &a.profile.skills {
                if id == agent::NO_SKILLS {
                    format = RESTRICTED;
                    names.push(id.clone());
                    continue;
                }
                let mut s = skill::get(db, &ws, id)?;
                if reader
                    .as_ref()
                    .is_some_and(|a| !skill::given(a, &s) || s.state != skill::SkillState::Active)
                {
                    return Err(Error::new(
                        chausar_kernel::Code::Denied,
                        "The owner has not given you this skill.",
                    ));
                }
                if s.current.is_none() {
                    return Err(Error::invalid("Accept the assigned skill before exporting this agent."));
                }
                if reader.is_some() {
                    skill::hide_scripts(&mut s);
                }
                names.push(s.name.clone());
                if let Some(v) = s.current.filter(|_| !skills.iter().any(|x| x.name == s.name)) {
                    skills.push(BundledSkill {
                        name: s.name,
                        description: v.description,
                        body: v.body,
                        files: v.files,
                    });
                }
            }
            let mut i = as_create(&a, a.name.clone());
            // Folders and browser profiles belong to this computer.
            (i.extra_dirs, i.browser_profile, i.skills) = (vec![], None, vec![]);
            agents.push(BundledAgent { agent: i, skills: names });
        }
        if agents.iter().any(|entry| entry.agent.wait_for_ai) {
            format = NO_SWITCH;
        }
        Ok(AgentBundle { format: format.into(), agents, skills })
    })
}

/// An agent from a file as it is kept: it starts asking first, without the internet, extra folders
/// or a browser profile. The same for what the owner is shown and for what is made.
pub(crate) fn imported(mut a: AgentCreate) -> (AgentCreate, Vec<String>) {
    let mut notes = vec![];
    if a.autonomy.is_some_and(|l| l > Autonomy::Prepare) {
        a.autonomy = Some(Autonomy::Prepare);
        notes.push(format!("{} will ask before anything leaves Chausar until you allow more.", a.name));
    }
    (a.network, a.extra_dirs, a.browser_profile) = (false, vec![], None);
    (a, notes)
}

fn import(c: &Ctx, i: AgentsImport) -> Result<Imported> {
    let ws = c.workspace()?.to_string();
    if !matches!(i.bundle.format.as_str(), FORMAT | RESTRICTED | NO_SWITCH) {
        return Err(Error::invalid("That file is not a Chausar agent export.")
            .recovery("Export agents from Chausar and use that file."));
    }
    if i.bundle.agents.is_empty() {
        return Err(Error::invalid("There are no agents in that file."));
    }
    let origin = i.origin.unwrap_or_else(|| "import".into());
    c.write(|tx| {
        let mut notes = vec![];
        let mut made = std::collections::HashMap::new();
        for s in i.bundle.skills {
            let name = skill::free_name(tx, &ws, &s.name)?;
            let new = skill::SkillSave {
                name,
                description: s.description,
                body: s.body,
                files: s.files,
                origin: Some(origin.clone()),
                ..Default::default()
            };
            // Someone else's instructions wait for the owner to read them.
            let saved = skill::save(tx, &ws, new, false)?;
            notes.push(format!("The skill \"{}\" is waiting for you to accept it.", saved.name));
            made.insert(s.name, saved.id);
        }
        let mut agents = vec![];
        for b in i.bundle.agents {
            let mut a = b.agent;
            // An unresolved reference must not collapse an explicit selection to the legacy default.
            if !a.skills.is_empty() || (a.wait_for_ai && i.bundle.format != NO_SWITCH) {
                return Err(Error::invalid("That file is not a Chausar agent export."));
            }
            a.skills = if agent::no_skills(&b.skills) && i.bundle.format != FORMAT {
                b.skills
            } else {
                b.skills
                    .iter()
                    .map(|n| {
                        made.get(n)
                            .filter(|_| n != agent::NO_SKILLS)
                            .cloned()
                            .ok_or_else(|| Error::not_found("skill", n))
                    })
                    .collect::<Result<Vec<_>>>()?
            };
            a.origin = Some(origin.clone());
            let (mut a, safer) = imported(a);
            notes.extend(safer);
            a.name = agent::free_name(tx, &ws, &needed(&a.name, "An agent in that file has no name.")?)?;
            agents.push(agent::create(tx, &ws, a, false)?);
        }
        Ok(Imported { agents, notes })
    })
}

fn draft_schema() -> Value {
    let text = |d: &str| json!({ "type": "string", "description": d });
    json!({
        "type": "object", "additionalProperties": false,
        "required": ["name", "role", "description", "instructions", "personality", "icon", "color"],
        "properties": {
            "name": text("A short, natural name for a teammate, one to three words"),
            "role": text("Job title, a few words"),
            "description": text("One line: what to ask it for"),
            "instructions": text("Standing instructions in the second person, 60 to 180 words: what good work looks like, what to check, what never to do"),
            "personality": text("How it talks, one sentence"),
            "icon": json!({ "type": "string", "enum": ["search", "handshake", "headset", "pen", "receipt", "megaphone", "clipboard", "code", "chart", "calendar", "camera", "book", "person", "truck", "heart", "spark"] }),
            "color": text("A mid-tone colour as #rrggbb")
        }
    })
}
async fn draft(c: Ctx, i: AgentDraft) -> Result<AgentCreate> {
    let want = needed(&i.prompt, "Say what the agent should do.")?;
    let team = c.read(|db| agent::list(db, c.workspace()?, false))?;
    let names =
        team.iter().map(|a| format!("{} ({})", a.name, a.profile.role)).collect::<Vec<_>>().join(", ");
    let out = ask::ask(
        &c,
        Ask {
            prompt: format!(
                "Someone wants a new AI teammate. Their words:\n\n{want}\n\nAlready on the team: {names}.\n\nWrite the profile. Keep to what they asked for. Do not promise tools or accounts they did not mention. Use plain words."
            ),
            title: Some("Draft an agent".into()),
            output_schema: Some(draft_schema()),
            ..Default::default()
        },
    )
    .await?;
    let d = out.data.ok_or_else(|| Error::internal("draft without data"))?;
    let s = |k: &str| d[k].as_str().map(str::to_string).filter(|s| !s.trim().is_empty());
    let color = s("color")
        .filter(|c| c.len() == 7 && c.starts_with('#') && c[1..].chars().all(|x| x.is_ascii_hexdigit()));
    let name = s("name").ok_or_else(|| Error::internal("draft without a name"))?;
    Ok(AgentCreate {
        name: c.read(|db| agent::free_name(db, c.workspace()?, &name))?,
        role: s("role"),
        description: s("description"),
        instructions: s("instructions"),
        personality: s("personality"),
        avatar: Some(Avatar { icon: s("icon"), color }),
        ..Default::default()
    })
}

pub(crate) fn register(s: &mut Setup) {
    instance::register(s);
    let o = &mut s.ops;
    o.add(
        Op::read("agents.templates", "Agent templates").describe("Ready-made agent profiles to start from."),
        |_: Ctx, _: Empty| async move { Ok(templates()) },
    );
    o.add(
        Op::read("agents.draft", "Draft an agent from a description")
            .describe("Turn a sentence about what is needed into a full agent profile. Nothing is created: pass the result to agents.create.")
            .timeout(600),
        |c: Ctx, i: AgentDraft| draft(c, i),
    );
    o.add(
        Op::read("agents.export", "Export agents")
            .discover_when(|c| management::available(c, "agents.export")).describe(
            "Agents and their skills as one document. Never includes memories, conversations or sign-ins.",
        ),
        |c: Ctx, i: AgentsExport| async move { export(&c, &i.ids) },
    );
    o.add(
        Op::new(Effect::Admin, "agents.import", "Import agents")
            .discover_when(|c| management::available(c, "agents.import"))
            .ready(|c, _| async move { management::before(&c, "agents.import") })
            .describe("Add agents from an export. They start asking first, and their skills wait for the owner to accept them.")
            .facts(|v| Facts {
                summary: Some(match v["bundle"]["agents"].as_array() {
                    Some(a) => format!("Import {} agents, with what they are told", a.len()),
                    None => "Import agents, with what they are told".into(),
                }),
                ..Default::default()
            })
            .shows_or(crate::agent::yes::import),
        |c: Ctx, i: AgentsImport| async move { import(&management::guarded(c, "agents.import")?, i) },
    );
}
