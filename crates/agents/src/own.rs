//! What a working agent can do about its own work: plan, report, wait, ask, show, and talk to
//! teammates. Each call belongs to the run it comes from. Those that only touch that run are reads:
//! an agent needs no permission to plan, ask or show, just as it needs none to answer.

use crate::agent::{self, AgentState};
use crate::conversation::{self, ConversationKind};
use crate::mark::{self, note};
use crate::message;
use crate::plan;
use crate::run::flow::{self, NewRun};
use crate::run::live::{self, Live};
use crate::run::waits::{self, WaitKind, kind};
use crate::run::{self, Run, RunKind, RunState};
use crate::toolbox;
use crate::types::*;
use crate::view::Show;
use chausar_kernel::{Actor, Code, Ctx, DONE, Error, MINUTE, Ms, NewEvent, Op, Result, Setup, new_id};
use rusqlite::{OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

/// What to do next, in words a model can act on.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Told {
    pub text: String,
}
pub(crate) fn told(text: impl Into<String>) -> Told {
    Told { text: text.into() }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct PlanSet {
    /// Every step in order, each `pending`, `active` or `done`.
    pub steps: Vec<PlanStep>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct RunReport {
    /// What is in the way, and what would clear it.
    pub blocked: String,
    /// What you already tried.
    #[serde(default)]
    pub tried: Option<String>,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct RunWait {
    /// Continue after this many minutes.
    pub minutes: Option<u32>,
    /// Or at this moment, in Unix milliseconds.
    pub until: Option<Ms>,
    /// What you are waiting for, in a few words.
    pub what: String,
    /// Set the timer although you are waiting for teammates too, because the time itself matters.
    #[serde(default)]
    pub anyway: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct OutputRead {
    pub call_id: String,
    #[serde(default)]
    pub offset: usize,
    #[serde(default)]
    pub limit: Option<usize>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct MessageAsk {
    pub question: String,
    /// Answers to choose from, best first.
    #[serde(default)]
    pub options: Vec<String>,
    /// More than one may be chosen.
    #[serde(default)]
    pub multiple: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct MessageAnswer {
    /// The question's id.
    pub id: String,
    pub answer: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct AgentMessage {
    /// Teammate's name or id.
    pub to: String,
    pub text: String,
    /// You need their reply to go on.
    #[serde(default)]
    pub wait: bool,
}

pub(crate) fn show(c: &Ctx, run: &Run, item: Option<&str>, part: Part) -> Result<()> {
    let writer =
        c.k.ext::<Live>()
            .and_then(|l| l.writer(&run.id))
            .ok_or_else(|| Error::new(Code::Cancelled, "This work was stopped."))?;
    writer.add(item, part)
}

/// Pass words to a teammate. If they are the one who asked for this work, they simply hear it.
fn pass_on(c: &Ctx, i: AgentMessage) -> Result<Told> {
    let run = run::current(c)?;
    let ws = c.workspace()?.to_string();
    let text = needed(&i.text, "Write something.")?;
    c.write(|tx| {
        let to = agent::find(tx, &ws, &i.to)?;
        let me = agent::get(tx, &run.agent_id)?;
        if to.id == me.id {
            return Err(Error::invalid("That is you."));
        }
        if to.state != AgentState::Active {
            return Err(Error::new(Code::NotAllowedNow, format!("{} is not taking messages now.", to.name)));
        }
        let heard = mark::said(tx, &Sender::Agent { agent_id: me.id.clone() }, &text);
        let mut up = run.parent_run_id.clone();
        while let Some(id) = up {
            let r = run::get(tx, &id)?;
            if r.agent_id == to.id && waits::tell(tx, &r.id, kind::NEWS, None, &heard)? {
                return Ok(told(format!("{} asked for this work and will see it. Carry on.", to.name)));
            }
            up = r.parent_run_id;
        }
        // One thread for each pair, so they remember what they told each other.
        let about = About { kind: "teammate".into(), id: me.id.clone() };
        let thread: Option<String> = tx
            .query_row(
                "SELECT c.id FROM conversations c JOIN conversation_agents x ON x.conversation_id=c.id WHERE c.workspace_id=?1 AND c.kind='work' AND c.state='open' AND x.agent_id=?2
                 AND json_extract(c.about,'$.type')='teammate' AND json_extract(c.about,'$.id')=?3",
                params![ws, to.id, me.id],
                |r| r.get(0),
            )
            .optional()?;
        let thread = match thread {
            Some(t) => t,
            None => conversation::insert(
                tx,
                &ws,
                conversation::New { title: format!("{} and {}", me.name, to.name), kind: ConversationKind::Work, agent_ids: std::slice::from_ref(&to.id), about: Some(about), parent: None, origin: "agents".into() },
            )?,
        };
        let m = message::insert(tx, message::NewMessage::new(&ws, &thread, &Sender::Agent { agent_id: me.id.clone() }, vec![Part::text(text.clone())]))?;
        let n = NewRun::new(&thread, &to.id, RunKind::Chat, &text, &c.actor).input(kind::MESSAGE, Some(m), text.clone());
        let id = flow::start(tx, &ws, n)?;
        if i.wait {
            waits::on(tx, &run, WaitKind::Task, &format!("run:{id}"), &format!("{} to reply", to.name), None)?;
        }
        flow::next(tx, &thread)?;
        Ok(told(if i.wait {
            format!("Sent. You will be told what {} says. Carry on with anything else, then end your turn.", to.name)
        } else {
            format!("Sent to {}.", to.name)
        }))
    })
}

fn answer(c: &Ctx, i: MessageAnswer) -> Result<()> {
    if plan::is_one(&i.id) {
        return plan::answer(c, &i);
    }
    let ws = c.workspace()?.to_string();
    let answer = needed(&i.answer, "Write an answer.")?;
    let key = format!("question:{}", i.id);
    let (conv, message, index, part) = c.write(|tx| {
        let found: Option<(String, u32, String, String)> = tx
            .query_row(
                "SELECT p.message_id, p.idx, p.body, m.conversation_id FROM run_waits w JOIN messages m ON m.run_id=w.run_id JOIN message_parts p ON p.message_id=m.id
                 WHERE w.key=?1 AND w.workspace_id=?2 AND p.item=?3",
                params![key, ws, i.id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()?;
        let (message, index, body, conv) = found.ok_or_else(|| Error::not_found("question", &i.id))?;
        let mut part: Part = serde_json::from_str(&body)?;
        let asked = match &mut part {
            Part::Question { text, answer: slot, answered_by, .. } => {
                if slot.is_some() {
                    return Err(Error::conflict("That question is already answered."));
                }
                *slot = Some(answer.clone());
                *answered_by = Some(Sender::of(&c.actor));
                text.clone()
            }
            _ => return Err(Error::not_found("question", &i.id)),
        };
        message::set_part(tx, &message, index, &part)?;
        message::index(tx, &message)?;
        let who = Sender::of(&c.actor);
        let heard = match who {
            Sender::Owner => format!("The owner answers: {answer}"),
            _ => mark::said(tx, &who, &answer),
        };
        let text = format!("You asked:\n{}\n{heard}", note("you", &brief(&asked, 400)));
        if waits::met(tx, &key, kind::NEWS, &text)? == 0 {
            // Nobody waits for it any more; it still belongs in the run's next turn if there is one.
            let run: Option<String> = tx.query_row("SELECT run_id FROM messages WHERE id=?", [&message], |r| r.get(0))?;
            if let Some(r) = run {
                waits::tell(tx, &r, kind::NEWS, None, &text)?;
            }
        }
        tx.emit(NewEvent::new(&ws, "messages", "updated", &message, json!({ "conversation_id": conv })))?;
        Ok((conv, message, index, part))
    })?;
    live::signal_part(&c.k, &ws, &conv, &message, index, &part);
    Ok(())
}

pub(crate) fn register(s: &mut Setup) {
    let o = &mut s.ops;
    o.add(
        Op::read("runs.plan", "Set your plan").describe("Show your steps to the owner and keep them current. Pass the whole list each time, with one step `active`. If the owner requires a plan first, this asks for their yes, and nothing that changes anything works until they give it."),
        |c: Ctx, i: PlanSet| async move { plan::set(&c, i.steps) },
    );
    o.add(
        Op::read("runs.report", "Say you are stuck").describe("Use only when you cannot get further by yourself: say what is in the way and what would clear it. Then give a short answer and end your turn."),
        |c: Ctx, i: RunReport| async move {
            let run = run::current(&c)?;
            let mut why = needed(&i.blocked, "Say what is in the way.")?;
            if let Some(t) = i.tried.filter(|t| !t.trim().is_empty()) {
                why += &format!(" Tried: {t}");
            }
            c.write(|tx| Ok(tx.execute("UPDATE runs SET stuck=? WHERE id=?", params![brief(&why, 1000), run.id])?))?;
            Ok(told("Noted. Tell the owner in a sentence or two and end your turn. You continue when it is cleared."))
        },
    );
    o.add(
        Op::read("runs.wait", "Wait for something").describe("Continue by yourself later: after some minutes or at a time. You do not need this for teammates, approvals or connections you already wait for. End your turn after calling it."),
        |c: Ctx, i: RunWait| async move {
            let run = run::current(&c)?;
            let what = needed(&i.what, "Say what you are waiting for.")?;
            let at = i.until.or(i.minutes.map(|m| c.k.now() + i64::from(m) * MINUTE));
            let Some(at) = at else {
                if run.waiting.is_empty() {
                    return Err(Error::invalid("Say for how long: minutes or until."));
                }
                return Ok(told("You are already waiting for that. End your turn now and you will be told."));
            };
            if at < c.k.now() || at > c.k.now() + 90 * chausar_kernel::DAY {
                return Err(Error::invalid("Choose a time from now to 90 days ahead."));
            }
            // A timer for a teammate would hold the work open long after their answer is in.
            let set = c.write(|tx| {
                if !i.anyway && waits::teammates(tx, &run.id)? {
                    return Ok(false);
                }
                waits::on(tx, &run, WaitKind::Time, &format!("time:{}", new_id("t")), &what, Some(at))?;
                Ok(true)
            })?;
            if !set {
                return Ok(told("No timer was set: you are told the moment your teammates finish, so just end your turn. If the time itself matters, for example a reminder, call again with anyway: true."));
            }
            Ok(told("Set. End your turn now; you continue by yourself at that time."))
        },
    );
    o.add(
        Op::read("runs.output", "Read the rest of a long result")
            .describe("The next part of a tool result that was too long to show at once."),
        |c: Ctx, i: OutputRead| async move {
            let run = run::current(&c)?;
            c.read(|db| toolbox::output(db, &run.id, &i.call_id, i.offset, i.limit.unwrap_or(16_000)))
        },
    );
    o.add(
        Op::read("view.show", "Show a table, chart or form")
            .describe("Put something to look at in the conversation: {\"spec\": {\"type\": \"table\", ...}}. Types: stack, row, text, stat, table, chart, list, form, button, image, progress, badge. Buttons and forms name an operation that runs as the owner when pressed. Use it when a picture of the data is clearer than words."),
        |c: Ctx, i: Show| async move {
            let run = run::current(&c)?;
            let mut v = i.spec;
            v.check(&c).await?;
            show(&c, &run, None, Part::View { spec: v })?;
            Ok(told("Shown to the owner. No need to repeat it in words."))
        },
    );
    o.add(
        Op::read("messages.ask", "Ask the owner a question").describe("Only for something the owner alone can decide or know. Offer options when you can, best first. Carry on with anything that does not depend on it, then end your turn; you continue when they answer."),
        |c: Ctx, i: MessageAsk| async move {
            let run = run::current(&c)?;
            let text = needed(&i.question, "Write the question.")?;
            if i.options.len() > 8 {
                return Err(Error::invalid("Offer up to 8 options."));
            }
            let id = new_id("qst");
            c.write(|tx| {
                if run::get(tx, &run.id)?.state != RunState::Working {
                    return Err(Error::new(Code::Cancelled, "This work was stopped."));
                }
                waits::on(tx, &run, WaitKind::Owner, &format!("question:{id}"), &brief(&text, 140), None)
            })?;
            show(&c, &run, Some(&id), Part::Question { id: id.clone(), text: text.clone(), options: i.options, multiple: i.multiple, answer: None, answered_by: None, gone: None })?;
            c.write(|tx| tx.emit(NewEvent::new(&run.workspace_id, "messages", "question", &id, json!({ "conversation_id": run.conversation_id, "run_id": run.id, "agent_id": run.agent_id, "text": brief(&text, 200) }))))?;
            Ok(told("Asked. Carry on with anything that does not depend on the answer, then end your turn. You will be told what they say."))
        },
    );
    o.add(
        Op::write("messages.answer", "Answer an agent's question").ui_only().for_team(),
        |c: Ctx, i: MessageAnswer| async move {
            answer(&c, i)?;
            Ok(DONE)
        },
    );
    o.add(
        Op::write("agents.message", "Message a teammate").describe("Tell or ask another agent something. Set wait when you need the reply. For a piece of work with a result, use tasks.delegate."),
        |c: Ctx, i: AgentMessage| async move {
            if !matches!(c.actor, Actor::Agent { .. }) {
                return Err(Error::invalid("This is how agents talk to each other.").recovery("Use messages.send in a conversation with the agent."));
            }
            pass_on(&c, i)
        },
    );
}
