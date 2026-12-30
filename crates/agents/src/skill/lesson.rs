//! An owner's demonstration goes through the same editable proposal and
//! version review as a learned skill. It cannot replace another skill.
use super::{SkillSave, save, slug};
use chausar_kernel::{Actor, Code, Ctx, Error, Op, Setup};
use rusqlite::params;
use schemars::JsonSchema;
use serde::Deserialize;

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SkillLesson {
    name: String,
    description: String,
    body: String,
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::write("skills.propose_lesson", "Review a browser lesson as a new skill").ui_only(),
        |c: Ctx, i: SkillLesson| async move {
            if c.actor != Actor::Owner {
                return Err(Error::new(Code::Denied, "Only the owner can teach a browser lesson."));
            }
            let ws = c.workspace()?;
            if i.name.chars().count() > 64
                || i.body.chars().count() > 12_000
                || [&i.name, &i.description, &i.body]
                    .into_iter()
                    .any(|v| v.contains("{{") || v.contains("{%") || v.contains("{#"))
            {
                return Err(Error::invalid(
                    "Use a short lesson name and plain instructions without templates.",
                ));
            }
            if [&i.name, &i.description, &i.body].into_iter().any(|v| !super::session::plain(v)) {
                return Err(Error::invalid(
                    "Propose one new skill with a short name and plain steps. Leave out private details.",
                ));
            }
            let name = slug(&i.name);
            c.write(|tx| {
                let exists: bool = tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM skills WHERE workspace_id=? AND name=?)",
                    params![ws, name],
                    |r| r.get(0),
                )?;
                if exists {
                    return Err(Error::conflict(
                        "That skill name already exists. Choose another name or review the existing skill.",
                    ));
                }
                save(
                    tx,
                    ws,
                    SkillSave {
                        name,
                        description: i.description,
                        body: i.body,
                        origin: Some("browser-lesson".to_string()),
                        ..Default::default()
                    },
                    false,
                )
            })
        },
    );
}
