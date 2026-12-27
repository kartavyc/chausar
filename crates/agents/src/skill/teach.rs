//! Teaching is a deliberate owner edit. A completed reply identifies where the owner
//! is working, but none of its contents, inputs or attachments become instructions.
use super::{Skill, SkillSave, SkillState, get, save, slug};
use crate::{agent, redact};
use chausar_kernel::{Actor, ById, Code, Ctx, Effect, Error, NewEvent, Op, Result, Setup, base, new_id};
use rusqlite::{Connection, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum LearningLevel {
    Off,
    Manual,
    Suggest,
}

pub(crate) fn level(settings: &Value) -> LearningLevel {
    match settings.get("learning") {
        None | Some(Value::Bool(true)) => LearningLevel::Suggest,
        Some(Value::String(s)) if s == "manual" => LearningLevel::Manual,
        _ => LearningLevel::Off,
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SetLearning {
    level: LearningLevel,
    expected: LearningLevel,
}

fn owner(c: &Ctx) -> Result<&str> {
    if c.actor != Actor::Owner {
        return Err(Error::new(Code::Denied, "Only the owner can teach from replies or change learning."));
    }
    c.workspace()
}

fn set_level(c: &Ctx, i: SetLearning) -> Result<base::Workspace> {
    let ws = owner(c)?;
    c.write(|tx| {
        let mut w = base::workspace(tx, ws)?;
        if level(&w.settings) != i.expected {
            return Err(Error::conflict("Learning changed. Check the current setting and try again."));
        }
        if i.expected == i.level {
            return Ok(w);
        }
        w.settings["learning"] = match i.level {
            LearningLevel::Off => json!(false),
            LearningLevel::Manual => json!("manual"),
            LearningLevel::Suggest => json!(true),
        };
        // Even a quick off/on must invalidate an in-flight review. Never backfill
        // the interval when reviews were disabled.
        w.settings["learning_revision"] = json!(new_id("learn"));
        tx.execute(
            "UPDATE conversations SET learned_upto=coalesce((SELECT max(seq) FROM messages
            WHERE conversation_id=conversations.id),0) WHERE workspace_id=?",
            [ws],
        )?;
        tx.execute(
            "UPDATE workspaces SET settings=?,updated_at=? WHERE id=?",
            params![w.settings.to_string(), tx.now, ws],
        )?;
        tx.emit(NewEvent::new(ws, "workspaces", "updated", ws, json!({})))?;
        base::workspace(tx, ws)
    })
}

#[derive(Serialize, JsonSchema)]
struct LessonHint {
    message_id: String,
    used: Vec<String>,
    proposed: Vec<String>,
}

// Only the final, successful answer to the owner in a regular one-to-one chat.
// In particular, copied turns and imported transcripts have no matching local run.
fn hints(db: &Connection, ws: &str, conversation: &str, message: Option<&str>) -> Result<Vec<LessonHint>> {
    if level(&base::workspace(db, ws)?.settings) == LearningLevel::Off {
        return Ok(Vec::new());
    }
    let mut q = db.prepare_cached(
        "SELECT m.id,r.id FROM conversations c JOIN runs r ON r.conversation_id=c.id
         JOIN messages m ON m.run_id=r.id AND m.conversation_id=c.id
         WHERE c.workspace_id=?1 AND c.id=?2 AND c.kind='direct' AND c.state='open'
         AND c.origin!='history_import' AND r.workspace_id=?1 AND m.workspace_id=?1
         AND r.kind='chat' AND r.state='done' AND json_extract(r.actor,'$.kind')='owner'
         AND r.parent_run_id IS NULL AND r.task_id IS NULL
         AND m.agent_id=r.agent_id AND m.sender='agent' AND m.state='complete'
         AND m.turn=r.turn AND m.edited_at IS NULL AND trim(m.text)!=''
         AND (?3 IS NULL OR m.id=?3)
         AND m.seq=(SELECT max(seq) FROM messages WHERE run_id=r.id AND sender='agent')
         AND EXISTS(SELECT 1 FROM run_inputs i JOIN messages h ON h.id=i.ref
             WHERE i.run_id=r.id AND i.kind='message' AND i.turn IS NOT NULL
             AND h.sender='owner' AND h.conversation_id=c.id AND h.state='complete')
         ORDER BY m.seq DESC LIMIT 200",
    )?;
    let mut by_run = std::collections::BTreeMap::new();
    for row in q.query_map(params![ws, conversation, message], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
    })? {
        let (message_id, run) = row?;
        by_run.insert(run, LessonHint { message_id, used: vec![], proposed: vec![] });
    }
    if by_run.is_empty() {
        return Ok(vec![]);
    }
    let mut used = db.prepare_cached(
        "SELECT u.run_id,u.skill_id FROM skill_uses u JOIN runs r ON r.id=u.run_id
        WHERE r.workspace_id=? AND r.conversation_id=?",
    )?;
    for row in used.query_map([ws, conversation], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
        let (run, id) = row?;
        if let Some(h) = by_run.get_mut(&run) {
            h.used.push(id);
        }
    }
    let mut proposals = db.prepare_cached(
        "SELECT v.skill_id,j.value FROM skill_versions v,json_each(v.runs) j
        WHERE v.workspace_id=? AND v.state='proposed'",
    )?;
    for row in proposals.query_map([ws], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
        let (skill, run) = row?;
        if let Some(h) = by_run.get_mut(&run) {
            h.proposed.push(skill);
        }
    }
    Ok(by_run.into_values().collect())
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct TeachCorrection {
    conversation_id: String,
    message_id: String,
    rule: String,
    target: LessonTarget,
}

#[derive(Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum LessonTarget {
    New { name: String, description: String },
    Update { id: String, version: u32 },
}

pub(super) fn local(s: &Skill) -> bool {
    (matches!(s.origin.as_str(), "owner" | "browser-lesson" | "learned") || s.origin.starts_with("agent:"))
        && s.state == SkillState::Active
        && s.current.is_some()
        && s.proposed.is_none()
}

pub(super) fn clean(text: &str) -> bool {
    !text.trim().is_empty()
        && !["{{", "{%", "{#", "PRIVATE KEY-----", "[redacted]"].iter().any(|s| text.contains(s))
        && !text.chars().any(|c| c.is_control() && !matches!(c, '\n' | '\t'))
        && redact::text(text) == text
}

fn teach(c: &Ctx, i: TeachCorrection) -> Result<Skill> {
    let ws = owner(c)?;
    if !clean(&i.rule) || i.rule.chars().count() > 2000 {
        return Err(Error::invalid("Write a short correction without passwords, keys or templates."));
    }
    c.write(|tx| {
        if hints(tx, ws, &i.conversation_id, Some(&i.message_id))?.is_empty() {
            return Err(Error::conflict("This reply is no longer available for teaching."));
        }
        let agent_id: String =
            tx.query_row("SELECT agent_id FROM messages WHERE id=?", [&i.message_id], |r| r.get(0))?;
        let a = agent::in_workspace(tx, ws, &agent_id)?;
        if a.hidden || a.state != agent::AgentState::Active {
            return Err(Error::conflict("This reply is no longer available for teaching."));
        }
        let rule = i.rule.trim();
        let input = correction(tx, ws, i.target, rule)?;
        save(tx, ws, input, true)
    })
}

fn correction(tx: &Connection, ws: &str, target: LessonTarget, rule: &str) -> Result<SkillSave> {
    Ok(match target {
        LessonTarget::New { name, description } => {
            if !clean(&name)
                || slug(&name).is_empty()
                || name.chars().count() > 64
                || !clean(&description)
                || description.chars().count() > 500
            {
                return Err(Error::invalid(
                    "Give the skill a short name and say when to use it. Leave out private details.",
                ));
            }
            let exists: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM skills WHERE workspace_id=? AND name=?)",
                params![ws, slug(&name)],
                |r| r.get(0),
            )?;
            if exists {
                return Err(Error::conflict(
                    "That skill name already exists. Choose another name or review the existing skill.",
                ));
            }
            SkillSave { name, description, body: rule.to_string(), ..Default::default() }
        }
        LessonTarget::Update { id, version } => {
            let s = get(tx, ws, &id)?;
            let v=s.current.as_ref().filter(|v| s.id==id && local(&s) && v.version==version)
                    .ok_or_else(|| Error::conflict("The skill changed or has a pending suggestion. Review it before adding this correction."))?;
            if v.body.trim() == rule || v.body.ends_with(&format!("\n\n{rule}")) {
                return Err(Error::conflict("That correction is already in the skill."));
            }
            SkillSave {
                id: Some(s.id),
                name: s.name,
                description: v.description.clone(),
                body: format!("{}\n\n{rule}", v.body),
                files: v.files.clone(),
                meta: v.meta.clone(),
                ..Default::default()
            }
        }
    })
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::new(Effect::Admin, "skills.set_learning", "Change how this workspace learns").ui_only(),
        |c: Ctx, i: SetLearning| async move { set_level(&c, i) },
    );
    s.ops.add(
        Op::read("skills.lessons", "Find replies you can teach from").ui_only(),
        |c: Ctx, i: ById| async move {
            let ws = owner(&c)?;
            c.read(|db| hints(db, ws, &i.id, None))
        },
    );
    s.ops.add(
        Op::new(Effect::Admin, "skills.teach", "Save a correction for future work").ui_only(),
        |c: Ctx, i: TeachCorrection| async move { teach(&c, i) },
    );
}

// The background reviewer gets names only for local skills actually read on
// these runs. An intervening edit or proposal keeps its place.
type Used = std::collections::BTreeMap<String, String>;
pub(crate) fn used(db: &Connection, ws: &str, runs: &[crate::run::Run]) -> Result<Used> {
    let mut used = Used::new();
    let mut query = db.prepare_cached(
        "SELECT s.id,u.version FROM skill_uses u JOIN skills s ON s.id=u.skill_id
        WHERE u.run_id=? AND s.workspace_id=?",
    )?;
    for r in runs {
        for row in
            query.query_map([&r.id, ws], |row| Ok((row.get::<_, String>(0)?, row.get::<_, u32>(1)?)))?
        {
            let (id, version) = row?;
            let skill = get(db, ws, &id)?;
            if local(&skill)
                && let Some(v) = skill.current
                && v.version == version
            {
                used.insert(skill.name, v.id);
            }
        }
    }
    Ok(used)
}

pub(crate) fn revision(
    db: &Connection,
    ws: &str,
    known: &Used,
    mut proposed: SkillSave,
) -> Result<Option<SkillSave>> {
    if !clean(&proposed.name)
        || !clean(&proposed.description)
        || !clean(&proposed.body)
        || proposed.why.as_deref().is_some_and(|s| !s.is_empty() && !clean(s))
    {
        return Ok(None);
    }
    let name = slug(&proposed.name);
    let current = match get(db, ws, &name) {
        Ok(s) => s,
        Err(e) if e.code == Code::NotFound && !known.contains_key(&name) => return Ok(Some(proposed)),
        Err(e) if e.code == Code::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    if !local(&current) {
        return Ok(None);
    }
    let Some(v) = current.current.filter(|v| known.get(&name) == Some(&v.id)) else {
        return Ok(None);
    };
    if v.body.contains(proposed.body.trim()) {
        return Ok(None);
    }
    proposed.id = Some(current.id);
    proposed.description = v.description;
    proposed.body = format!("{}\n\n{}", v.body, proposed.body.trim());
    proposed.files = v.files;
    proposed.meta = v.meta;
    Ok(Some(proposed))
}
