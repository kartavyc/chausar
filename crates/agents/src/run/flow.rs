//! Starting, continuing and ending runs. Every function here works inside the caller's transaction,
//! so what a run decides and what follows from it are saved together or not at all.

pub(crate) mod agent_removal;
pub(crate) mod tools;

use super::waits::{self, WaitKind, kind};
use super::{OPEN, Run, RunEvent, RunKind, RunMachine, RunResume, RunState, get, in_workspace, many};
use crate::access;
use crate::agent::{self, AgentState};
use crate::conversation::{self, ConversationState};
use crate::hand::{self, GoalBy, Hand};
use crate::mark::{self, untrusted};
use crate::only;
use crate::queue::openai;
use crate::types::*;
use chausar_kernel::{
    Actor, Autonomy, Code, Ctx, Error, MINUTE, NewEvent, NewJob, Result, Tx, enum_str, new_id,
};
use chausar_providers::Choice;
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

/// How far work may be passed down, and how wide.
pub const MAX_DEPTH: u32 = 3;
pub const MAX_OPEN_CHILDREN: u32 = 8;
pub const MAX_FAMILY: u32 = 60;
/// Turns without the owner saying anything, when no limit was set.
pub const SAFETY_TURNS: u32 = 60;

pub struct NewInput {
    pub kind: &'static str,
    pub reference: Option<String>,
    pub text: String,
}
pub struct NewRun {
    pub conversation_id: String,
    pub agent_id: String,
    pub kind: RunKind,
    pub title: String,
    pub key: Option<String>,
    pub goal: Option<Goal>,
    pub budget: Budget,
    pub choice: Choice,
    pub output_schema: Option<Value>,
    /// The only tools it may use. What started it may narrow this further.
    pub tools: Option<Vec<String>>,
    pub parent_run_id: Option<String>,
    pub task_id: Option<String>,
    pub actor: Actor,
    /// Everyone who had a hand in it, when that is more than whoever starts it.
    pub hand: Option<Hand>,
    pub inputs: Vec<NewInput>,
    pub(crate) channel_request_id: Option<String>,
    pub(crate) automatic_handoff: bool,
}
impl NewRun {
    pub fn new(conversation_id: &str, agent_id: &str, kind: RunKind, title: &str, actor: &Actor) -> Self {
        NewRun {
            conversation_id: conversation_id.into(),
            agent_id: agent_id.into(),
            kind,
            title: brief(title, 100),
            key: None,
            goal: None,
            budget: Budget::default(),
            choice: Choice::default(),
            output_schema: None,
            tools: None,
            parent_run_id: actor.agent_id().and(actor.run_id()).map(str::to_string),
            task_id: None,
            actor: actor.clone(),
            hand: None,
            inputs: vec![],
            channel_request_id: None,
            automatic_handoff: false,
        }
    }
    pub fn input(mut self, kind: &'static str, reference: Option<String>, text: impl Into<String>) -> Self {
        self.inputs.push(NewInput { kind, reference, text: text.into() });
        self
    }
}

/// Whether `parent` may start one more run.
pub fn may_spawn(c: &Connection, parent: &Run) -> Result<()> {
    if parent.depth >= MAX_DEPTH {
        return Err(Error::new(Code::Denied, "This work has been passed on as many times as allowed.")
            .recovery("Do it yourself, or report back what is left."));
    }
    let (open, family): (u32, u32) = c.query_row(
        &format!("SELECT (SELECT count(*) FROM runs WHERE parent_run_id=?1 AND state IN {OPEN}), (SELECT count(*) FROM runs WHERE root_run_id=?2)"),
        [&parent.id, &parent.root_run_id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    if open >= MAX_OPEN_CHILDREN {
        return Err(Error::new(Code::Denied, format!("You already have {open} pieces of work going."))
            .recovery("Wait for some to finish first."));
    }
    if family >= MAX_FAMILY {
        return Err(Error::new(Code::Denied, "This piece of work has started too many others.")
            .recovery("Finish with what you have and report what is left."));
    }
    Ok(())
}

pub fn start(tx: &Tx, ws: &str, mut n: NewRun) -> Result<String> {
    conversation::channel::check_destination(tx, ws, &n.conversation_id, &n.agent_id)?;
    let teaching = crate::skill::session::limits(tx, ws, &n)?;
    if teaching {
        n.tools = only::narrow(n.tools, Some(&[crate::skill::session::TOOL.into()]));
        n = n.input(kind::NEWS, None, crate::skill::session::INSTRUCTIONS);
    }
    let model_chat = openai::private_chat(tx, &n.conversation_id)?;
    if model_chat && !openai::accepts_run(tx, ws, &n.conversation_id, &n.agent_id, n.kind, &n.actor)? {
        return Err(chausar_kernel::people::nothing_here());
    }
    super::model_route::apply(tx, ws, &n.agent_id)?;
    let a = agent::in_workspace(tx, ws, &n.agent_id)?;
    if a.state == AgentState::Archived {
        return Err(Error::new(Code::NotAllowedNow, format!("{} is archived.", a.name))
            .recovery("Bring the agent back first, or ask another one."));
    }
    let parent = n.parent_run_id.as_deref().and_then(|p| get(tx, p).ok());
    if let Some(p) = &parent {
        may_spawn(tx, p)?;
    }
    let id = new_id("run");
    let (root, depth) = match &parent {
        Some(p) => (p.root_run_id.clone(), p.depth + 1),
        None => (id.clone(), 0),
    };
    // Nobody hands over more freedom or tools than they had, not even for work that starts after
    // theirs has ended, or that went through something else on the way.
    let starter = Hand::of(tx, &n.actor)?;
    let hand = n.hand.map_or_else(|| starter.clone(), |h| h.set_going_by(&starter));
    let mut people = hand.people();
    if let Some(p) = &parent {
        people = hand::both(people, &access::of_run(tx, &p.id)?);
    }
    access::check(tx, ws, &people, &n.agent_id)?;
    access::check_chat(tx, ws, &people, &n.conversation_id)?;
    let hand = if access::limited(tx, ws, &people)? { hand.for_chosen() } else { hand };
    let (mut level, mut tools) =
        (a.profile.autonomy.min(hand.autonomy), only::narrow(n.tools, hand.tools.as_deref()));
    if model_chat {
        crate::queue::openai::mcp::check_start(tx, &n.conversation_id, n.kind, n.key.as_deref())?;
        level = level.min(Autonomy::Suggest);
        tools = only::narrow(tools, Some(&openai::mcp::tools(n.key.as_deref())));
    }
    if let Some(p) = &parent {
        level = level.min(p.autonomy);
        tools = only::narrow(tools, p.tools.as_deref());
    }
    let mut hands = hand::both(vec![n.agent_id.clone()], &hand.agents);
    if let Some(p) = &parent {
        hands = hand::both(hands, &hand::of_run(tx, &p.agent_id, &p.id)?);
    }
    let mcp_blocked = teaching
        || hand.mcp_blocked
        || match &parent {
            Some(p) => crate::queue::request::restricted(tx, &p.id)?,
            None => false,
        };
    let computer_blocked = teaching
        || model_chat
        || hand.computer_blocked
        || parent.as_ref().is_some_and(|p| p.computer_blocked);
    let goal_by = n.goal.as_ref().map(|_| GoalBy { by: hand.by, first: None });
    // Never mix a chat's provider with a model or thinking level from a different profile.
    // New task attempts reuse their work chat's choice. Explicit selections and
    // one-off asks keep their own configuration, including billed side work.
    let (override_ai, backups) =
        if matches!(n.kind, RunKind::Chat | RunKind::Task) && n.choice == Choice::default() {
            crate::chat_ai::selected(tx, ws, &n.conversation_id)?
        } else {
            (None, None)
        };
    let inherits_agent = n.kind == RunKind::Chat
        && !model_chat
        && override_ai.is_none()
        && backups.is_none()
        && n.choice == Choice::default();
    let follows_chat = override_ai.is_some();
    let choice = override_ai.unwrap_or(Choice {
        provider_id: n.choice.provider_id.or(a.profile.provider_id),
        model: n.choice.model.or(a.profile.model),
        effort: n.choice.effort.or(a.profile.effort),
    });
    let agent_choice = inherits_agent.then(|| choice.clone());
    // A task or delegated ask may narrow the profile ceiling. Only owner-reviewed
    // continuation of this specific run can extend it.
    if let Some(cap) = a.profile.budget.tool_calls {
        n.budget.tool_calls = Some(n.budget.tool_calls.unwrap_or(cap).min(cap));
    }
    let mut selection = super::check_in::Saved { choice, backups, agent_choice, ..Default::default() };
    if n.kind == RunKind::Chat && !model_chat && (inherits_agent || follows_chat) {
        super::pool::admit(tx, ws, &n.conversation_id, &n.agent_id, &mut selection)?;
    }
    tx.execute(
        "INSERT INTO runs(id,workspace_id,conversation_id,agent_id,parent_run_id,root_run_id,task_id,depth,kind,title,key,state,goal,budget,choice,autonomy,output_schema,tools,goal_by,actor,hands,created_at,updated_at,computer_blocked,channel_request_id,automatic_handoff,people)
         VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,'queued',?12,?13,?14,?15,?16,?17,?18,?19,?21,?20,?20,?22,?23,?24,?25)",
        params![
            id, ws, n.conversation_id, n.agent_id, parent.map(|p| p.id), root, n.task_id, depth, enum_str(&n.kind)?, n.title, n.key,
            n.goal.map(|g| serde_json::to_string(&g)).transpose()?, serde_json::to_string(&n.budget.or(&a.profile.budget))?, serde_json::to_string(&selection)?,
            enum_str(&level)?, n.output_schema.map(|s| s.to_string()), tools.map(|t| json!(t).to_string()), goal_by.map(|g| serde_json::to_string(&g)).transpose()?, serde_json::to_string(&n.actor)?, tx.now, json!(hands).to_string(), computer_blocked, n.channel_request_id, n.automatic_handoff, json!(people).to_string()
        ],
    )?;
    if mcp_blocked {
        crate::queue::request::block(tx, &id)?;
    }
    for i in n.inputs {
        tx.execute(
            "INSERT INTO run_inputs(run_id,kind,ref,text,at) VALUES(?,?,?,?,?)",
            params![id, i.kind, i.reference, i.text, tx.now],
        )?;
    }
    tx.emit(NewEvent::new(
        ws,
        "runs",
        "created",
        &id,
        json!({"conversation_id": n.conversation_id, "agent_id": n.agent_id, "task_id": n.task_id}),
    ))?;
    Ok(id)
}

pub fn lane(run: &str) -> String {
    format!("run:{run}")
}
/// Have the run looked at soon. Kicks share a lane, so they never overlap.
pub fn kick(tx: &Tx, run: &str) -> Result<()> {
    let waiting: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM jobs WHERE lane=? AND state='queued')",
        [lane(run)],
        |r| r.get(0),
    )?;
    if !waiting {
        let ws: String = tx.query_row("SELECT workspace_id FROM runs WHERE id=?", [run], |r| r.get(0))?;
        tx.enqueue(NewJob::new(&ws, "agents.run", json!({ "id": run })).lane(lane(run)).priority(5))?;
    }
    Ok(())
}

/// Give the floor to whoever is next in a conversation: a run already waiting for its turn, then
/// the next queued message. Does nothing while someone is working there.
pub fn next(tx: &Tx, conversation: &str) -> Result<()> {
    let c = match conversation::get(tx, conversation) {
        Ok(c) => c,
        _ => return Ok(()),
    };
    super::model_route::apply_in_chat(tx, &c.workspace_id, conversation)?;
    // Stop, a cancelled last message, or a finished turn can also clear a paused chat.
    crate::chat_ai::when_idle(tx, &c)?;
    if let Some(channel) = conversation::limits::scope(tx, &c)? {
        return conversation::limits::schedule(tx, &c.workspace_id, &channel);
    }
    if c.state != ConversationState::Open {
        return Ok(());
    }
    if crate::compact::deferred::takes_floor(tx, conversation)? {
        return crate::compact::deferred::wake(tx, conversation);
    }
    for _ in 0..50 {
        let busy: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM runs WHERE conversation_id=? AND state IN ('working','checking'))",
            [conversation],
            |r| r.get(0),
        )?;
        if busy {
            return Ok(());
        }
        let queued: Option<String> = tx
            .query_row(
                "SELECT r.id FROM runs r JOIN agents a ON a.id=r.agent_id WHERE r.conversation_id=? AND r.state='queued' AND a.state='active' ORDER BY r.created_at, r.id LIMIT 1",
                [conversation],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(id) = queued {
            return kick(tx, &id);
        }
        if !crate::queue::deliver_next(tx, &c)? {
            // Delivery may have retired the last item after its author lost access.
            if c.next_ai.is_some() && c.queued > 0 {
                crate::chat_ai::when_idle(tx, &conversation::get(tx, conversation)?)?;
            }
            return Ok(());
        }
    }
    Ok(())
}

pub fn set_json(tx: &Tx, run: &str, column: &str, v: &impl serde::Serialize) -> Result<()> {
    tx.execute(
        &format!("UPDATE runs SET {column}=?, updated_at=? WHERE id=?"),
        params![serde_json::to_string(v)?, tx.now, run],
    )?;
    Ok(())
}

/// Close a run with `event` and do everything that follows: tell whoever asked for it, settle its
/// task, free the conversation, and leave learning to the background.
pub fn end(tx: &Tx, id: &str, event: RunEvent, reason: Option<&str>) -> Result<Run> {
    if event != RunEvent::Finish {
        // Stop cannot wait for the provider. A failed goal check can also
        // leave a file reply open after the provider has already returned.
        super::write::close_broken(tx, id, reason.unwrap_or("This work was stopped."))?;
    }
    tx.advance::<RunMachine>(id, event, reason)?;
    tx.execute("UPDATE runs SET ended_at=?, turn_open=0 WHERE id=?", params![tx.now, id])?;
    let run = get(tx, id)?;
    crate::queue::correction::abandon(tx, &run)?;
    if run.state != RunState::Blocked {
        waits::drop_all(tx, id, &[])?;
        waits::withdraw(tx, id, reason.unwrap_or("The work has ended"))?;
    }
    if run.state == RunState::Done {
        super::deliverables::release(tx, &run)?;
    }
    crate::task::run_ended(tx, &run)?;
    if run.side_approval.is_none() {
        tell_parent(tx, &run)?;
    }
    crate::skill::run_ended(tx, &run)?;
    if run.state == RunState::Done && run.kind != RunKind::Ask && run.side_approval.is_none() {
        crate::learn::consider(tx, &run)?;
    }
    if run.state == RunState::Done {
        crate::message::side_result::post(tx, &run)?;
        crate::queue::pass_floor(tx, &run)?;
    }
    // A question asked on its own is not continued: the program keeps nothing of it. Asked again in
    // the same thread, it is told our messages anew.
    if run.kind == RunKind::Ask
        && run.state != RunState::Blocked
        && conversation::get(tx, &run.conversation_id)?.kind == conversation::ConversationKind::Work
    {
        crate::session::drop_all(tx, &run.conversation_id, Some(&run.agent_id), None)?;
    }
    if run.state == RunState::Done {
        conversation::new_chat::after_turn(tx, &run)?;
    }
    next(tx, &run.conversation_id)?;
    get(tx, id)
}

fn tell_parent(tx: &Tx, run: &Run) -> Result<()> {
    if run.parent_run_id.is_none() || run.task_id.is_some() {
        return Ok(()); // tasks speak for themselves
    }
    let who = mark::name_of(tx, &Sender::Agent { agent_id: run.agent_id.clone() });
    let text = match run.state {
        RunState::Done => {
            format!("{who} replied:\n{}", untrusted(&who, run.result.as_deref().unwrap_or("(nothing)")))
        }
        RunState::Blocked => format!("{who} is stuck:\n{}", untrusted(&who, &why(run))),
        RunState::Stopped => format!("{who} was stopped before answering."),
        _ => format!("{who} could not finish:\n{}", untrusted(&who, &why(run))),
    };
    waits::met(tx, &format!("run:{}", run.id), kind::NEWS, &text)?;
    Ok(())
}
/// One sentence on why a run ended without being done.
pub fn why(run: &Run) -> String {
    if let Some(r) = run.report.as_ref().filter(|r| !r.met) {
        let unmet: Vec<String> = r.unmet().map(|f| format!("{} ({})", f.criterion, f.evidence)).collect();
        return format!("not met: {}", unmet.join("; "));
    }
    match (&run.error, &run.result) {
        (Some(e), _) => e.message.clone(),
        (None, Some(t)) if !t.is_empty() => brief(t, 600),
        _ => "no reason given".into(),
    }
}

/// Stop a run and everything it started. Returns every run that was stopped.
pub fn stop(tx: &Tx, id: &str, reason: &str, hold_queue: bool) -> Result<Vec<Run>> {
    stop_all(tx, vec![get(tx, id)?], reason, hold_queue)
}
/// Stop several runs at once, so a chat gets one notice about the paid orders they leave behind.
pub(crate) fn stop_all(tx: &Tx, runs: Vec<Run>, reason: &str, hold_queue: bool) -> Result<Vec<Run>> {
    let (mut out, mut asked) = (vec![], vec![]);
    for r in runs {
        let ended = halt(tx, &r.id, reason, hold_queue)?;
        // One that already ended with another of these still belongs to a chat that was stopped.
        if !ended.is_empty() || out.iter().any(|x: &Run| x.id == r.id) {
            asked.push(r);
        }
        out.extend(ended);
    }
    super::paid_media::stopped(tx, &asked)?;
    Ok(out)
}
fn halt(tx: &Tx, id: &str, reason: &str, hold_queue: bool) -> Result<Vec<Run>> {
    let run = get(tx, id)?;
    check_stop(tx, &run)?;
    let mut out = vec![];
    for child in many(tx, &format!("parent_run_id=?1 AND state IN {OPEN}"), [id])? {
        out.extend(halt(tx, &child.id, reason, false)?);
    }
    out.extend(halt_one(tx, &run, reason, hold_queue, false)?);
    Ok(out)
}

fn check_stop(tx: &Tx, run: &Run) -> Result<()> {
    let people = access::caller(tx);
    access::check(tx, &run.workspace_id, &people, &run.agent_id)?;
    access::check_chat(tx, &run.workspace_id, &people, &run.conversation_id)
}

fn halt_one(
    tx: &Tx,
    run: &Run,
    reason: &str,
    hold_queue: bool,
    untracked_native: bool,
) -> Result<Option<Run>> {
    let id = &run.id;
    if matches!(run.state, RunState::Done | RunState::Stopped)
        // A second Stop must not turn an action awaiting review into an
        // ordinary stopped run, including when a provider reported the uncertainty.
        || run.state == RunState::Failed && run.error.as_ref().is_some_and(|e| e.code == Code::Uncertain)
    {
        return Ok(None);
    }
    // Freeze only the older messages. A manual pause stays a pause. Otherwise a new
    // correction can start without releasing anything written before Stop.
    if hold_queue {
        crate::queue::after_stop(tx, &run.workspace_id, &run.conversation_id)?;
    }
    // Classify the work before ending it. A dispatch can have left without its answer.
    if let Some(failed) = super::native::fail_if_dispatched(tx, run, None)? {
        return Ok(Some(failed));
    }
    super::native::discard_session(tx, run)?;
    if crate::queue::correction::abandon(tx, run)? {
        // A stopped provider may have saved the correction before its receipt.
        crate::session::drop_all(tx, &run.conversation_id, Some(&run.agent_id), None)?;
    }
    let mut unresolved = super::outside::unresolved_turns(tx, run)?;
    if !untracked_native && unresolved.is_empty() && !crate::task::recovery::resumed(tx, run)? {
        return end(tx, id, RunEvent::Stop, Some(reason)).map(Some);
    }
    if untracked_native {
        crate::session::drop_all(tx, &run.conversation_id, Some(&run.agent_id), None)?;
        crate::permit::abandoned(tx, id)?;
    }
    let error = action_review();
    // Keep the same attempt resumable, even if Stop arrived before the reviewed turn opened.
    if run.turn_open {
        super::write::close_broken(tx, id, reason)?;
        if !unresolved.contains(&run.turn) {
            unresolved.push(run.turn);
        }
        super::drive::turn_interrupted(tx, run)?;
    }
    for turn in unresolved {
        crate::toolbox::lose_turn(tx, id, turn)?;
    }
    if run.state == RunState::Failed {
        set_json(tx, id, "error", &error)?;
        Ok(None)
    } else {
        super::drive::fail(tx, run, &error).map(Some)
    }
}

fn action_review() -> Error {
    Error::new(Code::Uncertain, "This work was stopped.").recovery(
        "Check what the tool did, then add a note explaining what still needs to be done before continuing.",
    )
}

pub fn stop_conversation(tx: &Tx, conversation: &str, reason: &str) -> Result<()> {
    crate::compact::deferred::stop(tx, conversation)?;
    let runs = many(tx, &format!("conversation_id=?1 AND state IN {OPEN}"), [conversation])?;
    stop_all(tx, runs, reason, false).map(drop)
}

/// Fence work that saw a changed anchor. Editing a source can invalidate a
/// reader's private side turn without granting the editor access to that turn.
pub(crate) fn stop_for_side_source_edit(tx: &Tx, conversation: &str) -> Result<()> {
    let runs = many(
        tx,
        "conversation_id=?1 AND (turn_open=1 OR EXISTS (
             SELECT 1 FROM messages WHERE run_id=runs.id AND state='writing'))",
        [conversation],
    )?;
    let why = "This work was stopped.";
    for run in &runs {
        super::write::close_broken(tx, &run.id, why)?;
        if run.turn_open {
            halt_one(tx, run, why, false, false)?;
        }
    }
    Ok(())
}

pub fn stop_agent(tx: &Tx, agent: &str, reason: &str) -> Result<()> {
    let runs = many(tx, &format!("agent_id=?1 AND state IN {OPEN}"), [agent])?;
    stop_all(tx, runs, reason, false).map(drop)
}
/// An agent takes work again: look at every conversation where something waited for it.
pub fn resume_agent(tx: &Tx, agent: &str) -> Result<()> {
    let mut q = tx.prepare(
        "SELECT DISTINCT conversation_id FROM runs WHERE agent_id=?1 AND state='queued'
         UNION SELECT r.conversation_id FROM agent_channel_runs r WHERE r.agent_id=?1 AND r.state IN ('waiting','blocked')
           AND EXISTS(SELECT 1 FROM run_inputs i WHERE i.run_id=r.id AND i.turn IS NULL)
         UNION SELECT q.conversation_id FROM queued_messages q JOIN conversations room ON room.id=q.conversation_id JOIN conversation_agents x ON x.conversation_id=coalesce(room.channel_id,room.id) WHERE x.agent_id=?1 AND q.state='waiting'",
    )?;
    let ids: Vec<String> = q.query_map([agent], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    for id in ids {
        next(tx, &id)?;
    }
    Ok(())
}

/// Continue a run the owner wants to go on.
pub fn resume(tx: &Tx, ws: &str, c: &Ctx, i: RunResume) -> Result<Run> {
    let run = in_workspace(tx, ws, &i.id)?;
    if run.reply_account.is_some() {
        if c.actor != Actor::Owner || i.note.as_ref().is_some_and(|n| !n.trim().is_empty()) {
            return Err(super::reply_recovery::changed());
        }
        super::reply_recovery::check(c, tx, &run)?;
    }
    crate::skill::session::resume(tx, &run, c.actor == Actor::Owner)?;
    if run.side_approval.is_some() {
        return Err(Error::conflict("A background side run needs a new request before it can run again."));
    }
    conversation::channel::check_destination(tx, ws, &run.conversation_id, &run.agent_id)?;
    if openai::private_chat(tx, &run.conversation_id)? {
        if !openai::accepts_run(tx, ws, &run.conversation_id, &run.agent_id, run.kind, &run.actor)? {
            return Err(chausar_kernel::people::nothing_here());
        }
        // A normal retry does not have the MCP client's original authorization.
        openai::mcp::check_start(tx, &run.conversation_id, run.kind, None)?;
    }
    crate::queue::request::recheck(tx, &run)?;
    let event = match run.state {
        RunState::Failed | RunState::OverBudget => RunEvent::Retry,
        RunState::Blocked | RunState::Waiting => RunEvent::Resume,
        _ => {
            return Err(Error::new(Code::NotAllowedNow, "That work is not stopped.")
                .recovery("Only blocked, failed or over-limit work can be continued."));
        }
    };
    let note = i.note.filter(|n| !n.trim().is_empty());
    crate::task::recovery::review_resume(tx, &run, &c.actor, note.as_deref())?;
    if run.error.as_ref().is_some_and(|error| error.code == Code::Uncertain) {
        if note.is_none() || !matches!(c.actor, Actor::Owner | Actor::Person { .. }) {
            return Err(action_review());
        }
        // An interrupted turn can return its original instructions to the queue. Keep
        // the records and any receipt findings, but continue from what the reviewer asked.
        tx.execute(
            "UPDATE run_inputs SET turn=?1 WHERE run_id=?2 AND turn IS NULL AND kind IN (?3,?4,?5,?6)
             AND (ref IS NULL OR ref NOT GLOB 'receipt:*')",
            params![run.turn, run.id, kind::MESSAGE, kind::NEWS, kind::CHECK, kind::RESUME],
        )?;
        tx.execute("UPDATE runs SET choice=json_remove(choice,'$.reopen') WHERE id=?", [&run.id])?;
        tx.execute(
            "INSERT INTO run_inputs(run_id,kind,text,at) VALUES(?,?,?,?)",
            params![run.id, kind::RESUME,
                "An action was interrupted and its outcome is uncertain. Follow the review note for what remains. Do not repeat the action while its outcome is uncertain.",
                tx.now],
        )?;
    }
    // A failed ask released its place. A waiting or blocked one still holds it.
    if run.kind == RunKind::Ask && event == RunEvent::Retry {
        crate::ask::incoming::admit(&c.k, tx, ws, &run.agent_id, &run.actor)?;
    }
    if let Some(b) = i.budget {
        set_json(tx, &run.id, "budget", &b.or(&run.budget))?;
    }
    let text = match (&note, Sender::of(&c.actor)) {
        (Some(n), Sender::Owner) => format!("The owner asked you to continue: {n}"),
        (None, Sender::Owner) => "The owner asked you to continue.".into(),
        (Some(n), who) => format!("You were asked to continue. {}", mark::said(tx, &who, n)),
        (None, _) => "You were asked to continue.".into(),
    };
    tx.execute(
        "INSERT INTO run_inputs(run_id,kind,ref,text,at) VALUES(?,?,NULL,?,?)",
        params![run.id, kind::MESSAGE, text, tx.now],
    )?;
    crate::queue::owner_origin::save_instruction(tx, c, &run.id, Some(tx.last_insert_rowid()))?;
    if let Some(limit) = over_limit(tx, &get(tx, &run.id)?)? {
        if limit == tools::FAMILY {
            return Err(Error::invalid(tools::FAMILY).recovery(tools::FAMILY_REVIEW));
        }
        return Err(Error::invalid("Say how much more it may use.")
            .recovery("Set a higher total for tool calls, turns, time, tokens or money."));
    }
    tx.execute("UPDATE runs SET error=NULL, stuck=NULL, ended_at=NULL, failures=0, checks=0, resumes=0, tried='[]' WHERE id=?", [&run.id])?;
    hand::join(tx, &run, &c.actor)?;
    waits::drop_all(tx, &run.id, &[WaitKind::Provider, WaitKind::Owner, WaitKind::Time])?;
    if event == RunEvent::Retry {
        tx.advance::<RunMachine>(&run.id, event, note.as_deref())?;
        next(tx, &run.conversation_id)?;
        // The floor may be taken by a newer run; this one was asked for by name, so let it work too.
    }
    kick(tx, &run.id)?;
    crate::task::run_resumed(tx, &run)?;
    get(tx, &run.id)
}

/// Everything a run and the runs under it have used.
pub fn family_used(c: &Connection, id: &str) -> Result<Used> {
    let mut q = c.prepare_cached(
        "WITH RECURSIVE f(id) AS (SELECT ?1 UNION SELECT r.id FROM runs r JOIN f ON r.parent_run_id=f.id) SELECT r.used FROM runs r JOIN f USING(id)",
    )?;
    let mut total = Used::default();
    for row in q.query_map([id], |r| r.get::<_, String>(0))? {
        total.add(&serde_json::from_str::<Used>(&row?)?);
    }
    Ok(total)
}
/// The first limit that has been reached, by this run or by anyone above it.
pub fn over_limit(c: &Connection, run: &Run) -> Result<Option<String>> {
    over_limit_with(c, run, &Used::default())
}
/// The same, with what a turn in progress has used so far.
pub fn over_limit_with(c: &Connection, run: &Run, extra: &Used) -> Result<Option<String>> {
    if let Some(why) = tools::reached(c, &run.id)? {
        return Ok(Some(why.into()));
    }
    while_working(c, run, extra)
}
/// The last admitted call can finish and the model can return its answer.
pub(crate) fn while_working(c: &Connection, run: &Run, extra: &Used) -> Result<Option<String>> {
    let mut at = Some(run.id.clone());
    while let Some(id) = at {
        let r = get(c, &id)?;
        let (b, mut u) = (&r.budget, family_used(c, &id)?);
        u.add(extra);
        let own = id == run.id;
        let whose = if own { "its" } else { "the whole job's" };
        if b.cost_micros.is_some_and(|m| u.cost_micros >= m) {
            return Ok(Some(format!(
                "It used {whose} money limit (${:.2}).",
                b.cost_micros.unwrap_or(0) as f64 / 1e6
            )));
        }
        if b.tokens.is_some_and(|m| u.tokens() >= m) {
            return Ok(Some(format!("It used {whose} limit of {} tokens.", b.tokens.unwrap_or(0))));
        }
        if b.seconds.is_some_and(|m| u.ms >= m.saturating_mul(1000)) {
            return Ok(Some(format!(
                "It used {whose} limit of {} minutes of work.",
                b.seconds.unwrap_or(0).div_ceil(60)
            )));
        }
        if own && b.turns.is_some_and(|m| r.used.turns >= m) {
            return Ok(Some(format!("It used its limit of {} turns.", b.turns.unwrap_or(0))));
        }
        if own && b.turns.is_none() {
            let since: u32 = c.query_row(
                "SELECT coalesce(max(coalesce(turn,?2)),1) FROM run_inputs WHERE run_id=?1 AND kind='message'",
                params![id, r.turn],
                |r| r.get(0),
            )?;
            if r.turn >= since.max(1) + SAFETY_TURNS {
                return Ok(Some(format!(
                    "It worked for {SAFETY_TURNS} turns without finishing, so it was stopped to be safe."
                )));
            }
        }
        at = r.parent_run_id;
    }
    Ok(None)
}

/// How long to wait before trying a provider again after `failures` failures in a row.
pub fn patience(failures: u32) -> i64 {
    (MINUTE / 6) * 4_i64.pow(failures.saturating_sub(1).min(4))
}
