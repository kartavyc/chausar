//! An independent task still belongs to the requesting run for policy, cost and Stop.
//! Only the wait is omitted. The original chat follows the task through tasks.chat_jobs.
use super::{TaskDelegate, routing};
use crate::agent::AgentState;
use crate::conversation::{self, ConversationKind, ConversationState};
use crate::run::{self, RunKind, RunState};
use crate::{access, agent, only, queue};
use chausar_kernel::{Actor, Code, Ctx, Error, Facts, Result, Role, Tx, approval, op, shown};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

fn review(c: &Ctx, db: &Tx, i: &TaskDelegate) -> Result<Facts> {
    let Actor::Agent { agent_id, run_id } = &c.actor else {
        return Err(Error::invalid("Only an agent in an active main chat can delegate a background task."));
    };
    if i.id.is_some() || !i.depends_on.is_empty() {
        return Err(Error::invalid("Choose a new task that can start right away."));
    }
    let ws = c.workspace()?;
    let parent = run::in_workspace(db, ws, run_id)?;
    if parent.agent_id != *agent_id
        || parent.kind != RunKind::Chat
        || parent.parent_run_id.is_some()
        || parent.task_id.is_some()
        || !matches!(&parent.actor, Actor::Owner | Actor::Person { role: Role::Member, .. })
        || !matches!(parent.state, RunState::Working | RunState::Waiting)
        || !only::within(parent.tools.as_deref(), "tasks.delegate")
        || !access::run_is_allowed(db, &parent)?
        || queue::computer::restricted(db, run_id)?
        || queue::openai::private_chat(db, &parent.conversation_id)?
    {
        return Err(chausar_kernel::people::nothing_here());
    }
    let chat = conversation::in_workspace(db, ws, &parent.conversation_id)?;
    let author = agent::in_workspace(db, ws, agent_id)?;
    if !matches!(chat.kind, ConversationKind::Direct | ConversationKind::Group)
        || chat.state != ConversationState::Open
        || chat.parent_id.is_some()
        || chat.channel_id.is_some()
        || chat.routine_run_id.is_some()
        || chat.origin == "history_import"
        || !chat.agent_ids.contains(agent_id)
        || author.hidden
        || author.state != AgentState::Active
    {
        return Err(routing::changed());
    }
    let target = access::find(db, ws, &i.agent, &access::of_run(db, run_id)?)?;
    if target.hidden || target.state != AgentState::Active || target.id == *agent_id {
        return Err(routing::changed());
    }
    // In particular, a name reused while the owner considers the request must
    // never send the brief to a different agent.
    let content = json!([
        run_id,
        chat.id,
        chat.agent_ids,
        author.profile.tools,
        target.id,
        target.name,
        target.profile,
        target.required_ai,
        target.next_ai,
        i
    ]);
    Ok(Facts { content: Some(hex::encode(Sha256::digest(content.to_string()))), ..Default::default() })
}

pub(super) async fn facts(c: Ctx, value: Value) -> Facts {
    if value["background"] != true {
        return Facts::default();
    }
    // Read membership and the task recipient together using the same grant resolver as dispatch.
    let result = c.k.db().write(|tx| {
        let facts = review(&c, tx, &op::parse(value.clone())?)?;
        let run_id = c.actor.run_id().ok_or_else(routing::changed)?;
        queue::spoken::check(tx, run_id, c.approval(), &value)?;
        Ok(facts)
    });
    result.unwrap_or_else(|e| Facts { unread: Some(e), ..Default::default() })
}

pub(super) fn show(value: &Value) -> Vec<shown::Shown> {
    let mut details = shown::as_written(value);
    if value["background"] == true {
        let note = "Note";
        details.push(shown::Shown::new(
            note,
            "The teammate can keep working after this reply. Follow the result in the chat’s background tasks.",
        ));
    }
    details
}

pub(super) fn check(c: &Ctx, tx: &Tx, i: &TaskDelegate) -> Result<()> {
    let facts = review(c, tx, i)?;
    let run_id = c.actor.run_id().ok_or_else(routing::changed)?;
    if let Some(id) = c.approval() {
        let a = approval::get(tx, id)?;
        if a.tool != "tasks.delegate"
            || a.actor != c.actor
            || a.state != approval::ApprovalState::Approved
            || a.workspace_id != c.workspace()?
            || a.facts.content != facts.content
        {
            return Err(routing::changed());
        }
    } else if !run::holds(tx, run_id, run::get(tx, run_id)?.turn)? {
        return Err(Error::new(Code::Cancelled, "This work was stopped."));
    }
    queue::spoken::hand_over(tx, run_id, c.approval())
}
