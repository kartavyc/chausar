//! Skills: written procedures agents follow, in the common SKILL.md form.
//!
//! An agent can only propose. The owner reads a proposal, edits it, accepts or rejects it, and can
//! go back to an earlier version. Uses and how they ended are counted, so one that does not help
//! is pointed out.

use crate::agent::Agent;
use crate::run::{Run, RunKind, RunState};
use crate::skill_md;
use crate::types::*;
use chausar_kernel::{Code, Error, Ms, NewEvent, Result, Tx, enum_col, json_col, new_id};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub(crate) mod folders;
mod lesson;
mod ops;
mod resource;
pub(crate) mod session;
pub(crate) mod teach;
pub(crate) use ops::register;
pub use ops::{SkillAccept, SkillMd, SkillRead, SkillReject, SkillRollback, SkillSwitch, SkillText};
pub(crate) use resource::hide_scripts;
pub(crate) const READ: &str = "skills.read";

chausar_kernel::machine! {
    /// A skill.
    SkillMachine: "skill" on "skills";
    states SkillState {
        Draft = "draft" ("Waiting for you to accept it."),
        Active = "active" ("Agents can use it."),
        Off = "off" ("Put aside."),
    }
    events SkillEvent { Accept = "accept", TurnOff = "turn_off", TurnOn = "turn_on" }
    Draft: Accept => Active, TurnOff => Off;
    Active: TurnOff => Off;
    Off: TurnOn => Active, Accept => Active;
}
chausar_kernel::machine! {
    /// One version of a skill.
    SkillVersionMachine: "skill version" on "skill_versions";
    states VersionState {
        Proposed = "proposed" ("Waiting for you."),
        Current = "current" ("In use."),
        Previous = "previous" ("Used before."),
        Rejected = "rejected" ("Turned down."),
    }
    events VersionEvent { Accept = "accept", Reject = "reject", Retire = "retire", Restore = "restore" }
    Proposed: Accept => Current, Reject => Rejected;
    Current: Retire => Previous;
    Previous: Restore => Current;
    Rejected: Restore => Current;
}

/// A file that comes with a skill, such as a template or checklist.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SkillFile {
    pub path: String,
    pub text: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SkillVersion {
    pub id: String,
    pub version: u32,
    pub description: String,
    /// The procedure, in Markdown.
    pub body: String,
    /// Other fields its SKILL.md had, kept as they were.
    pub meta: Value,
    pub files: Vec<SkillFile>,
    /// Why it was written or changed.
    pub why: String,
    pub runs: Vec<String>,
    pub by: String,
    pub state: VersionState,
    pub created_at: Ms,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Skill {
    pub id: String,
    pub workspace_id: String,
    pub name: String,
    pub description: String,
    pub state: SkillState,
    pub origin: String,
    pub current: Option<SkillVersion>,
    /// Waiting for the owner.
    pub proposed: Option<SkillVersion>,
    pub uses: u32,
    /// Uses that ended with the work done.
    pub helped: u32,
    /// Set when the current version does not seem to help.
    pub flag: Option<String>,
    pub created_at: Ms,
    pub updated_at: Ms,
}
fn load_version(r: &rusqlite::Row) -> rusqlite::Result<SkillVersion> {
    Ok(SkillVersion {
        id: r.get("id")?,
        version: r.get("version")?,
        description: r.get("description")?,
        body: r.get("body")?,
        meta: json_col(r, "meta")?,
        files: json_col(r, "files")?,
        why: r.get("why")?,
        runs: json_col(r, "runs")?,
        by: r.get("actor")?,
        state: enum_col(r, "state")?,
        created_at: r.get("created_at")?,
    })
}
pub fn versions(c: &Connection, id: &str) -> Result<Vec<SkillVersion>> {
    let mut q = c.prepare_cached("SELECT * FROM skill_versions WHERE skill_id=? ORDER BY version DESC")?;
    Ok(q.query_map([id], load_version)?.collect::<rusqlite::Result<_>>()?)
}
/// By id or name.
pub fn get(c: &Connection, ws: &str, id: &str) -> Result<Skill> {
    let mut s = c
        .query_row(
            "SELECT * FROM skills WHERE workspace_id=?1 AND (id=?2 OR name=lower(?2))",
            [ws, id],
            |r| {
                Ok(Skill {
                    id: r.get("id")?,
                    workspace_id: r.get("workspace_id")?,
                    name: r.get("name")?,
                    description: r.get("description")?,
                    state: enum_col(r, "state")?,
                    origin: r.get("origin")?,
                    current: None,
                    proposed: None,
                    uses: 0,
                    helped: 0,
                    flag: None,
                    created_at: r.get("created_at")?,
                    updated_at: r.get("updated_at")?,
                })
            },
        )
        .optional()?
        .ok_or_else(|| Error::not_found("skill", id))?;
    for v in versions(c, &s.id)? {
        match v.state {
            VersionState::Current => s.current = Some(v),
            VersionState::Proposed if s.proposed.is_none() => s.proposed = Some(v),
            _ => {}
        }
    }
    (s.uses, s.helped) = c.query_row(
        "SELECT count(*), coalesce(sum(outcome='done'),0) FROM skill_uses WHERE skill_id=?",
        [&s.id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    if let Some(v) = &s.current {
        let (ended, good): (u32, u32) =
            c.query_row("SELECT count(outcome), coalesce(sum(outcome='done'),0) FROM skill_uses WHERE skill_id=? AND version=?", params![s.id, v.version], |r| Ok((r.get(0)?, r.get(1)?)))?;
        if ended >= 4 && good * 2 < ended {
            s.flag = Some(format!(
                "Only {good} of the last {ended} times it was used did the work get done. Improve it, go back a version or turn it off."
            ));
        }
    }
    Ok(s)
}
fn list(c: &Connection, ws: &str) -> Result<Vec<Skill>> {
    let mut q = c.prepare_cached("SELECT id FROM skills WHERE workspace_id=? ORDER BY name")?;
    let ids: Vec<String> = q.query_map([ws], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    ids.iter().map(|id| get(c, ws, id)).collect()
}
/// Playbook and teaching-session skills require an explicit selection.
pub(crate) fn given(a: &Agent, s: &Skill) -> bool {
    a.workspace_id == s.workspace_id
        && !crate::agent::no_skills(&a.profile.skills)
        && (a.profile.skills.contains(&s.id)
            || a.profile.skills.is_empty()
                && !s.origin.trim().starts_with("playbook:")
                && !session::tagged(&s.origin))
}
/// Skills an agent is told about.
pub fn offered(c: &Connection, a: &Agent) -> Result<Vec<Skill>> {
    if crate::agent::no_skills(&a.profile.skills) {
        return Ok(vec![]);
    }
    let mut all = list(c, &a.workspace_id)?;
    all.retain(|s| s.state == SkillState::Active && s.current.is_some() && given(a, s));
    for skill in &mut all {
        skill.proposed = None;
    }
    Ok(all)
}

pub(crate) fn offered_for_run(c: &Connection, a: &Agent, run: &Run) -> Result<Vec<Skill>> {
    let mut all = offered(c, a)?;
    let pins = requests_for(c, &run.id)?;
    all.retain(|s| (!scoped(run) || selected(&pins, s)) && matches_request(&pins, s));
    Ok(all)
}

// The first run of a reviewed skill chat can read only its pinned skills.
// An ordinary ask with the same tool list can still read its agent's skills.
fn scoped(run: &Run) -> bool {
    run.kind == RunKind::Chat && run.tools.as_deref().is_some_and(|t| t == [READ])
}
/// The skill an agent means by a name or id: of the ones it may follow first, where a playbook's
/// skill may carry a number because the owner has one of that name.
fn meant(tx: &Connection, ws: &str, a: &Agent, name: &str) -> Result<Skill> {
    let found = get(tx, ws, name);
    if matches!(&found, Ok(s) if given(a, s)) {
        return found;
    }
    let base = slug(name);
    let numbered = |n: &str| {
        n.strip_prefix(&base)
            .and_then(|r| r.strip_prefix('-'))
            .is_some_and(|r| !r.is_empty() && r.chars().all(|c| c.is_ascii_digit()))
    };
    let mut own =
        offered(tx, a)?.into_iter().filter(|s| a.profile.skills.contains(&s.id) && numbered(&s.name));
    own.next().map_or(found, Ok)
}
/// Names of every skill here, so a better version reuses its name.
pub fn offered_names(c: &Connection, ws: &str) -> Result<Vec<String>> {
    Ok(list(c, ws)?.into_iter().filter(|s| s.current.is_some()).map(|s| s.name).collect())
}

/// Lower-case words joined by hyphens, as the open format asks.
fn slug(name: &str) -> String {
    let clean: String =
        name.to_lowercase().chars().map(|c| if c.is_alphanumeric() { c } else { '-' }).collect();
    clean.split('-').filter(|w| !w.is_empty()).collect::<Vec<_>>().join("-").chars().take(64).collect()
}
pub fn free_name(c: &Connection, ws: &str, name: &str) -> Result<String> {
    let base = slug(name);
    let mut n = 1;
    loop {
        let name = if n == 1 { base.clone() } else { format!("{base}-{n}") };
        let taken: bool = c.query_row(
            "SELECT EXISTS(SELECT 1 FROM skills WHERE workspace_id=? AND name=?)",
            [ws, &name],
            |r| r.get(0),
        )?;
        if !taken {
            return Ok(name);
        }
        n += 1;
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct SkillSave {
    /// Never revise an existing skill, even if its name is claimed during installation.
    pub create_only: bool,
    /// The skill this is a new version of. Without it the name says which.
    pub id: Option<String>,
    /// Only revise this exact active skill ID, name and current version, without replacing a proposal.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expected_version: Option<u32>,
    /// Short and lower-case, such as `weekly-gst-check`. An existing name makes a new version.
    pub name: String,
    /// What it does and when to use it. Agents choose by this.
    pub description: String,
    /// The procedure: steps, checks and pitfalls, in Markdown.
    pub body: String,
    pub files: Vec<SkillFile>,
    /// Why it is worth having, or what this version changes.
    pub why: Option<String>,
    pub origin: Option<String>,
    /// A whole SKILL.md instead of the fields above.
    pub skill_md: Option<String>,
    #[serde(skip)]
    pub runs: Vec<String>,
    #[serde(skip)]
    pub meta: Value,
}

/// Save a version. `accept` puts it to use at once; without it the owner decides.
pub fn save(tx: &Tx, ws: &str, mut i: SkillSave, accept: bool) -> Result<Skill> {
    if let Some(text) = i.skill_md.take() {
        let p = skill_md::parse(&text)?;
        (i.name, i.description, i.body, i.meta) = (p.name, p.description, p.body, p.meta);
    }
    let name = slug(&i.name);
    if name.is_empty() {
        return Err(Error::invalid("Give the skill a name."));
    }
    let description = needed(&i.description, "Say what the skill is for and when to use it.")?;
    let body = needed(&i.body, "A skill needs its steps.")?;
    if description.chars().count() > 1024
        || body.len() > 200_000
        || i.files.len() > 50
        || i.files.iter().map(|f| f.text.len()).sum::<usize>() > 1_000_000
    {
        return Err(Error::invalid("That skill is too large.")
            .recovery("Keep the description under 1,024 characters and move long material into files."));
    }
    let safe = |p: &str| {
        !p.is_empty()
            && std::path::Path::new(p).components().all(|c| matches!(c, std::path::Component::Normal(_)))
    };
    if let Some(f) = i.files.iter().find(|f| !safe(&f.path)) {
        return Err(Error::invalid(format!("\"{}\" is not a usable file name.", f.path)));
    }
    let old: Option<(String, String)> = match &i.id {
        Some(id) => {
            let s = get(tx, ws, id)?;
            // get also accepts a name. A guarded revision must bind the exact installed ID,
            // and check the parsed document here before retiring any version or suggestion.
            if let Some(expected) = i.expected_version
                && (s.id != *id
                    || s.name != name
                    || s.state != SkillState::Active
                    || s.proposed.is_some()
                    || s.current.as_ref().map(|v| v.version) != Some(expected))
            {
                return Err(changed());
            }
            Some((s.id, s.origin))
        }
        None if i.expected_version.is_some() => return Err(changed()),
        None => tx
            .query_row("SELECT id, origin FROM skills WHERE workspace_id=? AND name=?", [ws, &name], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .optional()?,
    };
    if i.create_only && old.is_some() {
        return Err(Error::conflict(
            "That skill name already exists. Choose another name or review the existing skill.",
        ));
    }
    resource::validate_import(
        old.as_ref().map(|(_, origin)| origin.as_str()).or(i.origin.as_deref()),
        &i.files,
        accept && tx.actor() == "owner",
    )?;
    if !accept && let Some((id, origin)) = &old {
        session::protect_pending(tx, ws, id, origin)?;
    }
    // What a playbook brings never takes the place of a skill that is not its own: it would change
    // what the owner's agents follow, and taking the playbook away would take the owner's skill
    // along. It gets a name beside it (safety finding 83).
    let brought = i.origin.as_deref().map(str::trim).filter(|o| o.starts_with("playbook:"));
    let (old, name) = match (old, brought) {
        (Some((_, of)), Some(o)) if of.trim() != o => {
            if i.id.is_some() {
                return Err(Error::new(
                    Code::Denied,
                    "That skill is not this playbook's, so it was not changed.",
                ));
            }
            (None, free_name(tx, ws, &name)?)
        }
        (old, _) => (old.map(|x| x.0), name),
    };
    let id = match old {
        Some(id) => id,
        None => {
            let id = new_id("skl");
            tx.execute(
                "INSERT INTO skills(id,workspace_id,name,description,state,origin,created_at,updated_at) VALUES(?1,?2,?3,?4,'draft',?5,?6,?6)",
                params![id, ws, name, description, i.origin.unwrap_or_else(|| tx.actor().to_string()), tx.now],
            )?;
            id
        }
    };
    // One open proposal at a time: a newer one takes its place.
    for v in versions(tx, &id)?.iter().filter(|v| v.state == VersionState::Proposed) {
        tx.advance::<SkillVersionMachine>(&v.id, VersionEvent::Reject, Some("A newer proposal replaced it"))?;
    }
    let version = new_id("skv");
    let meta = if i.meta.is_object() { i.meta } else { json!({}) };
    tx.execute(
        "INSERT INTO skill_versions(id,workspace_id,skill_id,version,description,body,meta,files,why,runs,actor,state,created_at,updated_at)
         VALUES(?1,?2,?3,(SELECT coalesce(max(version),0)+1 FROM skill_versions WHERE skill_id=?3),?4,?5,?6,?7,?8,?9,?10,'proposed',?11,?11)",
        params![version, ws, id, description, body, meta.to_string(), serde_json::to_string(&i.files)?, i.why.unwrap_or_default(), serde_json::to_string(&i.runs)?, tx.actor(), tx.now],
    )?;
    tx.emit(NewEvent::new(
        ws,
        "skills",
        if accept { "updated" } else { "proposed" },
        &id,
        json!({ "name": name }),
    ))?;
    if accept {
        put_to_use(tx, ws, &id, &version, VersionEvent::Accept)?;
    }
    get(tx, ws, &id)
}
fn put_to_use(tx: &Tx, ws: &str, id: &str, version: &str, e: VersionEvent) -> Result<()> {
    let s = get(tx, ws, id)?;
    if let Some(v) = &s.current {
        folders::remove(tx, ws, None, Some(id))?;
        tx.advance::<SkillVersionMachine>(&v.id, VersionEvent::Retire, None)?;
    }
    tx.advance::<SkillVersionMachine>(version, e, None)?;
    tx.execute("UPDATE skills SET description=(SELECT description FROM skill_versions WHERE id=?), updated_at=? WHERE id=?", params![version, tx.now, id])?;
    if s.state != SkillState::Active {
        tx.advance::<SkillMachine>(id, SkillEvent::Accept, None)?;
    }
    session::decision(tx, ws, &s)?;
    Ok(())
}

/// What an agent hears when the owner picks a skill for a message.
pub fn ask_to_use(tx: &Tx, ws: &str, id: &str, by: &Sender) -> Result<String> {
    let s = get(tx, ws, id)?;
    if s.state != SkillState::Active {
        return Err(Error::new(Code::NotAllowedNow, format!("The skill \"{}\" is not in use.", s.name)));
    }
    let who = crate::mark::name_of(tx, by);
    Ok(format!(
        "{who} wants you to use the skill {}. Read it with skills.read first.",
        crate::mark::word(&s.name)
    ))
}
/// Keep a run's explicit request tied to its immutable revision. A renamed
/// or reinstalled skill with the same public name is not a substitute.
pub(crate) fn request(tx: &Tx, ws: &str, id: &str, by: &Sender) -> Result<(String, String)> {
    let s = get(tx, ws, id)?;
    let v = s.current.as_ref().ok_or_else(changed)?;
    let key = serde_json::to_string(&(&s.id, &s.name, &v.id))?;
    Ok((format!("skill:{key}"), ask_to_use(tx, ws, id, by)?))
}

fn changed() -> Error {
    Error::conflict("This skill changed after the request. Ask again with the current version.")
}

struct SkillPin {
    id: String,
    name: String,
    revision: String,
    requested: bool,
}

fn requests(db: &Connection, actor: &chausar_kernel::Actor) -> Result<Vec<SkillPin>> {
    let chausar_kernel::Actor::Agent { run_id, .. } = actor else { return Ok(vec![]) };
    requests_for(db, run_id)
}

fn requests_for(db: &Connection, run_id: &str) -> Result<Vec<SkillPin>> {
    let mut q = db.prepare_cached(
        "SELECT kind='news', ref FROM run_inputs
         WHERE run_id=? AND (kind='news' OR (kind='skill_use' AND turn=0)) AND ref GLOB 'skill:*' ORDER BY id",
    )?;
    q.query_map([run_id], |r| Ok((r.get::<_, bool>(0)?, r.get::<_, String>(1)?)))?
        .map(|row| {
            let (requested, key) = row?;
            let (id, name, revision) = serde_json::from_str(&key[6..])?;
            Ok(SkillPin { id, name, revision, requested })
        })
        .collect()
}

// Reading a discovered skill can only restrict access. It never counts as an
// explicit selection in a scoped chat.
fn selected(pins: &[SkillPin], s: &Skill) -> bool {
    pins.iter().any(|pin| pin.requested && s.id == pin.id)
}

fn matches_request(pins: &[SkillPin], s: &Skill) -> bool {
    pins.iter().all(|pin| {
        (s.id != pin.id && s.name != pin.name)
            || (s.id == pin.id && s.current.as_ref().is_some_and(|cur| cur.id == pin.revision))
    })
}

/// The first read of a skill also binds later resource reads to this revision.
/// Unlike usage statistics, the pin survives deleting and reinstalling a
/// same-named skill. Turn zero is bookkeeping and adds no text to the prompt.
fn record_use(tx: &Tx, run: &Run, s: &Skill, v: &SkillVersion, pins: &[SkillPin]) -> Result<()> {
    if !pins.iter().any(|pin| pin.id == s.id) {
        let key = serde_json::to_string(&(&s.id, &s.name, &v.id))?;
        tx.execute(
            "INSERT INTO run_inputs(run_id,kind,ref,text,turn,at) VALUES(?,'skill_use',?,'',0,?)",
            params![run.id, format!("skill:{key}"), tx.now],
        )?;
    }
    tx.execute(
        "INSERT OR IGNORE INTO skill_uses(skill_id,version,run_id,at) VALUES(?,?,?,?)",
        params![s.id, v.version, run.id, tx.now],
    )?;
    Ok(())
}

/// The work a skill was used for has ended.
pub fn run_ended(tx: &Tx, run: &Run) -> Result<()> {
    let outcome = match run.state {
        RunState::Done => "done",
        RunState::Stopped => return Ok(()), // says nothing about the skill
        RunState::Blocked => "blocked",
        _ => "failed",
    };
    tx.execute("UPDATE skill_uses SET outcome=? WHERE run_id=?", [outcome, &run.id])?;
    Ok(())
}
