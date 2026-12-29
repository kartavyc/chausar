//! Plan first: an agent that has to show its plan changes nothing before the owner's yes to it.
//!
//! One rule, worked out from the record every time it is asked: **if the agent is plan-first now, a
//! call that changes anything needs an approved plan belonging to this run.** Nothing is copied onto
//! a run when it starts, waits, fails or goes on, so a new kind of run has nothing to forget.
//!
//! - The door is the kernel's (`Setup::gate`): every call of an agent passes it, also one that was
//!   approved earlier. A program's own tools, which the engine cannot see, are held in `free`.
//! - Approved means: the owner said yes to a question whose id carries the fingerprint of exactly
//!   the text they read, and the plan on record still reads the same.
//! - Work that another run asked for also answers to that run, up to the first.

pub mod free;

use crate::message;
use crate::own::{MessageAnswer, Told, told};
use crate::run::live::{self, Live};
use crate::run::waits::{self, WaitEvent, WaitKind, WaitMachine, kind};
use crate::run::{self, OPEN, Run};
use crate::types::*;
use chausar_kernel::{Actor, Code, Ctx, Error, NewEvent, Result, Tx, new_id};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};

/// The two answers that count on a plan. Anything else the owner writes is a change they want.
pub const YES: &str = "Yes, start";
pub const NO: &str = "No, I want changes";
/// A plan question's id starts with this; only the engine makes one.
const ASK: &str = "pln";
/// A step the owner can read. Nothing is cut off in the question, so a longer one is refused.
const STEP: usize = 300;

/// Why a plan question can no longer be answered, as the person who still sees it reads it.
pub(crate) struct Gone {
    pub why: &'static str,
}
/// The same for a turn that was cut off because its program had tools of its own.
pub(crate) const FIRST: Gone = Gone { why: "The plan comes first now, so this was stopped where it was." };
const CHANGED: Gone = Gone { why: "The plan has changed." };
const NOT_WANTED: Gone = Gone { why: "No plan is needed any more." };
const ENDED: Gone = Gone { why: "This work has stopped." };
const MOVED_ON: Gone = Gone { why: "The work has moved on since this was asked." };

/// Where work of a plan-first agent stands. Worked out when it is read, never stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PlanGate {
    /// It must show its plan; nothing is asked yet.
    Needed,
    /// The plan is with the owner.
    Asked,
    /// The owner said yes to the plan as it stands.
    Approved,
}

/// Exactly what the owner reads before they say yes.
fn text(steps: &[PlanStep]) -> String {
    let list: Vec<String> =
        steps.iter().enumerate().map(|(n, s)| format!("{}. {}", n + 1, line(&s.text))).collect();
    format!(
        "Start with this plan?\n{}\nAfter your yes it may do anything it is allowed to do, not only these steps.",
        list.join("\n")
    )
}
/// One step on one line, without characters that cannot be seen or that turn the writing round.
/// Joiners stay: Hindi needs them.
fn line(step: &str) -> String {
    let hidden = |c: char| {
        matches!(c, '\u{ad}' | '\u{61c}' | '\u{180e}' | '\u{200b}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}' | '\u{e0000}'..='\u{e007f}')
            || c.is_control() && !c.is_whitespace()
    };
    step.chars().filter(|c| !hidden(*c)).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ")
}
fn print(text: &str) -> String {
    hex::encode(Sha256::digest(text))[..32].to_string()
}
/// The fingerprint a question's id carries.
fn named(question: &str) -> Option<&str> {
    question.strip_prefix(ASK)?.strip_prefix('_')?.split_once('_').map(|(print, _)| print)
}
pub fn is_one(question: &str) -> bool {
    question.starts_with(ASK)
}
/// The plan question a wait is for.
pub(crate) fn asked_by(wait: &str) -> Option<&str> {
    wait.strip_prefix("question:").filter(|q| is_one(q))
}

/// Whether the owner said yes to this run's plan as it stands. `runs.plan_gate` holds the question
/// they answered; anything else in it, as from an older version, is no yes.
fn approved(c: &Connection, run: &str) -> Result<bool> {
    let row: Option<(Option<String>, String)> = c
        .prepare_cached("SELECT plan_gate, plan FROM runs WHERE id=?")?
        .query_row([run], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?;
    let Some((Some(question), plan)) = row else { return Ok(false) };
    let steps: Vec<PlanStep> = serde_json::from_str(&plan)?;
    Ok(named(&question) == Some(print(&text(&steps)).as_str()))
}
fn is_plan_first(c: &Connection, agent: &str) -> Result<bool> {
    let on: Option<bool> = c
        .prepare_cached("SELECT coalesce(json_extract(profile,'$.plan_first'),0) FROM agents WHERE id=?")?
        .query_row([agent], |r| r.get(0))
        .optional()?;
    Ok(on.unwrap_or(false))
}
/// The rule. A run with a yes of its own may go ahead. Otherwise nobody it works for, itself first,
/// may be an agent that still owes the owner a plan.
pub fn closed(c: &Connection, agent: &str, run: &str) -> Result<bool> {
    if approved(c, run)? {
        return Ok(false);
    }
    if is_plan_first(c, agent)? {
        return Ok(true);
    }
    let mut next = Some(run.to_string());
    while let Some(id) = next {
        let row: Option<(String, Option<String>)> = c
            .prepare_cached("SELECT agent_id, parent_run_id FROM runs WHERE id=?")?
            .query_row([&id], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()?;
        let Some((agent, parent)) = row else { break };
        if is_plan_first(c, &agent)? && !approved(c, &id)? {
            return Ok(true);
        }
        next = parent;
    }
    Ok(false)
}
/// The kernel asks this for every call that would change anything.
pub fn gate(c: &Connection, actor: &Actor) -> Result<Option<Error>> {
    let Actor::Agent { agent_id, run_id } = actor else { return Ok(None) };
    Ok(closed(c, agent_id, run_id)?.then(|| {
        Error::new(Code::Denied, "The owner wants to see your plan before anything is changed.")
            .recovery("Show your steps with runs.plan and end your turn. You continue when they say yes.")
    }))
}
/// For people and prompts. `None` when nobody asked for a plan, or there is nothing to change with.
pub fn stands(c: &Connection, run: &Run) -> Result<Option<PlanGate>> {
    if run.tools.as_ref().is_some_and(Vec::is_empty) {
        return Ok(None);
    }
    if closed(c, &run.agent_id, &run.id)? {
        let asked = run.waiting.iter().any(|w| asked_by(&w.key).is_some());
        return Ok(Some(if asked { PlanGate::Asked } else { PlanGate::Needed }));
    }
    Ok((is_plan_first(c, &run.agent_id)? || approved(c, &run.id)?).then_some(PlanGate::Approved))
}

/// A plan question as it stands in the conversation.
struct Asked {
    run: String,
    conversation: String,
    message: String,
    index: u32,
    part: Part,
}
fn question(c: &Connection, ws: &str, id: &str) -> Result<Option<Asked>> {
    let row = c
        .prepare_cached(
            "SELECT p.message_id, p.idx, p.body, m.conversation_id, w.run_id FROM run_waits w JOIN messages m ON m.run_id=w.run_id JOIN message_parts p ON p.message_id=m.id
             WHERE w.key=?1 AND w.workspace_id=?2 AND p.item=?3",
        )?
        .query_row(params![format!("question:{id}"), ws, id], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get::<_, String>(2)?, r.get(3)?, r.get(4)?))
        })
        .optional()?;
    let Some((message, index, body, conversation, run)) = row else { return Ok(None) };
    Ok(Some(Asked { run, conversation, message, index, part: serde_json::from_str(&body)? }))
}
impl Asked {
    /// Save it with an answer, or with the reason it needs none any more.
    fn settle(&self, tx: &Tx, ws: &str, said: Option<&str>, why: Option<&str>) -> Result<Part> {
        let mut part = self.part.clone();
        if let Part::Question { answer, answered_by, gone, .. } = &mut part {
            *answer = said.map(str::to_string);
            // Only the owner gets this far (`answer`).
            *answered_by = said.map(|_| Sender::Owner);
            *gone = why.map(str::to_string);
        }
        message::set_part(tx, &self.message, self.index, &part)?;
        message::index(tx, &self.message)?;
        let of = json!({ "conversation_id": self.conversation });
        tx.emit(NewEvent::new(ws, "messages", "updated", &self.message, of))?;
        Ok(part)
    }
    fn words(&self) -> (&str, Option<&str>, Option<&str>) {
        match &self.part {
            Part::Question { text, answer, gone, .. } => (text, answer.as_deref(), gone.as_deref()),
            _ => ("", None, None),
        }
    }
}
/// The work ended, and with it the wait for an answer.
pub(crate) fn dropped(tx: &Tx, run: &str, wait: &str) -> Result<()> {
    let Some(id) = asked_by(wait) else { return Ok(()) };
    let ws: String = tx.query_row("SELECT workspace_id FROM runs WHERE id=?", [run], |r| r.get(0))?;
    close(tx, &ws, id, &ENDED)
}
fn close(tx: &Tx, ws: &str, id: &str, gone: &Gone) -> Result<()> {
    if let Some(q) = question(tx, ws, id)?
        && let (_, None, None) = q.words()
    {
        q.settle(tx, ws, None, Some(gone.why))?;
    }
    Ok(())
}
/// Take back the run's open plan question. True if there was one.
fn withdraw(tx: &Tx, run: &str, gone: &Gone) -> Result<bool> {
    let ws: String = tx.query_row("SELECT workspace_id FROM runs WHERE id=?", [run], |r| r.get(0))?;
    let mut any = false;
    for w in waits::open(tx, run)? {
        let Some(id) = asked_by(&w.key) else { continue };
        close(tx, &ws, id, gone)?;
        tx.advance::<WaitMachine>(&w.id, WaitEvent::Drop, Some(gone.why))?;
        any = true;
    }
    Ok(any)
}

/// What `runs.plan` does next, decided in the transaction that saved the plan.
enum Next {
    Nothing(u64),
    /// The same plan is with the owner already.
    Waits,
    /// The program in this turn has tools of its own. They go first, and the turn with them.
    Later,
    Ask(String),
}
/// Set the run's plan, and put it to the owner when nothing may change before their yes. A plan that
/// reads differently is another plan: it takes back the open question, and a yes to the old one.
pub async fn set(c: &Ctx, steps: Vec<PlanStep>) -> Result<Told> {
    let run = run::current(c)?;
    if steps.is_empty() || steps.len() > 30 {
        return Err(Error::invalid("A plan has 1 to 30 steps."));
    }
    if steps.iter().any(|s| line(&s.text).is_empty() || line(&s.text).chars().count() > STEP) {
        return Err(Error::invalid(format!(
            "Each step of a plan is one sentence of at most {STEP} characters."
        )));
    }
    let live = c.k.ext::<Live>().ok_or_else(|| Error::internal("agents module is not registered"))?;
    let text = text(&steps);
    let writer =
        live.writer_for(&run).ok_or_else(|| Error::new(Code::Cancelled, "This work was stopped."))?;
    let step = steps.iter().find(|s| s.state == "active").map(|s| s.text.clone());
    let next = writer.plan(c, steps, |tx| {
        let now = run::get(tx, &run.id)?;
        let mine = print(&text);
        // A yes is to one plan. Going back to it later is asking again.
        let other = format!("{ASK}_{mine}_%");
        tx.execute("UPDATE runs SET plan_gate=NULL WHERE id=? AND plan_gate NOT LIKE ?", [&run.id, &other])?;
        tx.emit(NewEvent::new(&run.workspace_id, "runs", "plan", &run.id, json!({})))?;
        if !closed(tx, &run.agent_id, &run.id)? {
            let pause = if run.plan.is_empty() && now.plan_gate.is_none() {
                let agent = crate::agent::in_workspace(tx, &run.workspace_id, &run.agent_id)?;
                crate::agent::opening::pause(tx, &now, &agent.profile)?.unwrap_or(0)
            } else {
                0
            };
            return Ok(Next::Nothing(pause));
        }
        for w in &now.waiting {
            let Some(id) = asked_by(&w.key).filter(|q| named(q) == Some(mine.as_str())) else { continue };
            // One that never reached the conversation is put again.
            if question(tx, &run.workspace_id, id)?.is_some() {
                return Ok(Next::Waits);
            }
        }
        withdraw(tx, &run.id, &CHANGED)?;
        if live.free.used(&run.id) {
            return Ok(Next::Later);
        }
        let id = new_id(&format!("{ASK}_{mine}"));
        waits::on(tx, &run, WaitKind::Owner, &format!("question:{id}"), "Your yes to its plan", None)?;
        Ok(Next::Ask(id))
    })?;
    live::signal(&c.k, &run, step);
    let id = match next {
        Next::Nothing(seconds) => {
            // Give the reader a moment with the first outline. Only this tool
            // response waits. Never schedule a continuation or answer a question.
            if seconds > 0 {
                tokio::select! {
                    _ = c.cancel.cancelled() => return Err(Error::new(Code::Cancelled, "This work was stopped.")),
                    _ = tokio::time::sleep(std::time::Duration::from_secs(seconds)) => {}
                }
            }
            return Ok(told("Noted."));
        }
        Next::Waits => {
            return Ok(told(
                "Noted. The owner has not answered yet, and nothing starts before they say yes. End your turn.",
            ));
        }
        Next::Later => {
            return Ok(told(
                "This is another plan, so it needs the owner's yes. Show it again when you are asked to go on.",
            ));
        }
        Next::Ask(id) => id,
    };
    let options = vec![YES.into(), NO.into()];
    let part = Part::Question {
        id: id.clone(),
        text: text.clone(),
        options,
        multiple: false,
        answer: None,
        answered_by: None,
        gone: None,
    };
    writer.add(Some(&id), part)?;
    c.write(|tx| tx.emit(NewEvent::new(&run.workspace_id, "messages", "question", &id, json!({ "conversation_id": run.conversation_id, "run_id": run.id, "agent_id": run.agent_id, "text": brief(&text, 200) }))))?;
    Ok(told(
        "Your plan is with the owner. Nothing that changes anything works until they say yes: you may still look things up. End your turn now; you will be told what they say.",
    ))
}

/// The owner answers a plan question. A yes counts only for the plan they read: the question must
/// still be open, its text must be what its id was made from, and the plan on record must read so too.
pub fn answer(c: &Ctx, i: &MessageAnswer) -> Result<()> {
    if !matches!(c.actor, Actor::Owner) {
        return Err(Error::new(Code::Denied, "Only the owner can say yes to a plan.")
            .recovery("Ask the owner to answer it."));
    }
    let ws = c.workspace()?.to_string();
    let said = needed(&i.answer, "Write an answer.")?;
    let key = format!("question:{}", i.id);
    let (q, part) = c.write(|tx| {
        let q = question(tx, &ws, &i.id)?.ok_or_else(|| Error::not_found("question", &i.id))?;
        let (read, answered, gone) = q.words();
        if answered.is_some() {
            return Err(Error::conflict("That question is already answered."));
        }
        let read = print(read);
        let run = run::get(tx, &q.run)?;
        let waits = run.waiting.iter().any(|w| w.key == key);
        if !waits || named(&i.id) != Some(read.as_str()) || read != print(&text(&run.plan)) {
            let why = gone.unwrap_or(CHANGED.why).to_string();
            // The words in it changed under it, as when somebody was forgotten: it is put again.
            if waits && withdraw(tx, &run.id, &CHANGED)? {
                waits::tell(tx, &run.id, kind::NEWS, None, "Your plan no longer reads as the owner saw it, so it was not started. Show it again with runs.plan and end your turn.")?;
            }
            return Ok(Err(Error::conflict(why).recovery("Nothing was started. Look at the conversation for what it wants to do now.")));
        }
        let part = q.settle(tx, &ws, Some(&said), None)?;
        let yes = said == YES;
        let yes_to = yes.then_some(&i.id);
        tx.execute("UPDATE runs SET plan_gate=?, updated_at=? WHERE id=?", params![yes_to, tx.now, run.id])?;
        let text = if yes {
            "The owner said yes to your plan. Start now, and keep your plan current with runs.plan: mark what is done. A step that reads differently is another plan and needs their yes again.".into()
        } else {
            format!("The owner wants changes to your plan:\n{}\nShow a new plan with runs.plan and end your turn. Nothing that changes anything works until they say yes.", crate::mark::note("the owner", &brief(&said, 600)))
        };
        waits::met_from(tx, &key, kind::NEWS, &text, Some(c))?;
        Ok(Ok((q, part)))
    })??;
    live::signal_part(&c.k, &ws, &q.conversation, &q.message, q.index, &part);
    Ok(())
}

/// Somebody other than the owner joined this work. What the owner said yes to, or is being asked,
/// was the plan without them.
pub fn joined(tx: &Tx, run: &str) -> Result<()> {
    let had = tx.execute("UPDATE runs SET plan_gate=NULL WHERE id=? AND plan_gate IS NOT NULL", [run])? > 0;
    if withdraw(tx, run, &MOVED_ON)? || had {
        let ws: String = tx.query_row("SELECT workspace_id FROM runs WHERE id=?", [run], |r| r.get(0))?;
        tx.emit(NewEvent::new(&ws, "runs", "plan", run, json!({})))?;
        waits::tell(
            tx,
            run,
            kind::NEWS,
            None,
            "Somebody other than the owner has joined this work, so it needs the owner's yes again. Show your plan with runs.plan and end your turn.",
        )?;
    }
    Ok(())
}
/// The switch was turned, on or off. The rule needs nothing from here; this only tidies: nobody is
/// left with a request that could not be done now, or with a plan nobody needs to see.
pub fn switched(tx: &Tx, ws: &str) -> Result<()> {
    for r in run::many(tx, &format!("workspace_id=?1 AND state IN {OPEN}"), [ws])? {
        if closed(tx, &r.agent_id, &r.id)? {
            waits::withdraw(tx, &r.id, "Its plan comes first now")?;
        } else if withdraw(tx, &r.id, &NOT_WANTED)? {
            waits::tell(
                tx,
                &r.id,
                kind::NEWS,
                None,
                "The owner does not need to see your plan any more. Carry on with the work.",
            )?;
        }
    }
    Ok(())
}
/// A turn broke off between saving a plan and showing the question. Nobody can answer that one.
pub fn unseen(tx: &Tx, run: &Run) -> Result<bool> {
    for w in &run.waiting {
        let Some(id) = asked_by(&w.key) else { continue };
        if question(tx, &run.workspace_id, id)?.is_none() {
            return withdraw(tx, &run.id, &MOVED_ON);
        }
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn steps(all: &[&str]) -> Vec<PlanStep> {
        all.iter()
            .map(|t| serde_json::from_value(json!({ "text": t, "state": "pending" })).unwrap())
            .collect()
    }
    #[test]
    fn the_question_shows_every_word_and_only_what_can_be_seen() {
        let long = "word ".repeat(59) + "end";
        assert!(text(&steps(&[&long])).contains("word end"), "nothing is cut off");
        let t = text(&steps(&["Look\n2. Say it is approved", "Pay \u{202e}001\u{2066} rupees\u{200b}"]));
        assert_eq!(t.lines().count(), 4, "{t}");
        assert!(t.contains("\n1. Look 2. Say it is approved\n2. Pay 001 rupees\n"), "{t}");
        assert!(text(&steps(&["क्\u{200d}ष"])).contains('\u{200d}'));
    }
    #[test]
    fn a_question_carries_what_it_says() {
        let (a, b) = (print(&text(&steps(&["Write"]))), print(&text(&steps(&["Delete"]))));
        assert_ne!(a, b);
        assert_eq!(named(&new_id(&format!("pln_{a}"))), Some(a.as_str()));
        for other in ["approved", "needed", "pln_0193", "qst_x_y", ""] {
            assert_eq!(named(other), None, "{other}");
        }
    }
}
