//! A person and the run that requested this work can race to answer one card.
//! Keep only a reference and a fingerprint in the requester's ordinary input queue.
//! Neither an id from search nor the right agent in a different run is a delegation.

use super::{MessageAnswer, MessageAsk, Told, told};
use crate::context;
use crate::run::live::{self, Live};
use crate::run::waits::{self, WaitEvent, WaitKind, WaitMachine, kind};
use crate::run::{self, Run, RunKind};
use crate::types::{Part, Sender, brief, needed};
use crate::{agent, hand, mark, message, only, plan, redact};
use chausar_kernel::approval::{ApprovalEvent, ApprovalMachine};
use chausar_kernel::op::Registry;
use chausar_kernel::people::agents::AgentLevel;
use chausar_kernel::shown::Shown;
use chausar_kernel::{Actor, Code, Ctx, DONE, Error, Facts, NewEvent, Op, Result, Tx, new_id};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

pub(crate) mod routine;

pub(crate) const ANSWER: &str = "messages.answer_teammate";

fn ask(c: &Ctx, i: MessageAsk) -> Result<Told> {
    let run = run::current(c)?;
    if run.workspace_id != c.workspace()? || c.actor.agent_id() != Some(&run.agent_id) {
        return Err(Error::not_found("run", &run.id));
    }
    if super::private_input::sensitive(&serde_json::to_value(&i)?) {
        let writer =
            c.k.ext::<Live>()
                .and_then(|l| l.writer(&run.id))
                .ok_or_else(|| Error::new(Code::Cancelled, "This work was stopped."))?;
        super::private_input::show(&writer)?;
        return Ok(told(super::private_input::NEXT));
    }
    let text = needed(&i.question, "Write the question.")?;
    if let Some(name) = i.file_name {
        return super::local_file::ask(c, &run, &text, name);
    }
    if i.options.len() > 8 {
        return Err(Error::invalid("Offer up to 8 options."));
    }
    // Oversized questions stay on the person's card instead of silently truncating an option.
    let relay = !i.person_only && text.len() + i.options.iter().map(String::len).sum::<usize>() <= 16_000;
    let id = new_id("qst");
    let part = Part::Question {
        id: id.clone(),
        text: text.clone(),
        options: i.options,
        multiple: i.multiple,
        answer: None,
        answered_by: None,
        gone: None,
    };
    let writer =
        c.k.ext::<Live>()
            .and_then(|l| l.writer(&run.id))
            .ok_or_else(|| Error::new(Code::Cancelled, "This work was stopped."))?;
    writer.question(c, &id, &part, |tx| {
        let key = format!("question:{id}");
        waits::on(tx, &run, WaitKind::Owner, &key, &brief(&text, 140), None)?;
        if relay && let Some(parent) = requester(tx, &run)? {
            waits::tell(tx, &parent, kind::QUESTION, Some(&key), &fingerprint(&part)?)?;
        }
        tx.emit(NewEvent::new(&run.workspace_id, "messages", "question", &id,
            json!({ "conversation_id": run.conversation_id, "run_id": run.id, "agent_id": run.agent_id, "text": brief(&text, 200) })))?;
        Ok(())
    })?;
    Ok(told(
        "Asked. Carry on with anything that does not depend on the answer, then end your turn. You will be told what they say.",
    ))
}

fn fingerprint(part: &Part) -> Result<String> {
    Ok(hex::encode(Sha256::digest(serde_json::to_vec(part)?)))
}

/// Recheck both ends at enqueue, delivery and settlement. A parent pointer alone also
/// exists on fire-and-forget messages, AI calls and work that has since changed hands.
fn requester(db: &Connection, child: &Run) -> Result<Option<String>> {
    let Actor::Agent { agent_id, run_id } = &child.actor else { return Ok(None) };
    if child.parent_run_id.as_ref() != Some(run_id) || agent_id == &child.agent_id {
        return Ok(None);
    }
    let key = match (&child.kind, &child.task_id) {
        (RunKind::Task, Some(id)) if crate::task::still_delegated(db, id, child, run_id)? => {
            format!("task:{id}")
        }
        (RunKind::Chat, None) => format!("run:{}", child.id),
        _ => return Ok(None),
    };
    let eligible: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM runs p
         JOIN run_waits w ON w.run_id=p.id AND w.workspace_id=p.workspace_id AND w.kind='task' AND w.state='open'
         JOIN agents a ON a.id=p.agent_id AND a.workspace_id=p.workspace_id AND a.state='active'
         JOIN conversations pc ON pc.id=p.conversation_id AND pc.workspace_id=p.workspace_id AND pc.state='open'
         JOIN conversation_agents sender ON sender.conversation_id=coalesce(pc.channel_id,pc.id) AND sender.agent_id=a.id
         JOIN runs r ON r.parent_run_id=p.id AND r.workspace_id=p.workspace_id
         JOIN agents b ON b.id=r.agent_id AND b.workspace_id=p.workspace_id AND b.state='active'
         JOIN conversations c ON c.id=r.conversation_id AND c.workspace_id=p.workspace_id AND c.kind='work' AND c.state='open'
         JOIN conversation_agents seat ON seat.conversation_id=c.id AND seat.agent_id=b.id
         WHERE p.id=?1 AND p.agent_id=?2 AND p.workspace_id=?3 AND r.id=?4
         AND p.state IN ('working','waiting','blocked') AND r.state IN ('working','waiting','blocked')
         AND w.key=?5 AND NOT EXISTS (
            SELECT 1 FROM run_inputs i JOIN messages m ON m.id=i.ref
            WHERE i.run_id=r.id AND i.kind='message' AND m.sender IN ('owner','person')
            AND (i.turn IS NULL OR i.turn=r.turn)))",
        params![run_id, agent_id, child.workspace_id, child.id, key], |r| r.get(0))?;
    if !eligible {
        return Ok(None);
    }
    let profile = agent::get(db, agent_id)?.profile;
    let parent = run::get(db, run_id)?;
    let allowed = (profile.tools.is_empty() || only::within(Some(&profile.tools), ANSWER))
        && only::within(parent.tools.as_deref(), ANSWER);
    Ok(allowed.then_some(parent.id))
}

pub(super) struct Question {
    pub(super) wait: String,
    pub(super) child: Run,
    pub(super) message: String,
    pub(super) index: u32,
    pub(super) part: Part,
}

pub(super) fn open(db: &Connection, ws: &str, id: &str) -> Result<Question> {
    let missing = || Error::not_found("question", id);
    if !id.starts_with("qst_") && !super::local_file::is_request(id) && !super::saved_account::is_request(id)
    {
        return Err(missing());
    }
    let (wait, run, message, index, part) = db
        .query_row(
            "SELECT w.id,w.run_id,m.id,p.idx,p.body FROM run_waits w
         JOIN runs r ON r.id=w.run_id AND r.workspace_id=w.workspace_id
         JOIN messages m ON m.run_id=r.id AND m.workspace_id=r.workspace_id
             AND m.conversation_id=r.conversation_id AND m.sender='agent' AND m.agent_id=r.agent_id
         JOIN message_parts p ON p.message_id=m.id
         WHERE w.key=?1 AND w.workspace_id=?2 AND w.kind='owner' AND w.state='open' AND p.item=?3",
            params![format!("question:{id}"), ws, id],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get::<_, String>(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    chausar_kernel::json_col(r, "body")?,
                ))
            },
        )
        .optional()?
        .ok_or_else(missing)?;
    let child = run::in_workspace(db, ws, &run)?;
    if !child.state.is_open()
        || !matches!(&part, Part::Question {id: key, answer: None, gone: None, ..} if key == id)
    {
        return Err(missing());
    }
    Ok(Question { wait, child, message, index, part })
}

impl Question {
    fn words(&self) -> String {
        let Part::Question { text, options, multiple, .. } = &self.part else { unreachable!() };
        let mut body = text.clone();
        if !options.is_empty() {
            body += if *multiple { "\nChoose one or more:" } else { "\nChoose one:" };
            for option in options {
                body += &format!("\n- {option}");
            }
        }
        redact::text(&body)
    }
}

/// Don't wake the requester for a question a person already settled or the child dropped.
pub(crate) fn withdraw(tx: &Tx, child: &str, key: &str) -> Result<()> {
    let Some(id) = key.strip_prefix("question:").filter(|s| s.starts_with("qst_")) else { return Ok(()) };
    // If a wake has already begun, leave its pointer for deliver() to discard before
    // spending a turn. Otherwise remove it before it can wake the requester.
    tx.execute(
        "DELETE FROM run_inputs WHERE run_id=(SELECT p.id FROM runs r JOIN runs p ON p.id=r.parent_run_id
         WHERE r.id=? AND (p.state<>'working' OR p.turn_open=1))
        AND turn IS NULL AND kind=? AND ref=?",
        params![child, kind::QUESTION, key],
    )?;
    // A restricted agent may still be waiting for permission to submit its reply.
    // A stale approval would pin the requesting run even after the task finishes.
    let mut q = tx.prepare_cached(
        "SELECT id FROM approvals WHERE state='pending' AND tool=? AND json_extract(input,'$.id')=?
         AND workspace_id=(SELECT workspace_id FROM runs WHERE id=?)",
    )?;
    let ids = q
        .query_map(params![ANSWER, id, child], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for approval in ids {
        tx.advance::<ApprovalMachine>(&approval, ApprovalEvent::Withdraw, None)?;
        tx.wake_jobs(&format!("approval:{approval}"))?;
    }
    Ok(())
}

const CLOSED: &str = "This question is closed. Send a new message if it still matters.";

/// Nobody waits for the answer any more: newer instructions came, or the work ended. The card says
/// so for good instead of offering an answer that nothing would hear.
pub(crate) fn close(tx: &Tx, run: &str, key: &str) -> Result<()> {
    close_with(tx, run, key, CLOSED)
}

pub(super) fn close_with(tx: &Tx, run: &str, key: &str, reason: &str) -> Result<()> {
    let Some(id) = key.strip_prefix("question:").filter(|s| {
        s.starts_with("qst_") || super::local_file::is_request(s) || super::saved_account::is_request(s)
    }) else {
        return Ok(());
    };
    let found = tx
        .query_row(
            "SELECT m.workspace_id,m.conversation_id,m.id,p.idx,p.body FROM messages m
             JOIN message_parts p ON p.message_id=m.id WHERE m.run_id=? AND p.item=?",
            params![run, id],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, u32>(3)?,
                    chausar_kernel::json_col::<Part>(r, "body")?,
                ))
            },
        )
        .optional()?;
    let Some((ws, conversation, message, index, mut part)) = found else { return Ok(()) };
    let Part::Question { answer: None, gone: gone @ None, .. } = &mut part else { return Ok(()) };
    *gone = Some(reason.into());
    message::set_part(tx, &message, index, &part)?;
    message::index(tx, &message)?;
    let of = json!({ "conversation_id": conversation });
    tx.emit(NewEvent::new(&ws, "messages", "updated", &message, of))?;
    Ok(())
}

/// The message holding a question that was closed without an answer.
fn closed_message(db: &Connection, ws: &str, id: &str) -> Result<Option<String>> {
    Ok(db
        .query_row(
            "SELECT m.id FROM messages m JOIN message_parts p ON p.message_id=m.id
         WHERE m.workspace_id=? AND p.item=? AND p.body->>'$.gone' IS NOT NULL LIMIT 1",
            [ws, id],
            |r| r.get(0),
        )
        .optional()?)
}

fn check_reader(c: &Ctx, tx: &Tx, ws: &str, id: &str, message: &str) -> Result<()> {
    // The question id by itself does not tell the kernel which chat holds the card.
    if !c.k.reader_can_see(tx, &c.actor, message)? {
        return Err(Error::not_found("question", id));
    }
    c.k.check_agent_access(tx, &c.actor, ws, message, AgentLevel::Chat)
}

/// Resolve the pointer immediately before a turn, including one recovered after a crash.
pub(crate) fn deliver(tx: &Tx, parent: &Run, inputs: &mut Vec<context::Told>) -> Result<()> {
    let mut keep = Vec::new();
    for mut input in inputs.drain(..) {
        if input.kind == kind::QUESTION {
            let id = input.reference.as_deref().and_then(|k| k.strip_prefix("question:")).unwrap_or_default();
            let question = match open(tx, &parent.workspace_id, id) {
                Ok(q) => Some(q),
                Err(e) if e.code == Code::NotFound => None,
                Err(e) => return Err(e),
            };
            if let Some(q) = question
                && requester(tx, &q.child)?.as_ref() == Some(&parent.id)
                && fingerprint(&q.part)? == input.text
            {
                let who = Sender::Agent { agent_id: q.child.agent_id.clone() };
                input.text = format!(
                    "A teammate working for you has a question. If you know the answer, use {ANSWER} with id {} and answer. Leave decisions for the owner. The result will follow separately.\n{}",
                    mark::word(id),
                    mark::said(tx, &who, &q.words())
                );
            } else {
                tx.execute("DELETE FROM run_inputs WHERE id=?", [input.id])?;
                continue;
            }
        }
        keep.push(input);
    }
    *inputs = keep;
    Ok(())
}

fn permitted(db: &Connection, c: &Ctx, id: &str) -> Result<Question> {
    let Actor::Agent { agent_id, run_id } = &c.actor else {
        return Err(Error::new(Code::Denied, "Only the agent that asked for this work can answer here."));
    };
    let q = open(db, c.workspace()?, id)?;
    let received: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM run_inputs WHERE run_id=? AND kind=? AND ref=? AND text=? AND turn IS NOT NULL)",
        params![run_id, kind::QUESTION, format!("question:{id}"), fingerprint(&q.part)?], |r| r.get(0))?;
    if !received
        || q.child.actor.agent_id() != Some(agent_id)
        || requester(db, &q.child)?.as_ref() != Some(run_id)
    {
        return Err(Error::not_found("question", id));
    }
    Ok(q)
}

fn answer(c: &Ctx, i: MessageAnswer, teammate: bool) -> Result<()> {
    if super::local_file::is_request(&i.id) || super::saved_account::is_request(&i.id) {
        return Err(Error::not_found("question", &i.id));
    }
    if !teammate && plan::is_one(&i.id) {
        return plan::answer(c, &i);
    }
    let ws = c.workspace()?;
    let answer = needed(&i.answer, "Write an answer.")?;
    let who = Sender::of(&c.actor);
    let q = c.write(|tx| {
        let mut q = if teammate {
            permitted(tx, c, &i.id)?
        } else {
            if i.id.starts_with("qst_")
                && let Some(message) = closed_message(tx, ws, &i.id)?
            {
                check_reader(c, tx, ws, &i.id, &message)?;
                return Err(Error::new(Code::NotAllowedNow, "This question is closed.")
                    .recovery("Send your answer as a new message if it still matters."));
            }
            let q = open(tx, ws, &i.id)?;
            check_reader(c, tx, ws, &i.id, &q.message)?;
            routine::check(&c.k, tx, &q.child)?;
            q
        };
        let answer = if teammate {
            // The requester already shaped this task. Preserve its existing plan unless
            // the requester has since acquired new limits or another author.
            let parent = hand::Hand::of(tx, &c.actor)?;
            let authors = hand::of_run(tx, &q.child.agent_id, &q.child.id)?;
            if parent.is_below(&q.child) || parent.agents.iter().any(|a| !authors.contains(a)) {
                hand::join(tx, &q.child, &c.actor)?;
            }
            redact::text(&answer)
        } else {
            if matches!(c.actor, Actor::Person { .. }) {
                hand::join(tx, &q.child, &c.actor)?;
            }
            answer.clone()
        };
        let Part::Question { text, answer: slot, answered_by, .. } = &mut q.part else { unreachable!() };
        *slot = Some(answer.clone());
        *answered_by = Some(who.clone());
        let heard = match who {
            Sender::Owner => format!("The owner answers: {}", mark::owner_text(&answer)),
            _ => mark::said(tx, &who, &answer),
        };
        let news = format!("You asked:\n{}\n{heard}", mark::note("you", &brief(text, 400)));
        message::set_part(tx, &q.message, q.index, &q.part)?;
        message::index(tx, &q.message)?;
        tx.advance::<WaitMachine>(&q.wait, WaitEvent::Meet, None)?;
        let key = format!("question:{}", i.id);
        withdraw(tx, &q.child.id, &key)?;
        waits::tell_from(tx, &q.child.id, kind::NEWS, Some(&key), &news, (!teammate).then_some(c))?;
        tx.emit(NewEvent::new(
            ws,
            "messages",
            "updated",
            &q.message,
            json!({ "conversation_id": q.child.conversation_id }),
        ))?;
        Ok(q)
    })?;
    live::signal_part(&c.k, ws, &q.child.conversation_id, &q.message, q.index, &q.part);
    Ok(())
}

fn review(c: &Ctx, v: &Value) -> Result<Question> {
    needed(v["answer"].as_str().unwrap_or_default(), "Write an answer.")?;
    c.read(|db| permitted(db, c, v["id"].as_str().unwrap_or_default()))
}

pub(super) fn register(o: &mut Registry) {
    o.add(
        Op::read("messages.ask", "Ask the owner a question")
            .describe("Ask for missing information. On delegated work the requesting agent may also answer. Use person_only for ordinary questions only a person can answer. For private input, use an available secure handoff, or set sensitive to true and leave question empty to show safe guidance. Never put a secret or private prompt in question, options or file_name. Sensitive requests cannot be answered in chat or later. In the first turn of a paired member's direct chat, use file_name with one local UTF-8 text file's basename and question with why you need it. A person chooses whether to share it. End your turn when you need an ordinary answer.")
            .shows_or(|_, input| async move {
                if super::private_input::sensitive(&input) {
                    // Policy must never turn a sensitive request into an approval with raw input.
                    return Err(Error::new(Code::NotAllowedNow, "Use a secure handoff for private input."));
                }
                Ok(chausar_kernel::shown::input_in_words(&input))
            }),
        |c: Ctx, i: MessageAsk| async move { ask(&c, i) },
    );
    o.add(
        Op::write("messages.answer", "Answer an agent's question").ui_only().for_team(),
        |c: Ctx, i: MessageAnswer| async move {
            answer(&c, i, false)?;
            Ok(DONE)
        },
    );
    o.add(
        Op::write(ANSWER, "Answer a teammate's question")
            .describe("Answer one open clarification from work you requested, using the relayed question id. This gives no permission. Leave personal decisions to the owner.")
            .ready(|c, v| async move { review(&c, &v).map(|_| ()) })
            .facts_in(|c, v| async move {
                match review(&c, &v) {
                    Ok(q) => Facts { object_id: Some(q.child.id), content: fingerprint(&q.part).ok(), ..Default::default() },
                    Err(e) => Facts { unread: Some(e), ..Default::default() },
                }
            })
            .shows_or(|c, v| async move {
                let q = review(&c, &v)?;
                let name = c.read(|db| Ok(agent::in_workspace(db, c.workspace()?, &q.child.agent_id)?.name))?;
                Ok(vec![
                    Shown::new("Teammate", name),
                    Shown::new("Question", q.words()),
                    Shown::new("Answer", redact::text(v["answer"].as_str().unwrap_or_default())),
                ])
            }),
        |c: Ctx, i: MessageAnswer| async move { answer(&c, i, true)?; Ok(DONE) },
    );
}
