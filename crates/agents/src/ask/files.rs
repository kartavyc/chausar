//! Resolve the selected Inbox attachments only for the original question's
//! first turn. File text never enters run_inputs, step output or an approval.
use super::{Ask, binding};
use crate::agent::{self, AgentState};
use crate::conversation::{self, ConversationKind, ConversationState};
use crate::run::{self, Run, RunKind};
use chausar_kernel::inbox_files::{InboxFiles, WorkflowFiles};
use chausar_kernel::{Actor, Ctx, Result, policy};
use chausar_providers::runtime::{Input, PromptGuard};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::Value;
use std::sync::Arc;

fn resolve(c: &Ctx, db: &Connection) -> Result<Option<Value>> {
    let Actor::Agent { agent_id, run_id } = &c.actor else { return Ok(None) };
    let ws = c.workspace()?;
    if c.cancel.is_cancelled()
        || !run::holds(db, run_id, 1)?
        || chausar_kernel::hold::is_held(db, ws)?
        || !crate::access::of_run(db, run_id)?.is_empty()
    {
        return Ok(None);
    }
    let run = run::in_workspace(db, ws, run_id)?;
    let Actor::Workflow { run_id: workflow_run, .. } = &run.actor else { return Ok(None) };
    if run.agent_id != *agent_id
        || run.kind != RunKind::Ask
        || run.parent_run_id.is_some()
        || run.root_run_id != run.id
        || run.task_id.is_some()
        || run.tools.is_some()
    {
        return Ok(None);
    }
    let Some((key, fingerprint)) = db
        .query_row(
            "SELECT r.key,i.ref FROM runs r JOIN run_inputs i ON i.run_id=r.id
         WHERE r.workspace_id=? AND r.id=? AND r.key LIKE 'wf:%' AND i.turn=1 AND i.ref LIKE 'ask-v1:%'
         ORDER BY i.id LIMIT 1",
            params![ws, run_id],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
        )
        .optional()?
    else {
        return Ok(None);
    };
    let Some(workflow) = c.k.ext::<WorkflowFiles>() else { return Ok(None) };
    let Some(selection) = (workflow.0)(db, ws, &run.actor, run_id, &key)? else { return Ok(None) };
    let actor = c.clone().with_actor(run.actor.clone());
    let request: Ask = serde_json::from_value(selection.request.clone())?;
    let chat = conversation::in_workspace(db, ws, &run.conversation_id)?;
    let a = agent::in_workspace(db, ws, agent_id)?;
    let target = match request.agent_id.as_deref().filter(|s| !s.is_empty()) {
        Some(who) => agent::find(db, ws, who)?.id,
        None => agent::lead_id(db, ws)?.unwrap_or_default(),
    };
    if a.state != AgentState::Active
        || a.hidden
        || target != *agent_id
        || chat.kind != ConversationKind::Work
        || chat.state != ConversationState::Open
        || chat.parent_id.is_some()
        || chat.channel_id.is_some()
        || chat.agent_ids.as_slice() != std::slice::from_ref(agent_id)
        || chat.about.is_none()
        || chat.about != request.about
        || request.conversation_id.is_some()
        || request.key.as_ref() != Some(&key)
        || binding(&actor, agent_id, &request, &run.tools, false)? != fingerprint
        || !crate::toolbox::profile_allows(&a.profile.tools, "inbox.thread")
        || !policy::unrestricted_read(c, db, "inbox.thread")?
        || !policy::unrestricted_read(&actor, db, "inbox.thread")?
    {
        return Ok(None);
    }
    let Some(inbox) = c.k.ext::<InboxFiles>() else { return Ok(None) };
    (inbox.0)(db, ws, workflow_run, &selection)
}

pub(crate) fn deliver(c: &Ctx, run: &Run, guard: &mut Option<PromptGuard>) -> Option<Input> {
    if run.turn != 1
        || run.kind != RunKind::Ask
        || run.tools.is_some()
        || !matches!(&run.actor, Actor::Workflow { workflow_id, .. } if workflow_id.starts_with("wfl_"))
    {
        return None;
    }
    let ctx = c.clone();
    let current = move || {
        ctx.read(|db| {
            let snapshot = db.unchecked_transaction()?;
            resolve(&ctx, &snapshot)
        })
    };
    let files = current().ok()??;
    let text = crate::untrusted("Inbox attachments", &files.to_string());
    let prior = guard.take();
    *guard = Some(Arc::new(move || {
        if let Some(check) = &prior {
            check()?;
        }
        if current()?.as_ref() != Some(&files) {
            return Err(chausar_kernel::people::nothing_here());
        }
        Ok(())
    }));
    Some(Input::Text { text })
}
