//! What can be asked of skills.

use super::{
    Skill, SkillEvent, SkillFile, SkillMachine, SkillSave, SkillState, SkillVersionMachine, VersionEvent,
    VersionState, get, list, put_to_use, resource, save, versions,
};
use crate::run;
use crate::skill_md;
use chausar_kernel::{
    Actor, ById, Code, Ctx, DONE, Effect, Error, NewEvent, Op, Result, Setup, Tx, json_col,
};
use rusqlite::params;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SkillRead {
    pub name: String,
    /// One of its files instead of the procedure itself.
    #[serde(default)]
    pub file: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SkillText {
    pub name: String,
    pub text: String,
    /// More that can be read with `file`.
    pub files: Vec<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SkillAccept {
    pub id: String,
    /// The number of the proposed version that was read. A newer one is not accepted unread.
    pub version: u32,
    /// Your edited version of the procedure.
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SkillReject {
    pub id: String,
    #[serde(default)]
    pub reason: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SkillRollback {
    pub id: String,
    pub version: u32,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SkillSwitch {
    pub id: String,
    pub on: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SkillMd {
    pub name: String,
    pub text: String,
    pub files: Vec<SkillFile>,
}

pub(super) fn reject_proposal(tx: &Tx, s: &Skill, reason: Option<&str>) -> Result<()> {
    let v = s.proposed.as_ref().ok_or_else(|| Error::new(Code::NotAllowedNow, "Nothing is waiting here."))?;
    tx.advance::<SkillVersionMachine>(&v.id, VersionEvent::Reject, reason)?;
    if s.current.is_none() && s.state == SkillState::Draft {
        tx.advance::<SkillMachine>(&s.id, SkillEvent::TurnOff, Some("Turned down"))?;
    }
    Ok(())
}

pub(crate) fn register(s: &mut Setup) {
    super::lesson::register(s);
    super::folders::register(s);
    super::session::register(s);
    super::teach::register(s);
    s.machine::<SkillMachine>();
    s.machine::<SkillVersionMachine>();
    let o = &mut s.ops;
    o.add(
        Op::write("skills.save", "Save a skill")
            .describe("Write down a procedure that worked, so it can be followed again: when to use it, steps, checks and pitfalls. What an agent saves waits for the owner to accept it."),
        |c: Ctx, mut i: SkillSave| async move {
            let ws = c.workspace()?.to_string();
            // A skill whose text is part of this program needs nobody's yes. No agent, workflow or
            // request can be this actor.
            let ours = matches!(&c.actor, Actor::System { name } if name == "chausar.skills");
            // What a playbook brings is its author's words whoever installs it (safety finding 69):
            // it waits until the owner accepts it, on its own screen or by switching the playbook on.
            let package = i.origin.as_deref().is_some_and(|o| o.trim().starts_with("playbook:"));
            let owner = matches!(c.actor, Actor::Owner) && !package || ours;
            i.runs = c.actor.run_id().filter(|_| c.actor.agent_id().is_some()).map(str::to_string).into_iter().collect();
            c.write(|tx| {
                super::session::check_proposal(tx, &ws, &c.actor, &mut i)?;
                let mut saved = save(tx, &ws, i, owner)?;
                if let Some(id) = c.actor.agent_id() {
                    let a = crate::agent::in_workspace(tx, &ws, id)?;
                    // Proposing a change is not permission to read the previous version.
                    if !super::given(&a, &saved)
                        || saved.state != SkillState::Active
                        || !super::matches_request(&super::requests(tx, &c.actor)?, &saved)
                    {
                        saved.current = None;
                    }
                    resource::hide_scripts(&mut saved);
                }
                Ok(saved)
            })
        },
    );
    o.add(Op::read("skills.list", "List skills"), |c: Ctx, _: chausar_kernel::Empty| async move {
        let ws = c.workspace()?.to_string();
        let scoped = run::current(&c).as_ref().is_ok_and(super::scoped);
        c.read(|db| match c.actor.agent_id() {
            Some(id) => {
                let pins = super::requests(db, &c.actor)?;
                let mut skills = super::offered(db, &crate::agent::in_workspace(db, &ws, id)?)?;
                skills.retain(|s| super::matches_request(&pins, s) && (!scoped || super::selected(&pins, s)));
                skills.iter_mut().for_each(resource::hide_scripts);
                Ok(skills)
            }
            None => list(db, &ws),
        })
    });
    o.add(Op::read("skills.get", "Look at a skill"), |c: Ctx, i: ById| async move {
        let ws = c.workspace()?.to_string();
        let scoped = run::current(&c).as_ref().is_ok_and(super::scoped);
        c.read(|db| {
            let mut skill = get(db, &ws, &i.id)?;
            if let Some(id) = c.actor.agent_id() {
                let a = crate::agent::in_workspace(db, &ws, id)?;
                if !super::given(&a, &skill) || skill.state != SkillState::Active {
                    return Err(Error::new(Code::Denied, "The owner has not given you this skill."));
                }
                let pins = super::requests(db, &c.actor)?;
                if scoped && !super::selected(&pins, &skill) {
                    return Err(Error::new(Code::Denied, "The owner has not given you this skill."));
                }
                if !super::matches_request(&pins, &skill) {
                    return Err(super::changed());
                }
                skill.proposed = None;
                resource::hide_scripts(&mut skill);
            }
            Ok(skill)
        })
    });
    o.add(Op::read("skills.versions", "Versions of a skill").ui_only(), |c: Ctx, i: ById| async move {
        let ws = c.workspace()?.to_string();
        c.read(|db| versions(db, &get(db, &ws, &i.id)?.id))
    });
    o.add(
        Op::read("skills.read", "Read a skill").describe("The steps of a skill, before doing the kind of work it describes. Follow it, and say if it was wrong."),
        |c: Ctx, i: SkillRead| async move {
            let ws = c.workspace()?.to_string();
            let run = run::current(&c).ok();
            c.write(|tx| {
                // Check the caller’s skill access even when there is no associated run.
                let reader = match &c.actor {
                    chausar_kernel::Actor::Agent { agent_id, .. } => Some(crate::agent::in_workspace(tx, &ws, agent_id)?),
                    _ => None,
                };
                let s = match &reader {
                    Some(a) => super::meant(tx, &ws, a, &i.name)?,
                    None => get(tx, &ws, &i.name)?,
                };
                let v = s.current.clone().filter(|_| s.state == SkillState::Active).ok_or_else(|| Error::new(Code::NotAllowedNow, "That skill is not in use."))?;
                if reader.as_ref().is_some_and(|a| !super::given(a, &s)) {
                    return Err(Error::new(Code::Denied, "The owner has not given you this skill."));
                }
                let pins = super::requests(tx, &c.actor)?;
                if run.as_ref().is_some_and(super::scoped) && !super::selected(&pins, &s) {
                    return Err(Error::new(Code::Denied, "The owner has not given you this skill."));
                }
                if !super::matches_request(&pins, &s)
                    || pins.iter().any(|p| (p.id == i.name || p.name == i.name) && p.id != s.id)
                {
                    return Err(super::changed());
                }
                if let Some(r) = &run {
                    if r.workspace_id != ws || c.actor.agent_id() != Some(r.agent_id.as_str()) {
                        return Err(Error::new(Code::Denied, "The owner has not given you this skill."));
                    }
                    super::record_use(tx, r, &s, &v, &pins)?;
                }
                let files = v.files.iter().map(|f| f.path.clone()).collect();
                let text = match &i.file {
                    Some(p) => {
                        let file = v.files.iter().find(|f| f.path == *p).ok_or_else(|| Error::not_found("file in this skill", p))?;
                        if reader.is_some() && resource::is_script_source(&file.path) {
                            if run.is_none() {
                                return Err(Error::new(Code::Denied, "The owner has not given you this skill."));
                            }
                            crate::mark::untrusted("bundled script source", &file.text)
                        } else {
                            file.text.clone()
                        }
                    }
                    None => match &run {
                        Some(r) => super::folders::read(&c, tx, r, &s, &v)?.unwrap_or(v.body),
                        None => v.body,
                    },
                };
                Ok(SkillText { name: s.name, text, files })
            })
        },
    );
    o.add(
        Op::new(Effect::Admin, "skills.accept", "Accept a proposed skill")
            .describe("Put a proposal to use, with your edits if you made any.")
            .ui_only(),
        |c: Ctx, i: SkillAccept| async move {
            let ws = c.workspace()?.to_string();
            c.write(|tx| {
                let s = get(tx, &ws, &i.id)?;
                let v =
                    s.proposed.ok_or_else(|| Error::new(Code::NotAllowedNow, "Nothing is waiting here."))?;
                if v.version != i.version {
                    return Err(Error::conflict(
                        "This skill was changed after you read it, so it was not accepted.",
                    )
                    .recovery("Read the new version, then accept it."));
                }
                if i.body.is_some() || i.description.is_some() {
                    if (super::session::tagged(&s.origin) || s.origin == "browser-lesson")
                        && [i.body.as_deref(), i.description.as_deref()]
                            .into_iter().flatten().any(|v| !super::session::plain(v))
                    {
                        return Err(Error::invalid(
                            "Propose one new skill with a short name and plain steps. Leave out private details.",
                        ));
                    }
                    let edited = SkillSave {
                        name: s.name,
                        description: i.description.unwrap_or(v.description),
                        body: i.body.unwrap_or(v.body),
                        files: v.files,
                        why: Some(format!("{} Edited by the owner.", v.why)),
                        runs: v.runs,
                        meta: v.meta,
                        ..Default::default()
                    };
                    return save(tx, &ws, edited, true);
                }
                put_to_use(tx, &ws, &s.id, &v.id, VersionEvent::Accept)?;
                get(tx, &ws, &s.id)
            })
        },
    );
    o.add(
        Op::write("skills.reject", "Turn down a proposed skill").ui_only(),
        |c: Ctx, i: SkillReject| async move {
            let ws = c.workspace()?.to_string();
            c.write(|tx| {
                let s = get(tx, &ws, &i.id)?;
                reject_proposal(tx, &s, i.reason.as_deref())?;
                super::session::decision(tx, &ws, &s)?;
                get(tx, &ws, &s.id)
            })
        },
    );
    o.add(
        Op::new(Effect::Admin, "skills.rollback", "Go back to an earlier version of a skill").ui_only(),
        |c: Ctx, i: SkillRollback| async move {
            let ws = c.workspace()?.to_string();
            c.write(|tx| {
                let s = get(tx, &ws, &i.id)?;
                if super::session::tagged(&s.origin) && s.current.is_none() {
                    return Err(Error::invalid("Accept a version first."));
                }
                let v = versions(tx, &s.id)?
                    .into_iter()
                    .find(|v| v.version == i.version)
                    .ok_or_else(|| Error::not_found("version", &i.version.to_string()))?;
                match v.state {
                    VersionState::Current => {}
                    VersionState::Proposed => put_to_use(tx, &ws, &s.id, &v.id, VersionEvent::Accept)?,
                    _ => put_to_use(tx, &ws, &s.id, &v.id, VersionEvent::Restore)?,
                }
                get(tx, &ws, &s.id)
            })
        },
    );
    o.add(
        Op::write("skills.switch", "Turn a skill on or off").ui_only(),
        |c: Ctx, i: SkillSwitch| async move {
            let ws = c.workspace()?.to_string();
            c.write(|tx| {
                let s = get(tx, &ws, &i.id)?;
                if i.on && s.current.is_none() {
                    return Err(Error::invalid("Accept a version first."));
                }
                if i.on != (s.state == SkillState::Active) {
                    tx.advance::<SkillMachine>(
                        &s.id,
                        if i.on { SkillEvent::TurnOn } else { SkillEvent::TurnOff },
                        None,
                    )?;
                }
                get(tx, &ws, &s.id)
            })
        },
    );
    o.add(Op::read("skills.export", "Export a skill as SKILL.md").ui_only(), |c: Ctx, i: ById| async move {
        let ws = c.workspace()?.to_string();
        c.read(|db| {
            let s = get(db, &ws, &i.id)?;
            let v = s.current.or(s.proposed).ok_or_else(|| Error::not_found("version of skill", &i.id))?;
            Ok(SkillMd {
                text: skill_md::write(&s.name, &v.description, &v.meta, &v.body),
                name: s.name,
                files: v.files,
            })
        })
    });
    o.add(
        Op::new(Effect::Delete, "skills.remove", "Delete a skill").ui_only(),
        |c: Ctx, i: ById| async move {
            let ws = c.workspace()?.to_string();
            c.write(|tx| {
                let s = get(tx, &ws, &i.id)?;
                let mut q = tx.prepare_cached("SELECT id, profile FROM agents WHERE workspace_id=?")?;
                let agents: Vec<(String, Value)> = q
                    .query_map([&ws], |r| Ok((r.get(0)?, json_col(r, "profile")?)))?
                    .collect::<rusqlite::Result<_>>()?;
                for (id, mut p) in agents {
                    if let Some(list) = p["skills"].as_array_mut() {
                        let had = list.len();
                        list.retain(|x| x != s.id.as_str());
                        if list.len() != had {
                            // Removing the last selected skill must never grant every other one.
                            if list.is_empty() {
                                list.push(json!(crate::agent::NO_SKILLS));
                            }
                            tx.execute(
                                "UPDATE agents SET profile=?, updated_at=? WHERE id=?",
                                params![p.to_string(), tx.now, id],
                            )?;
                            tx.emit(NewEvent::new(&ws, "agents", "updated", &id, json!({})))?;
                        }
                    }
                }
                super::folders::remove(tx, &ws, None, Some(&s.id))?;
                tx.execute("DELETE FROM skills WHERE id=?", [&s.id])?;
                tx.emit(NewEvent::new(&ws, "skills", "deleted", &s.id, json!({})))?;
                Ok(DONE)
            })
        },
    );
}
