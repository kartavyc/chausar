//! Link a checked delegation to the exact human request that caused it.
//! Posting and reviewing can happen in either order, including after restart.
use super::{Task, TaskState};
use crate::conversation;
use crate::message::{self, NewMessage};
use crate::run::{Run, RunKind, RunState};
use crate::types::{Part, Provenance, Sender};
use chausar_kernel::{Actor, ById, Ctx, DONE, Error, Op, Result, Role, Setup, Tx, enum_col, machine};
use rusqlite::{OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

const PAGE: u32 = 24;

machine! {
    /// A person chooses to track one delegation. A post received first waits for that choice.
    ChatFollowUpMachine: "chat_follow_up" on "chat_follow_ups";
    states ChatFollowUpState {
        Review = "review" ("Ready for review."),
        Open = "open" ("Waiting for the teammate's result."),
        Completed = "completed" final ("The teammate posted the result."),
        Dismissed = "dismissed" final ("The person chose not to track this work."),
    }
    events ChatFollowUpEvent { Track = "track", Deliver = "deliver", Dismiss = "dismiss" }
    Review: Track => Open, Deliver => Completed, Dismiss => Dismissed;
    Open: Deliver => Completed, Dismiss => Dismissed;
}

// There must be a single human request in the delegating turn. A steer, a
// later request, a branch, or an older message in the same run is not a source.
pub(super) fn offer(tx: &Tx, task: &Task, parent: &Run, approval: Option<&str>) -> Result<()> {
    let Some(agent) = task.agent_id.as_deref() else { return Ok(()) };
    if parent.kind != RunKind::Chat
        || parent.parent_run_id.is_some()
        || parent.task_id.is_some()
        || parent.workspace_id != task.workspace_id
        || agent == parent.agent_id
        || (task.outcome.is_none() && task.criteria.is_empty())
    {
        return Ok(());
    }
    let device = match &parent.actor {
        Actor::Owner => None,
        Actor::Person { device_id, role: Role::Member } => Some(device_id.as_str()),
        _ => return Ok(()),
    };
    let turn = match approval {
        Some(id) => tx
            .query_row(
                "SELECT turn FROM run_calls
             WHERE approval_id=? AND workspace_id=? AND run_id=? AND name='tasks.delegate'",
                params![id, parent.workspace_id, parent.id],
                |r| r.get(0),
            )
            .optional()?,
        None => (parent.state == RunState::Working && parent.turn_open).then_some(parent.turn),
    };
    let Some(turn) = turn else { return Ok(()) };
    tx.execute(
        "INSERT INTO chat_follow_ups(id,workspace_id,request_id,parent_run_id,agent_id,state,created_at,updated_at)
         SELECT ?1,c.workspace_id,m.id,p.id,?2,'review',?3,?3
         FROM runs p JOIN conversations c ON c.id=p.conversation_id AND c.workspace_id=p.workspace_id
         JOIN run_inputs i ON i.run_id=p.id AND i.kind='message' AND i.turn=?7
         JOIN messages m ON m.id=i.ref AND m.conversation_id=c.id AND m.workspace_id=c.workspace_id
         WHERE p.id=?4 AND p.workspace_id=?5
           AND c.kind='direct' AND c.state='open' AND c.parent_id IS NULL AND c.about IS NULL
           AND m.state='complete' AND m.edited_at IS NULL AND m.agent_id IS NULL
           AND ((?6 IS NULL AND m.sender='owner' AND m.device_id IS NULL)
             OR (?6 IS NOT NULL AND m.sender='person' AND m.device_id=?6))
           AND NOT EXISTS (SELECT 1 FROM run_inputs x WHERE x.run_id=p.id AND x.id<>i.id
             AND x.kind='message' AND (x.turn=?7 OR x.turn IS NULL))
         ON CONFLICT(id) DO NOTHING",
        params![task.id, agent, tx.now, parent.id, task.workspace_id, device, turn],
    )?;
    Ok(())
}

// Only the run finishing its still-current task can originate a post. Check
// that its accepted answer really appeared as a finished message in its own
// thread. Tool traces, an explicit "mark done", and failed runs have no post.
pub(super) fn deliver(tx: &Tx, task: &Task, run: &Run) -> Result<()> {
    let Some(result) = run.result.as_deref().filter(|s| !s.trim().is_empty()) else { return Ok(()) };
    if run.kind != RunKind::Task
        || run.state != RunState::Done
        || !run.report.as_ref().is_some_and(|report| report.met)
        || !run.goal.as_ref().is_some_and(|goal| {
            goal.outcome == task.outcome.as_deref().unwrap_or(&task.title)
                && task.criteria.iter().all(|c| goal.criteria.contains(c))
        })
    {
        return Ok(());
    }
    let source = tx.query_row(
        "SELECT c.id,q.id,f.state,m.provider,m.model
         FROM chat_follow_ups f
         JOIN runs p ON p.id=f.parent_run_id AND p.workspace_id=f.workspace_id
         JOIN conversations c ON c.id=p.conversation_id AND c.workspace_id=f.workspace_id
         JOIN messages q ON q.id=f.request_id AND q.workspace_id=f.workspace_id AND q.conversation_id=c.id
         JOIN tasks t ON t.id=f.id AND t.workspace_id=f.workspace_id
           AND t.parent_run_id=p.id AND t.agent_id=f.agent_id AND t.run_id=?3
         JOIN agents a ON a.id=f.agent_id AND a.workspace_id=f.workspace_id AND a.state='active' AND a.hidden=0
         JOIN messages m ON m.run_id=t.run_id AND m.turn=?4 AND m.conversation_id=t.conversation_id
           AND m.workspace_id=f.workspace_id AND m.sender='agent' AND m.agent_id=f.agent_id
           AND m.state='complete' AND m.edited_at IS NULL
         WHERE f.id=?1 AND f.workspace_id=?2 AND f.post_id IS NULL AND f.agent_id=?5
           AND f.state IN ('review','open','dismissed') AND q.edited_at IS NULL AND q.state='complete'
           AND c.kind='direct' AND c.state='open' AND c.parent_id IS NULL AND c.about IS NULL
           AND EXISTS (SELECT 1 FROM message_parts part WHERE part.message_id=m.id
             AND json_extract(part.body,'$.type')='text' AND trim(json_extract(part.body,'$.text'))<>'')
         ORDER BY m.seq DESC LIMIT 1",
        params![task.id, run.workspace_id, run.id, run.turn, run.agent_id],
        |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?,
            Provenance { provider: r.get(3)?, model: r.get(4)? })),
    ).optional()?;
    let Some((chat, request, state, provenance)) = source else { return Ok(()) };
    let sender = Sender::Agent { agent_id: run.agent_id.clone() };
    let mut message = NewMessage::new(&run.workspace_id, &chat, &sender, vec![Part::text(result)]);
    message.reply_to = Some(request);
    message.provenance = provenance;
    let post = message::insert(tx, message)?;
    tx.execute(
        "UPDATE chat_follow_ups SET post_id=?,updated_at=? WHERE id=?",
        params![post, tx.now, task.id],
    )?;
    if state == "open" {
        tx.advance::<ChatFollowUpMachine>(&task.id, ChatFollowUpEvent::Deliver, None)?;
    }
    Ok(())
}

// The proposal is about the assignment as reviewed. Changes that rewrite it
// or move it to a different request or worker cannot reuse the proposal.
pub(super) fn discard(tx: &Tx, id: &str) -> Result<()> {
    tx.execute("DELETE FROM chat_follow_ups WHERE id=?", [id])?;
    Ok(())
}

pub(crate) fn forget_message(tx: &Tx, id: &str) -> Result<()> {
    tx.execute("DELETE FROM chat_follow_ups WHERE request_id=?1 OR post_id=?1", [id])?;
    Ok(())
}

#[derive(Serialize, JsonSchema)]
struct ChatFollowUp {
    id: String,
    title: String,
    conversation_id: String,
    request_id: String,
    agent_id: String,
    state: ChatFollowUpState,
    task_state: TaskState,
    #[serde(skip_serializing_if = "Option::is_none")]
    post_id: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct ChatFollowUpsQuery {
    #[serde(default)]
    offset: u32,
}

#[derive(Serialize, JsonSchema)]
struct ChatFollowUps {
    items: Vec<ChatFollowUp>,
    more: bool,
}

const LIVE: &str =
    "SELECT f.id,f.agent_id,f.state,t.title,t.state AS task_state,c.id AS conversation_id,q.id AS request_id,
            f.post_id
     FROM chat_follow_ups f
     JOIN tasks t ON t.id=f.id AND t.workspace_id=f.workspace_id
       AND t.agent_id=f.agent_id AND t.parent_run_id=f.parent_run_id
     JOIN runs r ON r.id=f.parent_run_id AND r.workspace_id=f.workspace_id
     JOIN conversations c ON c.id=r.conversation_id AND c.workspace_id=f.workspace_id
     JOIN messages q ON q.id=f.request_id AND q.conversation_id=c.id AND q.workspace_id=f.workspace_id
     JOIN agents a ON a.id=f.agent_id AND a.workspace_id=f.workspace_id AND a.state='active' AND a.hidden=0
     LEFT JOIN messages m ON m.id=f.post_id AND m.workspace_id=f.workspace_id AND m.conversation_id=c.id
       AND m.sender='agent' AND m.agent_id=f.agent_id AND m.state='complete'
       AND m.edited_at IS NULL AND m.reply_to=q.id AND m.seq>q.seq
     WHERE f.workspace_id=?1 AND f.state<>'dismissed' AND c.kind='direct' AND c.state='open'
       AND c.parent_id IS NULL AND c.about IS NULL AND q.state='complete' AND q.edited_at IS NULL
       AND ((?2 IS NULL AND q.sender='owner' AND q.device_id IS NULL)
         OR (?2 IS NOT NULL AND q.sender='person' AND q.device_id=?2))
       AND (f.post_id IS NULL OR m.id IS NOT NULL)";

fn person(c: &Ctx) -> Result<Option<&str>> {
    match &c.actor {
        Actor::Owner => Ok(None),
        Actor::Person { device_id, role: Role::Member } => Ok(Some(device_id)),
        _ => Err(Error::not_found("follow-up", "")),
    }
}

fn list(c: &Ctx, offset: u32) -> Result<ChatFollowUps> {
    let ws = c.workspace()?;
    let who = person(c)?;
    c.read(|db| {
        let tx = db.unchecked_transaction()?;
        conversation::reader(c, &tx)?;
        let sql = format!("{LIVE} ORDER BY (f.state='completed'),f.updated_at DESC,f.id LIMIT ?3 OFFSET ?4");
        let mut q = tx.prepare_cached(&sql)?;
        let mut rows = q.query(params![ws, who, PAGE + 1, offset])?;
        let mut items = Vec::new();
        while let Some(r) = rows.next()? {
            if items.len() == PAGE as usize {
                return Ok(ChatFollowUps { items, more: true });
            }
            let state = enum_col(r, "state")?;
            items.push(ChatFollowUp {
                id: r.get("id")?,
                title: r.get("title")?,
                conversation_id: r.get("conversation_id")?,
                request_id: r.get("request_id")?,
                agent_id: r.get("agent_id")?,
                state,
                task_state: enum_col(r, "task_state")?,
                post_id: if state == ChatFollowUpState::Completed { r.get("post_id")? } else { None },
            });
        }
        Ok(ChatFollowUps { items, more: false })
    })
}

fn review(c: &Ctx, id: &str, track: bool) -> Result<()> {
    let ws = c.workspace()?;
    let who = person(c)?;
    c.write(|tx| {
        conversation::reader(c, tx)?;
        let (state, posted) = tx
            .query_row(&format!("{LIVE} AND f.id=?3"), params![ws, who, id], |r| {
                Ok((r.get::<_, String>("state")?, r.get::<_, Option<String>>("post_id")?.is_some()))
            })
            .optional()?
            .ok_or_else(|| Error::not_found("follow-up", id))?;
        let event = match (state.as_str(), track, posted) {
            ("review", true, true) => ChatFollowUpEvent::Deliver,
            ("review", true, false) => ChatFollowUpEvent::Track,
            ("review" | "open", false, _) => ChatFollowUpEvent::Dismiss,
            _ => return Ok(()),
        };
        tx.advance::<ChatFollowUpMachine>(id, event, None)?;
        Ok(())
    })
}

pub(super) fn register(s: &mut Setup) {
    s.machine::<ChatFollowUpMachine>();
    s.ops.add(
        Op::read("tasks.chat_follow_ups", "List your teammate follow-ups").ui_only(),
        |c: Ctx, i: ChatFollowUpsQuery| async move { list(&c, i.offset) },
    );
    s.ops.add(
        Op::write("tasks.track_chat_follow_up", "Track a teammate follow-up").ui_only().for_team(),
        |c: Ctx, i: ById| async move {
            review(&c, &i.id, true)?;
            Ok(DONE)
        },
    );
    s.ops.add(
        Op::write("tasks.dismiss_chat_follow_up", "Dismiss a teammate follow-up").ui_only().for_team(),
        |c: Ctx, i: ById| async move {
            review(&c, &i.id, false)?;
            Ok(DONE)
        },
    );
}
