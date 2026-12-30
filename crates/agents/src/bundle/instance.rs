//! Keep creation, capacity checks, folder allocation and machine transitions in this module.
//! Both the pause and the new profile commit with the rest of the owner's selection.

use crate::agent::{self, AgentCreate, AgentEvent, AgentMachine, Avatar};
use crate::skill::{self, SkillFile, SkillSave};
use chausar_kernel::{Autonomy, Result, Setup, Tx};
use chausar_server::transfer::instance::{InstanceAgents, Profile, Skill};
use std::sync::Arc;

pub(super) fn register(s: &mut Setup) {
    s.provide(Arc::new(InstanceAgents { safe: crate::redact::safe_to_share, add_agent, add_skill }));
}

fn add_agent(tx: &Tx, ws: &str, profile: &Profile, mut skills: Vec<String>) -> Result<(String, String)> {
    if skills.is_empty() {
        skills.push(agent::NO_SKILLS.into());
    }
    let mut name = agent::free_name(tx, ws, &profile.name)?;
    if name.chars().count() > 60 {
        name = agent::free_name(tx, ws, &profile.name.chars().take(54).collect::<String>())?;
    }
    let create = AgentCreate {
        name,
        role: Some(profile.role.clone()),
        description: Some(profile.description.clone()),
        instructions: Some(profile.instructions.clone()),
        personality: Some(profile.personality.clone()),
        avatar: Some(Avatar { icon: profile.icon.clone(), color: profile.color.clone() }),
        chat_color: profile.chat_color.clone(),
        autonomy: Some(Autonomy::Suggest),
        network: false,
        plan_first: Some(true),
        wait_for_ai: true,
        // An empty tool list grants all tools. Use the same restricted set as a text profile.
        tools: vec!["view.show".into()],
        skills,
        origin: Some("import".into()),
        ..Default::default()
    };
    let agent = agent::create(tx, ws, create, false)?;
    tx.advance::<AgentMachine>(&agent.id, AgentEvent::Pause, None)?;
    Ok((agent.id, agent.name))
}

fn add_skill(tx: &Tx, ws: &str, s: &Skill) -> Result<(String, String)> {
    // Leave room for a collision suffix. Slugging a long name again could remove it.
    let mut name = skill::free_name(tx, ws, &s.name)?;
    if name.chars().count() > 64 {
        name = skill::free_name(tx, ws, &s.name.chars().take(56).collect::<String>())?;
    }
    let draft = SkillSave {
        create_only: true,
        name,
        description: s.description.clone(),
        body: s.body.clone(),
        files: s.files.iter().map(|f| SkillFile { path: f.path.clone(), text: f.text.clone() }).collect(),
        origin: Some("import".into()),
        ..Default::default()
    };
    let skill = skill::save(tx, ws, draft, false)?;
    Ok((skill.id, skill.name))
}
