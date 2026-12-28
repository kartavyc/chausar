//! What changed for this reader. Notices never contain prompts, agent names,
//! task titles, reply previews or sign-in details.
mod agent_preferences;
pub(crate) use agent_preferences::apply_reader_levels;
mod preferences;

use chausar_kernel::people::agents::AgentLevel;
use chausar_kernel::{Actor, Code, Ctx, Empty, Ms, Op, Result, Setup};
use rusqlite::params;
use schemars::JsonSchema;
use serde::Serialize;

#[derive(Serialize, JsonSchema)]
struct WorkNotice {
    kind: String,
    revision: String,
    conversation_id: Option<String>,
    at: Ms,
}

fn list(c: &Ctx) -> Result<Vec<WorkNotice>> {
    if !matches!(c.actor, Actor::Owner | Actor::Person { .. }) {
        return Err(chausar_kernel::people::nothing_here());
    }
    let ws = c.workspace()?;
    let now = c.k.now();
    let since = now - 86_400_000;
    c.read(|db| {
        let snapshot = db.unchecked_transaction()?;
        let device = crate::conversation::read_key(c, &snapshot)?;
        let assigned = if let Actor::Person { device_id, .. } = &c.actor {
            c.k.scope_in(&snapshot, device_id, ws)?.is_some()
        } else {
            false
        };
        let member = agent_preferences::member_key(c, device.as_deref());
        let sql = include_str!("notices/list.sql").replace("{open}", super::OPEN);
        let mut q = snapshot.prepare_cached(&sql)?;
        let mut rows = q.query(params![ws, device, since, now, member])?;
        let mut out = Vec::new();
        'notice: while let Some(row) = rows.next()? {
            let mut notice = WorkNotice {
                kind: row.get(0)?,
                revision: row.get(1)?,
                conversation_id: row.get(2)?,
                at: row.get(3)?,
            };
            if let Some(id) = &notice.conversation_id {
                // Model-client chats and any old branches belong to their own delivery path.
                if crate::queue::openai::private_chat(&snapshot, id)? {
                    continue;
                }
                if assigned && !can_read(c, &snapshot, ws, id)? {
                    continue;
                }
            }
            if assigned {
                // An aggregate must not reveal that work exists beyond the reader's grants.
                for id in serde_json::from_str::<Vec<String>>(&row.get::<_, String>(6)?)? {
                    if !can_read(c, &snapshot, ws, &id)? {
                        continue 'notice;
                    }
                }
            }
            let review: Option<String> = row.get(4)?;
            if let Some(id) = review
                && super::review::check(&snapshot, ws, &id)?.is_some()
            {
                notice.kind = "review".into();
            }
            let skip_finished: bool = row.get(5)?;
            if !skip_finished || notice.kind != "finished" {
                out.push(notice);
                if out.len() == 100 {
                    break;
                }
            }
        }
        Ok(out)
    })
}

fn can_read(c: &Ctx, db: &rusqlite::Connection, ws: &str, id: &str) -> Result<bool> {
    match c.k.check_agent_access(db, &c.actor, ws, id, AgentLevel::View) {
        Ok(()) => Ok(true),
        Err(error) if matches!(error.code, Code::NotFound | Code::Denied) => Ok(false),
        Err(error) => Err(error),
    }
}

pub(super) fn register(s: &mut Setup) {
    agent_preferences::register(s);
    preferences::register(s);
    s.provide(std::sync::Arc::new(super::sign_in_notices::NOTICES));
    s.ops.add(
        Op::read("runs.notices", "Check for agent work updates").ui_only(),
        |c: Ctx, _: Empty| async move { list(&c) },
    );
}
