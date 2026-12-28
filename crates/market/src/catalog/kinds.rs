//! Putting a package's parts in place through their owners' own operations, changing them on an
//! update, taking them away, and saying whether they work. The market keeps no copy of other
//! modules' rules: each operation judges what it is given.

use super::package::{Package, PackageKind};
use super::store::Made;
use super::{agent_template, content};
use chausar_kernel::{Ctx, Error, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub fn origin(p: &Package) -> String {
    format!("market:{}/{}", p.manifest.kind.as_str(), p.manifest.id)
}

fn id_of(v: &Value) -> Result<String> {
    v["id"].as_str().map(str::to_string).ok_or_else(|| Error::internal("an owner's operation gave no id"))
}

/// Make the package's parts. The installer binds reviewed skills after recording the new agent.
pub async fn make(c: &Ctx, p: &Package, values: &BTreeMap<String, String>) -> Result<Vec<Made>> {
    match p.manifest.kind {
        PackageKind::Agent => {
            let (a, instructions) = content::agent(p)?;
            let agent = json!({
                "name": a.name, "role": a.role, "description": a.description, "instructions": instructions,
                "personality": a.personality, "avatar": {"icon": a.icon, "color": a.color},
                "tools": a.tools, "autonomy": "prepare",
            });
            if let Some(template) = agent_template::read(p)? {
                return template.import(c, p, agent).await;
            }
            // Empty means *all* ordinary skills. Start restricted until the reviewed IDs
            // have been checked and assigned, including skills installed previously.
            let restricted = !p.manifest.needs.packages.is_empty();
            let skills = if restricted { vec!["@none"] } else { vec![] };
            let out = c
                .call(
                    "agents.import",
                    json!({"bundle": {"format": "chausar.agents/2", "agents": [{"agent": agent, "skills": skills}], "skills": []}, "origin": origin(p)}),
                )
                .await?;
            let id = id_of(&out["agents"][0])?;
            Ok(vec![Made { kind: "agent".into(), id, version: None }])
        }
        PackageKind::Skill => {
            let md = content::skill(p)?;
            let name = skill_name(md)?;
            let have = c.call("skills.list", json!({})).await?;
            if have.as_array().into_iter().flatten().any(|s| s["name"] == name.as_str()) {
                return Err(Error::conflict(format!("You already have a skill called {name}."))
                    .recovery("Rename or remove yours first, so neither is overwritten."));
            }
            let out = c
                .call(
                    "skills.save",
                    json!({"skill_md": md, "files": content::skill_files(p), "origin": origin(p), "create_only": true}),
                )
                .await?;
            Ok(vec![Made {
                kind: "skill".into(),
                id: id_of(&out)?,
                version: out["current"]["version"].as_i64(),
            }])
        }
        PackageKind::Workflow => {
            let file = content::workflow(p)?;
            let out = c.call("workflows.import", file).await?;
            Ok(vec![Made { kind: "workflow".into(), id: id_of(&out)?, version: out["version"].as_i64() }])
        }
        PackageKind::Dashboard => {
            let d = content::dashboard(p)?;
            let out = c.call("dashboards.save", json!({"title": d["title"], "pages": d["pages"]})).await?;
            Ok(vec![Made { kind: "dashboard".into(), id: id_of(&out)?, version: out["version"].as_i64() }])
        }
        PackageKind::Mcp => {
            let s = content::server(p)?;
            let transport = fill(&s, values)?;
            let out = c
                .call("mcp.add", json!({"name": s.name, "transport": transport, "origin": origin(p)}))
                .await?;
            Ok(vec![Made { kind: "mcp".into(), id: id_of(&out)?, version: None }])
        }
        k => Err(Error::invalid(format!("A {} is added through its own steps.", k.as_str()))),
    }
}

/// The name a SKILL.md gives itself, as Chausar stores it.
pub fn skill_name(md: &str) -> Result<String> {
    let head = md
        .trim_start_matches('\u{feff}')
        .trim_start()
        .strip_prefix("---")
        .and_then(|r| r.split("\n---").next());
    let raw = head
        .into_iter()
        .flat_map(str::lines)
        .find_map(|l| l.strip_prefix("name:"))
        .map(|v| v.trim().trim_matches(['"', '\'']).to_string())
        .ok_or_else(|| Error::invalid("SKILL.md has no name."))?;
    let clean: String =
        raw.to_lowercase().chars().map(|c| if c.is_alphanumeric() { c } else { '-' }).collect();
    Ok(clean.split('-').filter(|w| !w.is_empty()).collect::<Vec<_>>().join("-").chars().take(64).collect())
}

/// The transport with the owner's values put where the server reads them.
fn fill(s: &content::ServerFile, values: &BTreeMap<String, String>) -> Result<Value> {
    let mut t = s.transport.clone();
    for v in &s.values {
        let Some(given) = values.get(&v.name).map(|x| x.trim()).filter(|x| !x.is_empty()) else {
            return Err(Error::missing("values", format!("Fill in: {}", v.question))
                .data(json!({"need": "values", "missing": [v.name]})));
        };
        let text = format!("{}{given}", v.prefix.clone().unwrap_or_default());
        match v.put.as_deref().unwrap_or("env") {
            "header" => t["headers"][&v.name] = json!(text),
            "arg" => t["args"].as_array_mut().into_iter().for_each(|a| a.push(json!(text))),
            _ => t["env"][&v.name] = json!(text),
        }
    }
    Ok(t)
}

/// Take one part away. What stays is said by [`stays`].
pub async fn take_away(c: &Ctx, m: &Made, fresh: bool) -> Result<()> {
    let r = match m.kind.as_str() {
        // An agent that was just made in a failed install has nothing of the owner's yet.
        "agent" if fresh => c.call("agents.remove", json!({"id": m.id})).await,
        "agent" => match c.call("agents.get", json!({"id": m.id})).await {
            Ok(agent) if agent["state"] == "archived" => Ok(Value::Null),
            Ok(_) => c.call("agents.archive", json!({"id": m.id})).await,
            Err(e) => Err(e),
        },
        "routine" => c.call("routines.remove", json!({"id": m.id})).await,
        "skill" => c.call("skills.remove", json!({"id": m.id})).await,
        "workflow" => {
            let r = c.call("workflows.archive", json!({"id": m.id})).await;
            if fresh && r.is_ok() { c.call("workflows.remove", json!({"id": m.id})).await } else { r }
        }
        "dashboard" => c.call("dashboards.archive", json!({"id": m.id})).await,
        "mcp" => c.call("mcp.remove", json!({"id": m.id})).await,
        _ => Ok(Value::Null),
    };
    match r {
        Err(e) if e.code == chausar_kernel::Code::NotFound => Ok(()),
        Err(e) => Err(e),
        Ok(_) => Ok(()),
    }
}

/// What stays when a package is removed, in plain words.
pub fn stays(kind: PackageKind) -> &'static str {
    match kind {
        PackageKind::Agent => {
            "The agent is archived, not deleted: its conversations and files stay, and you can bring it back from Agents."
        }
        PackageKind::Skill => {
            "The skill is deleted, and agents that used it no longer have it. Work they did with it stays."
        }
        PackageKind::Workflow => "The workflow is put away and stops. Its past runs stay in the history.",
        PackageKind::Dashboard => "The dashboard is put away. Your records are not touched.",
        PackageKind::Mcp => {
            "The server and its sign-in are removed. A program it downloaded stays in that program's own cache."
        }
        PackageKind::Connection => {
            "Disconnecting deletes the sign-in from Chausar. The account itself is not touched."
        }
        PackageKind::Playbook => {
            "Record types and records are kept. Its agents, workflows, routines, dashboards and permissions go."
        }
        PackageKind::Creative => "The downloaded file is deleted from Chausar's tools folder.",
    }
}

/// What an update or going back does to the parts. Returns the new parts, or why it cannot.
pub async fn change(
    c: &Ctx,
    made: &[Made],
    old: &Package,
    new: &Package,
    values: &BTreeMap<String, String>,
) -> Result<(Vec<Made>, Vec<String>)> {
    // A profile update cannot silently replace the recipient's skill decisions,
    // rebind a prompt, or broaden the tools available to a previously reviewed routine.
    let template = old.manifest.kind == PackageKind::Agent
        && (old.files.contains_key(agent_template::FILE) || new.files.contains_key(agent_template::FILE));
    if template && old.files.get(agent_template::PORTRAIT) != new.files.get(agent_template::PORTRAIT) {
        return Err(Error::conflict("This template’s picture changed.")
            .recovery("Review the new template before removing the old one and installing it again."));
    }
    if template
        && (old.files.get(agent_template::FILE) != new.files.get(agent_template::FILE)
            || content::agent(old)?.0.tools != content::agent(new)?.0.tools)
    {
        return Err(Error::conflict("This template’s skills, routines or limits changed.")
            .recovery("Review the new template before removing the old one and installing it again."));
    }
    let mut notes = vec![];
    let mut out = made.to_vec();
    for m in out.iter_mut() {
        match m.kind.as_str() {
            "agent" => {
                let (o, oi) = content::agent(old)?;
                let (n, ni) = content::agent(new)?;
                let now = c.call("agents.get", json!({"id": m.id})).await?;
                let mut set = serde_json::Map::new();
                let mut field = |key: &str, was: Value, will: Value| {
                    if was == will {
                        return;
                    }
                    if now[key] == was {
                        set.insert(key.into(), will);
                    } else {
                        notes.push(format!("Kept your own change to the agent's {}.", key.replace('_', " ")));
                    }
                };
                field("role", json!(o.role), json!(n.role));
                field("description", json!(o.description), json!(n.description));
                field("instructions", json!(oi), json!(ni));
                field(
                    "personality",
                    json!(o.personality.unwrap_or_default()),
                    json!(n.personality.unwrap_or_default()),
                );
                field("tools", json!(o.tools), json!(n.tools));
                if !set.is_empty() {
                    set.insert("id".into(), json!(m.id));
                    c.call("agents.update", Value::Object(set)).await?;
                }
            }
            "skill" if template => continue,
            "skill" => {
                let expected = m.version.ok_or_else(|| {
                    Error::conflict("You changed this skill since it was installed.")
                        .recovery("Keep yours, or remove the skill and install this version fresh.")
                })?;
                let out = c
                    .call(
                        "skills.save",
                        json!({
                            "id": m.id,
                            "expected_version": expected,
                            "skill_md": content::skill(new)?,
                            "files": content::skill_files(new),
                            "why": format!("Version {} from the marketplace", new.manifest.version),
                        }),
                    )
                    .await?;
                m.version = out["current"]["version"].as_i64();
            }
            "dashboard" => {
                let now = c.call("dashboards.get", json!({"id": m.id})).await?;
                if m.version.is_some() && now["version"].as_i64() != m.version {
                    return Err(Error::conflict("You changed this dashboard since it was installed.")
                        .recovery("Keep yours, or remove it and install this version fresh."));
                }
                let d = content::dashboard(new)?;
                let out = c
                    .call("dashboards.save", json!({"id": m.id, "title": d["title"], "pages": d["pages"], "version": now["version"], "note": format!("Version {} from the marketplace", new.manifest.version)}))
                    .await?;
                m.version = out["version"].as_i64();
            }
            // A workflow from outside is a draft until the owner publishes it, so a new version
            // arrives as a new draft rather than becoming the owner's own by being saved over theirs.
            "workflow" => {
                let fresh = make(c, new, values).await?;
                let _ = c.call("workflows.archive", json!({"id": m.id})).await;
                *m = fresh.into_iter().next().ok_or_else(|| Error::internal("no workflow made"))?;
                notes.push("The new version is a draft. Look it over and publish it to switch it on.".into());
            }
            "mcp" => {
                let s = content::server(new)?;
                let mut vals = values.clone();
                for v in &content::server(old)?.values {
                    let place = if v.put.as_deref() == Some("header") { "header" } else { "env" };
                    if let Ok(Some(x)) = c.k.vault().get(&format!("mcp:{}:{place}:{}", m.id, v.name)) {
                        let raw = x
                            .expose()
                            .strip_prefix(v.prefix.as_deref().unwrap_or(""))
                            .unwrap_or(x.expose())
                            .to_string();
                        vals.entry(v.name.clone()).or_insert(raw);
                    }
                }
                let t = fill(&s, &vals)?;
                let out =
                    c.call("mcp.add", json!({"name": s.name, "transport": t, "origin": origin(new)})).await?;
                let _ = c.call("mcp.remove", json!({"id": m.id})).await;
                *m = Made { kind: "mcp".into(), id: id_of(&out)?, version: None };
                if s.sign_in == "oauth" {
                    notes.push("Sign in to it again.".into());
                }
            }
            _ => {}
        }
    }
    Ok((out, notes))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "MarketHealthState")]
pub enum HealthState {
    Working,
    NeedsYou,
    Broken,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "MarketHealth")]
pub struct Health {
    pub state: HealthState,
    /// What is going on, in one line.
    pub words: String,
    /// What to do next, when anything.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<Next>,
}
/// The next step, as the screen offers it.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "MarketNext")]
pub struct Next {
    pub label: String,
    /// connect | sign_in | start | open | publish | accept | ai | reinstall | program
    pub action: String,
    /// What the action is about: a connector id, an MCP server id, a record id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
}
pub fn working(words: &str) -> Health {
    Health { state: HealthState::Working, words: words.into(), next: None }
}
pub fn needs(words: &str, label: &str, action: &str, target: Option<String>) -> Health {
    Health {
        state: HealthState::NeedsYou,
        words: words.into(),
        next: Some(Next { label: label.into(), action: action.into(), target }),
    }
}
pub fn broken(words: &str, label: &str, action: &str, target: Option<String>) -> Health {
    Health {
        state: HealthState::Broken,
        words: words.into(),
        next: Some(Next { label: label.into(), action: action.into(), target }),
    }
}

/// How the parts are doing now, looked up live.
pub async fn part_health(c: &Ctx, m: &Made) -> Health {
    let gone =
        || broken("A part of it was deleted outside the marketplace.", "Install again", "reinstall", None);
    match m.kind.as_str() {
        "agent" => match c.call("agents.get", json!({"id": m.id})).await {
            Ok(a) if a["state"] == "archived" => {
                broken("The agent was archived.", "Bring it back", "open", Some(m.id.clone()))
            }
            Ok(a) if a["state"] == "paused" => {
                needs("The agent is paused.", "Open it", "open", Some(m.id.clone()))
            }
            Ok(_) => working("Ready for work."),
            Err(_) => gone(),
        },
        "skill" => match c.call("skills.get", json!({"id": m.id})).await {
            Ok(s) if s["state"] == "active" => working("Agents can use it."),
            Ok(s) if s["state"] == "draft" => {
                needs("Review the skill before using it.", "Open it", "open", Some(m.id.clone()))
            }
            Ok(_) => needs("The skill is switched off.", "Open it", "open", Some(m.id.clone())),
            Err(_) => gone(),
        },
        "routine" => match c.call("routines.get", json!({"id": m.id})).await {
            Ok(r) if r["state"] == "removed" => gone(),
            Ok(r) if r["state"] == "paused" => {
                needs("The routine is paused.", "Open it", "open", Some(m.id.clone()))
            }
            Ok(_) => working("Installed."),
            Err(_) => gone(),
        },
        "workflow" => match c.call("workflows.get", json!({"id": m.id})).await {
            Ok(w) if w["state"] == "archived" => {
                broken("The workflow was put away.", "Open it", "open", Some(m.id.clone()))
            }
            Ok(w) if w["live_version"].is_null() => needs(
                "A draft: look it over and publish it to switch it on.",
                "Open it",
                "publish",
                Some(m.id.clone()),
            ),
            Ok(w) if w["state"] == "paused" => {
                needs("The workflow is paused.", "Open it", "open", Some(m.id.clone()))
            }
            Ok(_) => working("Published and running when it is started."),
            Err(_) => gone(),
        },
        "dashboard" => match c.call("dashboards.data", json!({"id": m.id})).await {
            Ok(d) => {
                let failed = d.to_string().contains("\"error\":{");
                if failed {
                    broken("Some of its numbers cannot be worked out.", "Open it", "open", Some(m.id.clone()))
                } else {
                    working("Its numbers are up to date.")
                }
            }
            Err(_) => gone(),
        },
        "mcp" => match c.call("mcp.list", json!({})).await {
            Ok(list) => match list.as_array().into_iter().flatten().find(|s| s["id"] == m.id.as_str()) {
                None => gone(),
                Some(s) if s["enabled"] == false => {
                    needs("Switched off.", "Open it", "open", Some(m.id.clone()))
                }
                Some(s) if s["state"] == "ready" => working("Running, with its tools offered to agents."),
                Some(s) if s["state"] == "failed" => broken(
                    &format!("It did not start: {}", s["last_error"].as_str().unwrap_or("no reason given")),
                    "Try again",
                    "start",
                    Some(m.id.clone()),
                ),
                Some(s) if s["transport"]["kind"] == "http" && s["signed_in"] == false => {
                    needs("Not signed in yet.", "Sign in", "sign_in", Some(m.id.clone()))
                }
                Some(_) => needs(
                    "Not started yet. Starting it the first time may download its program.",
                    "Start it",
                    "start",
                    Some(m.id.clone()),
                ),
            },
            Err(_) => gone(),
        },
        _ => working(""),
    }
}
