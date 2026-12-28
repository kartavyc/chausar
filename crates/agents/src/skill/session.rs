//! A teaching chat can draft one new skill. The usual owner review puts it into use.
use super::{Skill, SkillSave, SkillState, get, ops::reject_proposal, save, slug, teach};
use crate::{agent, conversation as chat, run};
use chausar_kernel::{Actor, ById, Code, Ctx, DONE, Error, Op, Result, Setup, Tx};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

const PREFIX: &str = "skill-teaching:";
pub(crate) const TOOL: &str = "skills.save";
pub(crate) const INSTRUCTIONS: &str = "This is a skill teaching session. Help the owner describe a reusable procedure. Ask about missing steps, checks and when to stop. Do not carry out the procedure. When the owner asks for a proposal, use skills.save to propose one new skill with a short name, purpose and steps. Leave out personal details, credentials and template expressions. The owner reviews the proposal separately.";
const CLOSED: &str = "This teaching session has ended.";

pub(crate) fn tagged(origin: &str) -> bool {
    origin.trim().starts_with(PREFIX)
}

fn tag(id: &str) -> String {
    format!("{PREFIX}{id}")
}

#[derive(Serialize, JsonSchema)]
struct SkillTeachingSession {
    id: String,
    proposal_id: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct StartSkillTeaching {
    agent_id: String,
    title: String,
}

fn owner(c: &Ctx) -> Result<&str> {
    if c.actor != Actor::Owner {
        return Err(Error::new(Code::Denied, "Only the owner can manage skill teaching sessions."));
    }
    c.workspace()
}

fn skill_id(db: &Connection, ws: &str, chat: &str) -> Result<Option<String>> {
    Ok(db
        .query_row("SELECT id FROM skills WHERE workspace_id=? AND origin=?", params![ws, tag(chat)], |r| {
            r.get(0)
        })
        .optional()?)
}

fn existing(db: &Connection, ws: &str, agent: &str) -> Result<Option<SkillTeachingSession>> {
    let id: Option<String> = db
        .query_row(
            "SELECT id FROM conversations WHERE workspace_id=? AND origin=? AND state!='archived'",
            params![ws, tag(agent)],
            |r| r.get(0),
        )
        .optional()?;
    id.map(|id| Ok(SkillTeachingSession { proposal_id: skill_id(db, ws, &id)?, id })).transpose()
}

fn teaching_chat(db: &Connection, ws: &str, id: &str) -> Result<Option<(String, bool)>> {
    Ok(db.prepare_cached(
        "SELECT origin,state='archived' FROM conversations WHERE id=? AND workspace_id=? AND origin GLOB ?",
    )?.query_row(params![id, ws, format!("{PREFIX}*")], |r| Ok((r.get(0)?, r.get(1)?))).optional()?)
}

pub(crate) fn check_chat(origin: &str, archived: bool, owner: bool) -> Result<()> {
    if tagged(origin) && !owner {
        return Err(Error::new(Code::Denied, "Only the owner can manage skill teaching sessions."));
    }
    if tagged(origin) && archived {
        return Err(Error::new(Code::NotAllowedNow, "This teaching session has ended."));
    }
    Ok(())
}

pub(crate) fn resume(tx: &Tx, run: &run::Run, owner: bool) -> Result<()> {
    if let Some((origin, archived)) = teaching_chat(tx, &run.workspace_id, &run.conversation_id)? {
        check_chat(&origin, archived, owner)?;
    }
    Ok(())
}

pub(crate) fn limits(tx: &Tx, ws: &str, n: &run::NewRun) -> Result<bool> {
    let Some((origin, archived)) = teaching_chat(tx, ws, &n.conversation_id)? else { return Ok(false) };
    check_chat(&origin, archived, n.actor == Actor::Owner)?;
    if origin != tag(&n.agent_id)
        || n.kind != run::RunKind::Chat
        || n.parent_run_id.is_some()
        || n.task_id.is_some()
    {
        return Err(Error::new(Code::NotAllowedNow, CLOSED));
    }
    Ok(true)
}

pub(super) fn check_proposal(tx: &Tx, ws: &str, actor: &Actor, i: &mut SkillSave) -> Result<()> {
    if i.origin.as_deref().is_some_and(tagged) {
        return Err(Error::invalid("Choose a different skill origin."));
    }
    let Actor::Agent { agent_id, run_id } = actor else { return Ok(()) };
    let c: Option<(String, bool)> = tx
        .query_row(
            "SELECT c.id,c.state='open' AND r.state IN ('working','waiting','blocked','checking')
         FROM runs r JOIN conversations c ON c.id=r.conversation_id
         WHERE r.id=? AND r.agent_id=? AND r.workspace_id=? AND c.workspace_id=?
           AND c.origin GLOB 'skill-teaching:*'",
            params![run_id, agent_id, ws, ws],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let Some((id, live)) = c else { return Ok(()) };
    let agent = agent::in_workspace(tx, ws, agent_id)?;
    if !live || agent.hidden || agent.state != agent::AgentState::Active {
        return Err(Error::new(Code::NotAllowedNow, CLOSED));
    }
    if skill_id(tx, ws, &id)?.is_some() {
        return Err(Error::conflict("This teaching session already has a proposal."));
    }
    if i.id.is_some()
        || i.expected_version.is_some()
        || i.skill_md.is_some()
        || !i.files.is_empty()
        || slug(&i.name).is_empty()
        || i.name.chars().count() > 64
        || i.description.chars().count() > 500
        || i.body.chars().count() > 12_000
        || !teach::clean(&i.name)
        || !teach::clean(&i.description)
        || !teach::clean(&i.body)
        || i.why
            .as_deref()
            .is_some_and(|why| !why.is_empty() && (!teach::clean(why) || why.chars().count() > 500))
    {
        return Err(Error::invalid(
            "Propose one new skill with a short name and plain steps. Leave out private details.",
        ));
    }
    i.create_only = true;
    i.origin = Some(tag(&id));
    Ok(())
}

fn close(tx: &Tx, ws: &str, id: &str) -> Result<()> {
    let c = chat::in_workspace(tx, ws, id)?;
    if tagged(&c.origin) && c.state != chat::ConversationState::Archived {
        tx.advance::<chat::ConversationMachine>(id, chat::ConversationEvent::Archive, None)?;
        run::stop_conversation(tx, id, CLOSED)?;
    }
    Ok(())
}

pub(super) fn decision(tx: &Tx, ws: &str, skill: &Skill) -> Result<()> {
    if let Some(id) = skill.origin.strip_prefix(PREFIX)
        && tx
            .prepare_cached("SELECT 1 FROM conversations WHERE id=? AND workspace_id=?")?
            .exists(params![id, ws])?
    {
        close(tx, ws, id)?;
    }
    Ok(())
}

pub(super) fn protect_pending(tx: &Tx, ws: &str, id: &str, origin: &str) -> Result<()> {
    if tagged(origin) {
        let s = get(tx, ws, id)?;
        if s.state == SkillState::Draft && s.proposed.is_some() {
            return Err(Error::conflict("Review the teaching proposal before changing this skill."));
        }
    }
    Ok(())
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("skills.teaching_session", "Find an unfinished skill lesson").ui_only(),
        |c: Ctx, i: ById| async move {
            let ws = owner(&c)?;
            c.read(|db| existing(db, ws, &i.id))
        },
    );
    s.ops.add(
        Op::write("skills.start_teaching", "Start a skill teaching session").ui_only(),
        |c: Ctx, i: StartSkillTeaching| async move {
            let ws = owner(&c)?;
            c.write(|tx| {
                let agent = agent::in_workspace(tx, ws, &i.agent_id)?;
                if agent.hidden || agent.state != agent::AgentState::Active {
                    return Err(Error::new(Code::NotAllowedNow, "Choose an active agent for this lesson."));
                }
                if let Some(session) = existing(tx, ws, &agent.id)? {
                    return Ok(session);
                }
                let id = chat::insert(
                    tx,
                    ws,
                    chat::New {
                        title: crate::types::brief(&i.title, 120),
                        kind: chat::ConversationKind::Work,
                        agent_ids: std::slice::from_ref(&agent.id),
                        about: None,
                        parent: None,
                        origin: tag(&agent.id),
                    },
                )?;
                Ok(SkillTeachingSession { id, proposal_id: None })
            })
        },
    );
    s.ops.add(
        Op::write("skills.cancel_teaching", "Cancel a skill teaching session").ui_only(),
        |c: Ctx, i: ById| async move {
            let ws = owner(&c)?;
            c.write(|tx| {
                let chat = chat::in_workspace(tx, ws, &i.id)?;
                if !tagged(&chat.origin) {
                    return Err(Error::not_found("teaching session", &i.id));
                }
                if chat.state != chat::ConversationState::Archived
                    && let Some(id) = skill_id(tx, ws, &i.id)?
                {
                    let skill = get(tx, ws, &id)?;
                    if skill.proposed.is_some() {
                        reject_proposal(tx, &skill, None)?;
                    }
                }
                close(tx, ws, &i.id)?;
                Ok(DONE)
            })
        },
    );
}
