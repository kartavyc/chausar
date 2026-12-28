//! Changing a task: editing it, giving it to someone, moving it along and deleting it.

use super::{
    Task, TaskCreate, TaskDelegate, TaskEvent, TaskMachine, TaskState, TaskUpdate, create_inner, fail,
    finish, get, in_workspace, link, needs_met, remind, start, tell, unmeetable,
};
use crate::access;
use crate::agent::{self, AgentState};
use crate::hand::Hand;
use crate::run;
use crate::run::flow;
use crate::run::waits::{self, WaitKind, kind};
use crate::types::*;
use chausar_kernel::{Actor, Code, Error, NewEvent, Result, Tx};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::json;

/// Agents may change tasks they asked for, work on, or that nobody has taken.
fn may_change(c: &Connection, actor: &Actor, t: &Task) -> Result<()> {
    let Actor::Agent { agent_id, run_id } = actor else { return Ok(()) };
    if let Ok(run) = run::in_workspace(c, &t.workspace_id, run_id)
        && run.task_id.as_ref() == Some(&t.id)
        && (!t.is_attempt(&run) || !run.state.is_open())
    {
        return Err(super::routing::changed());
    }
    let mine =
        t.agent_id.as_deref().is_none_or(|a| a == agent_id) || t.parent_run_id.as_deref() == Some(run_id);
    let asked =
        t.parent_run_id.as_deref().and_then(|r| run::get(c, r).ok()).is_some_and(|r| r.agent_id == *agent_id);
    let lead = agent::get(c, agent_id)?.lead;
    if mine || asked || lead {
        Ok(())
    } else {
        Err(Error::new(Code::Denied, "That task belongs to a teammate.")
            .recovery("Tell them with agents.message, or tell the owner."))
    }
}

pub fn update(tx: &Tx, ws: &str, actor: &Actor, i: TaskUpdate) -> Result<Task> {
    let t = in_workspace(tx, ws, &i.id)?;
    may_change(tx, actor, &t)?;
    if let Some(expected) = &i.expected {
        expected.check(&t)?;
    }
    let moves_attempt = i.agent_id.is_some() || i.event.is_some();
    if moves_attempt {
        super::recovery::before_retry(&t)?;
    }
    super::set_aside::restore(tx, ws, &t.id)?;
    // The one doing it cannot declare itself done past its own check.
    let own = actor.run_id().is_some() && actor.run_id() == t.run_id.as_deref();
    if own && (i.event.is_some() || i.criteria.is_some() || i.outcome.is_some()) {
        return Err(Error::invalid("Finish by giving your answer; it is checked and the task follows.")
            .recovery("If you are stuck, call runs.report."));
    }
    let title = i
        .title
        .as_deref()
        .map(|t| needed(t, "Give the task a title."))
        .transpose()?
        .unwrap_or(t.title.clone());
    let new_goal = i.outcome.is_some() || i.criteria.is_some();
    let mut outcome = t.outcome.clone();
    patch(&mut outcome, i.outcome);
    let list = i.criteria.map(criteria).unwrap_or(t.criteria.clone());
    if title != t.title
        || i.brief.as_ref().is_some_and(|brief| *brief != t.brief)
        || outcome != t.outcome
        || list != t.criteria
        || i.depends_on.as_ref().is_some_and(|depends| *depends != t.depends_on)
        || matches!(i.event, Some(TaskEvent::Reopen))
    {
        super::chat_follow_ups::discard(tx, &t.id)?;
    }
    let mut evidence = t.evidence.clone();
    evidence.extend(i.evidence);
    let (mine, mut hand) = (Hand::of(tx, actor)?, t.hand_with_requesters(tx)?);
    if i.title.is_some() || i.brief.is_some() || new_goal {
        hand = hand.rewritten_by(&mine);
    }
    if i.agent_id.is_some() || i.event.is_some() || i.depends_on.is_some() {
        hand = hand.set_going_by(&mine);
    }
    tx.execute(
        "UPDATE tasks SET title=?, brief=?, outcome=?, criteria=?, due_at=?, priority=?, position=?, result=coalesce(?,result), problem=coalesce(?,problem), evidence=?, hand=?, updated_at=? WHERE id=?",
        params![title, i.brief.unwrap_or(t.brief.clone()), outcome, serde_json::to_string(&list)?, i.due_at.or(t.due_at), i.priority.unwrap_or(t.priority), i.position.unwrap_or(t.position), i.result, i.problem, serde_json::to_string(&evidence)?, serde_json::to_string(&hand)?, tx.now, t.id],
    )?;
    if i.due_at.is_some() {
        tx.execute("UPDATE tasks SET overdue=0 WHERE id=?", [&t.id])?;
        remind(tx, ws, &t.id, i.due_at)?;
    }
    tx.emit(NewEvent::new(ws, "tasks", "updated", &t.id, json!({ "title": title })))?;
    if let Some(needs) = i.depends_on {
        link(tx, ws, &t.id, &needs)?;
        match (t.state, needs_met(tx, &t.id)?) {
            (TaskState::Todo, false) => drop(tx.advance::<TaskMachine>(&t.id, TaskEvent::Hold, None)?),
            (TaskState::Waiting, true) => drop(tx.advance::<TaskMachine>(&t.id, TaskEvent::Release, None)?),
            _ => {}
        }
    }
    if let Actor::Agent { run_id, .. } = actor
        && (i.agent_id.is_some() || matches!(i.event, Some(TaskEvent::Start | TaskEvent::Reopen)))
    {
        if t.parent_run_id.as_deref() != Some(run_id.as_str()) {
            super::chat_follow_ups::discard(tx, &t.id)?;
        }
        // As with work it creates: what an agent sets going has no more freedom than it has itself.
        tx.execute("UPDATE tasks SET parent_run_id=? WHERE id=?", [run_id, &t.id])?;
    }
    if let Some(who) = i.agent_id {
        let new =
            if who.trim().is_empty() { None } else { Some(access::find(tx, ws, &who, &hand.people())?.id) };
        assign(tx, ws, &t, new)?;
    }
    let t = get(tx, &t.id)?;
    match i.event {
        None => {}
        Some(TaskEvent::Start) if t.agent_id.is_some() => start(tx, &t.id)?,
        Some(TaskEvent::Finish) => {
            finish(tx, &t, None, vec![])?;
            // A stuck task can still have an open attempt waiting for a reply.
            stop_run(tx, &t, "The task was marked done")?;
        }
        Some(TaskEvent::Cancel) => {
            tx.advance::<TaskMachine>(&t.id, TaskEvent::Cancel, None)?;
            tx.execute("UPDATE tasks SET ended_at=? WHERE id=?", params![tx.now, t.id])?;
            stop_run(tx, &t, "The task was cancelled")?;
            tell(tx, &t, kind::NEWS, &format!("{} was cancelled.", t.called()), true)?;
            unmeetable(tx, &t)?;
        }
        Some(TaskEvent::Fail) => {
            let why = t.problem.clone().unwrap_or_else(|| "no reason given".into());
            fail(tx, &t, &why)?;
        }
        Some(TaskEvent::Reopen) => {
            tx.advance::<TaskMachine>(&t.id, TaskEvent::Reopen, None)?;
            tx.execute("UPDATE tasks SET ended_at=NULL WHERE id=?", [&t.id])?;
        }
        Some(e) => {
            tx.advance::<TaskMachine>(&t.id, e, t.problem.as_deref())?;
            if e == TaskEvent::Release {
                stop_run(tx, &t, "The task was put back")?;
            }
        }
    }
    let updated = get(tx, &t.id)?;
    // Stopping an attempt can uncover an uncertain action during this change.
    if moves_attempt {
        super::recovery::before_retry(&updated)?;
    }
    Ok(updated)
}
/// Delete a task for good, with the thread it was worked on in. Who waited for it is told.
pub fn delete(tx: &Tx, ws: &str, id: &str, why: &str) -> Result<()> {
    stop_run(tx, &get(tx, id)?, why)?;
    let t = get(tx, id)?;
    if !matches!(t.state, TaskState::Done | TaskState::Failed | TaskState::Cancelled) {
        tx.advance::<TaskMachine>(id, TaskEvent::Cancel, Some(why))?;
        tell(tx, &t, kind::NEWS, &format!("{} was taken away: {why}.", t.called()), true)?;
        unmeetable(tx, &t)?;
    }
    let own: Option<String> = tx
        .query_row(
            "SELECT c.id FROM conversations c JOIN tasks t ON t.conversation_id=c.id WHERE t.id=? AND c.kind='work'",
            [id],
            |r| r.get(0),
        )
        .optional()?;
    for sql in [
        "UPDATE runs SET task_id=NULL WHERE task_id=?",
        "UPDATE tasks SET parent_id=NULL WHERE parent_id=?",
        "DELETE FROM tasks WHERE id=?",
    ] {
        tx.execute(sql, [id])?;
    }
    if let Some(c) = own {
        crate::conversation::remove(tx, &c)?;
    }
    tx.emit(NewEvent::new(ws, "tasks", "deleted", id, json!({})))?;
    Ok(())
}
fn stop_run(tx: &Tx, t: &Task, reason: &str) -> Result<()> {
    if let Some(r) = t.run_id.as_deref().and_then(|r| run::get(tx, r).ok()).filter(|r| r.state.is_open()) {
        flow::stop(tx, &r.id, reason, false)?;
    }
    Ok(())
}
fn assign(tx: &Tx, ws: &str, t: &Task, new: Option<String>) -> Result<()> {
    if new.is_some() {
        super::routing::check(tx, ws, t.about.as_ref(), new.as_deref(), None)?;
    }
    if new == t.agent_id {
        return Ok(());
    }
    super::chat_follow_ups::discard(tx, &t.id)?;
    if matches!(t.state, TaskState::Working | TaskState::Stuck) {
        tx.advance::<TaskMachine>(&t.id, TaskEvent::Release, Some("Given to someone else"))?;
    }
    stop_run(tx, t, "The task was given to someone else")?;
    super::recovery::before_retry(&get(tx, &t.id)?)?;
    tx.execute("UPDATE tasks SET agent_id=?, updated_at=? WHERE id=?", params![new, tx.now, t.id])?;
    Ok(())
}

/// Give work to a teammate: a new task, or one that exists.
pub fn delegate(tx: &Tx, ws: &str, actor: &Actor, i: TaskDelegate) -> Result<Task> {
    delegate_inner(tx, ws, actor, i, super::Launch::Ordinary)
}

pub(super) fn delegate_inner(
    tx: &Tx,
    ws: &str,
    actor: &Actor,
    i: TaskDelegate,
    launch: super::Launch,
) -> Result<Task> {
    let parent = match actor {
        Actor::Agent { agent_id, run_id } => {
            let run = run::in_workspace(tx, ws, run_id)?;
            if run.agent_id != *agent_id || !run.state.is_open() || !access::run_is_allowed(tx, &run)? {
                return Err(chausar_kernel::people::nothing_here());
            }
            if !crate::only::within(run.tools.as_deref(), "tasks.delegate") {
                return Err(Error::new(Code::Denied, crate::toolbox::REVOKED));
            }
            Some(run)
        }
        _ => None,
    };
    let mine = Hand::of(tx, actor)?;
    let people = mine.people();
    // A scoped run can pass on new work without opening other task records or reading files.
    if parent.is_some() && access::limited(tx, ws, &people)?
        && (i.id.is_some() || !i.depends_on.is_empty()
            || i.criteria.iter().any(|c| {
                matches!(c, CriterionInput::Full(c) if matches!(&c.check, Some(Check::File { .. } | Check::Op { .. })))
            }))
    {
        return Err(chausar_kernel::people::agents::unavailable());
    }
    let who = access::find(tx, ws, &needed(&i.agent, "Say who should do it.")?, &people)?;
    if who.state != AgentState::Active {
        return Err(Error::new(Code::NotAllowedNow, format!("{} is not taking work now.", who.name))
            .recovery("Ask someone else, or do it yourself."));
    }
    if let Some(p) = &parent {
        flow::may_spawn(tx, p)?;
        // Handing work to someone already above in the chain would go in circles.
        let mut up = Some(p.clone());
        while let Some(r) = up {
            if r.agent_id == who.id {
                return Err(Error::invalid(format!("{} is already waiting for this work.", who.name))
                    .recovery("Do it yourself, or ask another teammate."));
            }
            up = r.parent_run_id.as_deref().map(|x| run::get(tx, x)).transpose()?;
        }
    }
    let Some(id) = i.id else {
        return create_inner(
            tx,
            ws,
            actor,
            TaskCreate {
                title: i.title,
                brief: i.brief,
                outcome: i.outcome,
                criteria: i.criteria,
                agent_id: Some(who.id),
                due_at: i.due_at,
                depends_on: i.depends_on,
                budget: i.budget,
                ..Default::default()
            },
            parent.as_ref(),
            launch,
        );
    };
    let t = in_workspace(tx, ws, &id)?;
    may_change(tx, actor, &t)?;
    let more = i.brief.filter(|b| !b.trim().is_empty());
    let hand = t.hand_with_requesters(tx)?;
    let hand = if more.is_some() { hand.rewritten_by(&mine) } else { hand.set_going_by(&mine) };
    access::check(tx, ws, &hand.people(), &who.id)?;
    super::recovery::before_retry(&t)?;
    super::set_aside::restore(tx, ws, &t.id)?;
    super::chat_follow_ups::discard(tx, &t.id)?;
    assign(tx, ws, &t, Some(who.id))?;
    tx.execute(
        "UPDATE tasks SET hand=?,updated_at=? WHERE id=?",
        params![serde_json::to_string(&hand)?, tx.now, t.id],
    )?;
    if let Some(p) = &parent {
        tx.execute("UPDATE tasks SET parent_run_id=? WHERE id=?", [&p.id, &t.id])?;
        waits::on(tx, p, WaitKind::Task, &format!("task:{id}"), &t.title, None)?;
    }
    if let Some(b) = more {
        tx.execute("UPDATE tasks SET brief=brief||char(10)||char(10)||? WHERE id=?", [&b, &t.id])?;
    }
    let t = get(tx, &id)?;
    if matches!(t.state, TaskState::Failed | TaskState::Cancelled | TaskState::Done) {
        tx.advance::<TaskMachine>(&id, TaskEvent::Reopen, Some("Tried again"))?;
    }
    if matches!(get(tx, &id)?.state, TaskState::Todo | TaskState::Stuck) {
        start(tx, &id)?;
    }
    get(tx, &id)
}
