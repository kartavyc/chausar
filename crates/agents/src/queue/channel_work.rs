//! Shared channel work awaiting capacity, whether it already has a run or is still a message.

use super::{QueueState, handoff, list, requesters, speakers, unavailable_reason};
use crate::agent::{Agent, AgentState};
use crate::conversation::{self, limits};
use crate::{access, run, task};
use chausar_kernel::people::agents::AgentLevel;
use chausar_kernel::{Actor, Code, Ctx, Result, Role};
use rusqlite::{Connection, OptionalExtension};
use std::collections::HashMap;

pub(crate) fn apply(c: &Ctx, db: &Connection, ws: &str, agents: &mut [Agent]) -> Result<()> {
    if !matches!(c.actor, Actor::Owner | Actor::Person { role: Role::Member, .. }) {
        return Ok(());
    }
    let snapshot = db.unchecked_transaction()?;
    let reader = Reader { c, db: &snapshot, ws };
    if let Actor::Person { device_id, .. } = &c.actor
        && !reader.device_can_write(device_id)?
    {
        return Ok(());
    }
    let mut counts = HashMap::new();
    reader.runs(&mut counts)?;
    reader.messages(&mut counts)?;
    for a in agents.iter_mut().filter(|a| !a.hidden && a.state == AgentState::Active) {
        a.queued_channel_work = counts.remove(&a.id);
    }
    Ok(())
}

struct Reader<'a> {
    c: &'a Ctx,
    db: &'a Connection,
    ws: &'a str,
}

impl Reader<'_> {
    fn device_can_write(&self, device: &str) -> Result<bool> {
        self.c.k.db().member_can_write_in(self.db, device, self.ws)
    }

    fn can_assign(&self, actor: &Actor, id: &str) -> bool {
        self.c.k.check_agent_access(self.db, actor, self.ws, id, AgentLevel::Chat).is_ok()
    }

    fn visible(&self, id: &str) -> Result<bool> {
        Ok(self.can_assign(&self.c.actor, id) && self.c.k.reader_can_see(self.db, &self.c.actor, id)?)
    }

    fn requesters_can_assign(&self, requesters: &[String], id: &str) -> Result<bool> {
        for device in requesters {
            let actor = Actor::Person { device_id: device.clone(), role: Role::Member };
            if !self.device_can_write(device)? || !self.can_assign(&actor, id) {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn source_visible(&self, id: &str) -> Result<bool> {
        let state: Option<String> = self
            .db
            .prepare_cached("SELECT state FROM runs WHERE workspace_id=? AND id=?")?
            .query_row([self.ws, id], |r| r.get(0))
            .optional()?;
        Ok(state.is_some_and(|s| s != run::RunState::Stopped.as_str()) && self.visible(id)?)
    }

    fn runs(&self, counts: &mut HashMap<String, u32>) -> Result<()> {
        'queued: for (id, chat, room) in limits::queued_runs(self.db, self.ws)? {
            if !self.visible(&room)? || (chat != room && !self.visible(&chat)?) || !self.visible(&id)? {
                continue;
            }
            let run = run::get(self.db, &id)?;
            if !self.requesters_can_assign(&access::of_run(self.db, &id)?, &id)? {
                continue;
            }
            let requester = match &run.actor {
                Actor::Agent { run_id, .. } => Some(run_id.as_str()),
                _ => None,
            };
            for source in [run.parent_run_id.as_deref(), Some(run.root_run_id.as_str()), requester]
                .into_iter()
                .flatten()
                .filter(|source| *source != id.as_str())
            {
                if !self.source_visible(source)? {
                    continue 'queued;
                }
            }
            if let Some(task) = &run.task_id {
                if !self.visible(task)? || !task::needs_met(self.db, task)? {
                    continue;
                }
                let t = task::get(self.db, task)?;
                if t.state != task::TaskState::Working || t.run_id.as_ref() != Some(&id) {
                    continue;
                }
                if let Some(parent) = &t.parent_run_id
                    && !self.source_visible(parent)?
                {
                    continue;
                }
            }
            *counts.entry(run.agent_id).or_default() += 1;
        }
        Ok(())
    }

    fn messages(&self, counts: &mut HashMap<String, u32>) -> Result<()> {
        let mut q = self.db.prepare_cached(
            "SELECT DISTINCT c.id FROM queued_messages m
             JOIN conversations c ON c.id=m.conversation_id AND c.workspace_id=m.workspace_id
             JOIN conversations root ON root.id=coalesce(c.channel_id,c.id) AND root.state<>'archived'
             WHERE m.workspace_id=? AND m.state='waiting' AND c.state='open'
               AND c.kind='group' AND c.parent_id IS NULL AND c.origin<>'history_import'",
        )?;
        let rooms = q.query_map([self.ws], |r| r.get::<_, String>(0))?;
        for room in rooms {
            let room = room?;
            if !self.visible(&room)? {
                continue;
            }
            let chat = conversation::get(self.db, &room)?;
            for m in list(self.db, &room)?.into_iter().filter(|m| m.state == QueueState::Waiting) {
                if let Some(Actor::Agent { run_id, .. }) = &m.actor
                    && !self.source_visible(run_id)?
                {
                    continue;
                }
                if !self.requesters_can_assign(&requesters(self.db, &m)?, &room)? {
                    continue;
                }
                let recipients = if m.reason == handoff::LIMIT {
                    if !handoff::held_eligible(
                        self.db,
                        &chat,
                        &m,
                        |d| self.device_can_write(d),
                        |p, a| self.requesters_can_assign(p, a),
                    )? {
                        continue;
                    }
                    m.to
                } else {
                    // An explicit tool choice is only valid in a direct chat.
                    if unavailable_reason(self.db, &chat, &m, || m.requested_tool.is_some())?.is_some() {
                        continue;
                    }
                    match speakers(self.db, &chat, &m.text, &m.to, m.reply_to.as_deref(), m.sender.agent_id())
                    {
                        Ok(recipients) => recipients,
                        Err(e) if e.code == Code::Conflict => continue,
                        Err(e) => return Err(e),
                    }
                };
                for agent in recipients {
                    if self.can_assign(&self.c.actor, &agent) {
                        *counts.entry(agent).or_default() += 1;
                    }
                }
            }
        }
        Ok(())
    }
}
