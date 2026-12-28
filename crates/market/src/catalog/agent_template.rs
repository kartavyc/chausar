//! A shared agent carries only selected text, pixels and restrictions. Neither local IDs nor
//! recipients, triggers, scripts, account choices or runtime state have a place in this file.
use super::{community::MarketDraft, package::Package, store::Made};
use chausar_kernel::{Autonomy, Ctx, Error, Result};
use chausar_workflows::{def::CatchUp, expr, schedule::Schedule};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

pub(super) const FILE: &str = "template.json";
pub(super) const PORTRAIT: &str = "portrait.rgba";

pub(super) const STAYS: &str = "The agent is archived. Its conversations and files stay. Skills and routines installed with this template are removed.";
const MAX_ITEMS: usize = 32;

pub(super) fn portable_icon(icon: &str) -> bool {
    !icon.contains([':', '/', '\\'])
}

fn is_false(value: &bool) -> bool {
    !value
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Template {
    autonomy: Autonomy,
    plan_first: bool,
    wait_for_ai: bool,
    budget: BTreeMap<String, Option<u64>>,
    skills: Vec<Skill>,
    routines: Vec<Routine>,
    // No marker in older canonical templates. A marked template must include the file.
    #[serde(default, skip_serializing_if = "is_false")]
    portrait: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Skill {
    name: String,
    description: String,
    body: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Routine {
    title: String,
    prompt: String,
    schedule: Schedule,
    quiet: bool,
    catch_up: CatchUp,
    paused: bool,
}

fn invalid() -> Error {
    Error::invalid("Check the agent, its assigned text skills and its paused routines before sharing.")
}

fn text(value: &Value) -> Result<String> {
    value.as_str().filter(|s| !s.trim().is_empty()).map(String::from).ok_or_else(invalid)
}

fn distinct(ids: &[String]) -> bool {
    ids.len() <= MAX_ITEMS && ids.iter().collect::<BTreeSet<_>>().len() == ids.len()
}

pub(super) async fn collect(c: &Ctx, agent: &Value, draft: &MarketDraft) -> Result<String> {
    let skills = &draft.skill_ids;
    let routines = &draft.routine_ids;
    let ws = c.workspace()?;
    if agent["id"] != draft.item.as_str()
        || agent["workspace_id"] != ws
        || agent["state"] != "active"
        || agent["hidden"] != false
        || agent["lead"] != false
        || !distinct(skills)
        || !distinct(routines)
    {
        return Err(invalid());
    }
    let assigned = agent["skills"].as_array().ok_or_else(invalid)?;
    let mut selected = Template {
        autonomy: serde_json::from_value::<Autonomy>(agent["autonomy"].clone())?.min(Autonomy::Prepare),
        plan_first: agent["plan_first"].as_bool().ok_or_else(invalid)?,
        wait_for_ai: agent["wait_for_ai"].as_bool().ok_or_else(invalid)?,
        budget: serde_json::from_value(agent["budget"].clone())?,
        skills: vec![],
        routines: vec![],
        portrait: draft.portrait_revision.is_some(),
    };
    for id in skills {
        if id == "@none" || !assigned.iter().any(|s| s == id.as_str()) {
            return Err(invalid());
        }
        let s = c.call("skills.get", json!({"id":id})).await?;
        let current = &s["current"];
        // skills.get also accepts a name. Never follow a name or a pending proposal.
        if s["workspace_id"] != ws
            || s["id"] != id.as_str()
            || s["origin"] != "owner"
            || s["state"] != "active"
            || current["state"] != "current"
            || current["files"] != json!([])
            || current["meta"] != json!({})
        {
            return Err(invalid());
        }
        selected.skills.push(Skill {
            name: text(&s["name"])?,
            description: text(&current["description"])?,
            body: text(&current["body"])?,
        });
    }
    for id in routines {
        let r = c.call("routines.get", json!({"id":id})).await?;
        let action = &r["do"];
        if r["workspace_id"] != ws
            || r["id"] != id.as_str()
            || r["origin"] != "owner"
            || r["state"] != "paused"
            || r["hands"] != json!([])
            || !r["check"].is_null()
            || !r["ends_at"].is_null()
            || action["agent_id"] != agent["id"]
            || action.as_object().is_none_or(|o| o.len() != 2)
        {
            return Err(invalid());
        }
        selected.routines.push(Routine {
            title: text(&r["title"])?,
            prompt: text(&action["prompt"])?,
            schedule: serde_json::from_value(r["schedule"].clone())?,
            quiet: r["quiet"].as_bool().ok_or_else(invalid)?,
            catch_up: serde_json::from_value(r["catch_up"].clone())?,
            paused: true,
        });
    }
    selected.check()?;
    Ok(serde_json::to_string_pretty(&selected)?)
}

// Supplement the marketplace's record, contact and credential scan with local targets
// that have no meaning on a recipient's machine. Never quote the matching text in errors.
static PRIVATE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r#"(?i)\b(?:[a-z]{2,12}_[0-9a-f]{16,}|(?:con|acct|account|channel|chat|conversation|provider|workspace)_[\w-]+)\b"#,
        r#"|\b(?:account|connection|channel|conversation|chat|provider|workspace|recipient)(?:[ _-]?id)?["']?\s*[:=]\s*\S"#,
        r#"|(?:token|secret|password|passwd|pwd|passcode|api[ _-]?key|authorization|cookie|private[ _-]?key)["']?\s*(?:[:=]|\sis\s)\s*\S"#,
        r#"|\b(?:bearer|basic)\s+[A-Za-z0-9._~+/=-]{8,}|://[^/\s:]+:[^/\s@]+@"#,
        r#"|\b[A-Z0-9._%+-]+@[A-Z0-9.-]+\.[A-Z]{2,}\b|\b(?:sk-|gh[pousr]_|github_pat_|xox[baprs]-|AIza|AKIA|ASIA|ya29\.)[A-Z0-9_-]{10,}"#,
        r#"|https?://(?:hooks\.slack\.com/|(?:www\.)?discord(?:app)?\.com/api/webhooks/|api\.telegram\.org/bot)"#,
        r#"|[?&](?:key|code|sig|signature|auth)=|(?:/Users/|/home/|[A-Z]:\\Users\\|file://)"#,
    )).expect("private template targets")
});

pub(super) fn read(p: &Package) -> Result<Option<Template>> {
    let pixels = p.files.get(PORTRAIT);
    let Some(file) = p.files.get(FILE) else {
        return if pixels.is_some() { Err(invalid()) } else { Ok(None) };
    };
    if !p.manifest.needs.packages.is_empty() {
        return Err(invalid());
    }
    let template: Template = serde_json::from_str(file).map_err(|_| invalid())?;
    // Only accept the same representation the review reads. This also rejects ignored
    // schedule keys and escaped instructions that would evade the package text checks.
    if serde_json::to_string_pretty(&template)? != *file {
        return Err(invalid());
    }
    template.check()?;
    // The agent operation also validates these on save. Refuse malformed packages
    // before installation creates anything, including for imported file packages.
    if template.portrait != pixels.is_some()
        || pixels.is_some_and(|rgba| {
            rgba.len() != 96 * 96 * 8
                || !rgba.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
                || rgba.as_bytes().as_chunks::<8>().0.iter().all(|px| &px[6..] == b"00")
        })
    {
        return Err(Error::invalid("This template needs a valid agent picture."));
    }
    for (path, raw) in &p.files {
        if path != super::package::SIGNATURE
            && (PRIVATE.is_match(raw) || !crate::lint::secrets(raw).is_empty())
        {
            return Err(Error::invalid(
                "Check the original for private records, account details or secrets before sharing.",
            ));
        }
    }
    Ok(Some(template))
}

impl Template {
    fn check(&self) -> Result<()> {
        if self.skills.len() > MAX_ITEMS
            || self.routines.len() > MAX_ITEMS
            || self.autonomy > Autonomy::Prepare
            || self
                .budget
                .keys()
                .any(|k| !matches!(k.as_str(), "tokens" | "cost_micros" | "seconds" | "turns"))
        {
            return Err(invalid());
        }
        let mut names = BTreeSet::new();
        for skill in &self.skills {
            if !names.insert(&skill.name)
                || skill.name.chars().count() > 64
                || skill.name.to_lowercase() != skill.name
                || !skill.name.split('-').all(|w| !w.is_empty() && w.chars().all(char::is_alphanumeric))
                || skill.description.trim().is_empty()
                || skill.body.trim().is_empty()
            {
                return Err(invalid());
            }
        }
        for (i, r) in self.routines.iter().enumerate() {
            if self.routines[..i].iter().any(|other| {
                other.prompt == r.prompt
                    && other.schedule == r.schedule
                    && other.quiet == r.quiet
                    && other.catch_up == r.catch_up
            }) || !r.paused
                || r.title.trim().is_empty()
                || r.prompt.trim().is_empty()
                || expr::is_template(&r.prompt)
                || r.prompt.contains("{#")
                || r.schedule.at.is_some()
                || r.schedule.check("UTC", 0).is_err()
            {
                return Err(invalid());
            }
        }
        Ok(())
    }

    /// agents.import creates the agent and its pending skills atomically, resolving
    /// references only inside the bundle. An empty list must never mean all local skills.
    pub(super) async fn import(&self, c: &Ctx, p: &Package, mut agent: Value) -> Result<Vec<Made>> {
        agent["autonomy"] = json!(self.autonomy);
        agent["plan_first"] = json!(self.plan_first);
        agent["wait_for_ai"] = json!(self.wait_for_ai);
        agent["budget"] = json!(self.budget);
        let names: Vec<_> = self.skills.iter().map(|s| s.name.clone()).collect();
        let assigned = if names.is_empty() { json!(["@none"]) } else { json!(names) };
        let ws = c.workspace()?.to_owned();
        // Refuse collisions under the same lock as import. Renaming a skill could
        // redirect references in the original instructions to a local namesake.
        let guarded = c.clone().with_write_check(move |db| {
            for name in &names {
                if db.query_row(
                    "SELECT EXISTS(SELECT 1 FROM skills WHERE workspace_id=? AND name=?)",
                    [&ws, name],
                    |r| r.get::<_, bool>(0),
                )? {
                    return Err(Error::conflict(format!("You already have a skill called {name}."))
                        .recovery("Rename or remove yours first, so neither is overwritten."));
                }
            }
            Ok(())
        });
        let out = guarded.call("agents.import", json!({
            "bundle":{"format":"chausar.agents/3", "agents":[{"agent":agent,"skills":assigned}], "skills":self.skills},
            "origin":origin(p),
        })).await?;
        let a = &out["agents"][0];
        let mut made = vec![Made { kind: "agent".into(), id: text(&a["id"])?, version: None }];
        if !self.skills.is_empty() {
            for id in a["skills"].as_array().ok_or_else(invalid)? {
                made.push(Made { kind: "skill".into(), id: text(id)?, version: None });
            }
        }
        Ok(made)
    }

    pub(super) async fn finish_install(&self, c: &Ctx, p: &Package, made: &mut Vec<Made>) -> Result<()> {
        // The new agent is already tracked for rollback. Never replace an existing picture.
        if let Some(rgba) = p.files.get(PORTRAIT) {
            c.call("agents.set_portrait", json!({"id":made[0].id, "previous":"", "rgba":rgba})).await?;
        }
        for r in &self.routines {
            let saved = c
                .call(
                    "routines.save",
                    json!({
                        "title":r.title,"schedule":r.schedule,"quiet":r.quiet,"catch_up":r.catch_up,
                        "do":{"agent_id":made[0].id,"prompt":r.prompt},
                        "paused":true,"only_if_new":true,"origin":origin(p),
                    }),
                )
                .await?;
            made.push(Made { kind: "routine".into(), id: text(&saved["id"])?, version: None });
        }
        Ok(())
    }
}

/// The skill and workflow modules use this prefix to keep package instructions
/// scoped to explicitly assigned agents and retain the publisher's hand.
pub(super) fn origin(p: &Package) -> String {
    format!("playbook:{}", super::kinds::origin(p))
}
