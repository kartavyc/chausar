//! What a working agent can do about its own work: plan, report, wait, ask, show, and talk to
//! teammates. Each call belongs to the run it comes from. Those that only touch that run are reads:
//! an agent needs no permission to plan, ask or show, just as it needs none to answer.

use crate::plan;
use crate::run::live::Live;
use crate::run::waits::{self, WaitKind};
use crate::run::{self, Run};
use crate::toolbox;
use crate::types::*;
use crate::view::Show;
use chausar_kernel::{Code, Ctx, Error, MINUTE, Ms, Op, Result, Setup, new_id};
use rusqlite::params;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub(crate) mod local_file;
pub(crate) mod private_input;
pub(crate) mod question;
pub(crate) mod saved_account;
pub(crate) mod teammate;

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
    /// Wait for this routine to run instead of for a time. `minutes` or `until` then say how long to
    /// wait at most.
    #[serde(default)]
    pub routine_id: Option<String>,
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
    /// The ordinary question. Leave this empty when sensitive is true.
    pub question: String,
    /// The input is private or secret. This shows safe sign-in guidance only and never asks for a reply.
    #[serde(default)]
    pub sensitive: bool,
    /// In the first turn of a paired member's direct chat, request one local UTF-8 text file by basename.
    /// The person chooses whether to share it. Never include a path.
    pub file_name: Option<String>,
    /// Keep the question with people, even on delegated work.
    #[serde(default)]
    pub person_only: bool,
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
pub(crate) fn show(c: &Ctx, run: &Run, item: Option<&str>, part: Part) -> Result<()> {
    let writer =
        c.k.ext::<Live>()
            .and_then(|l| l.writer(&run.id))
            .ok_or_else(|| Error::new(Code::Cancelled, "This work was stopped."))?;
    writer.add(item, part)
}

pub(crate) fn register(s: &mut Setup) {
    s.provide(std::sync::Arc::new(local_file::PendingFiles::default()));
    saved_account::register(s);
    let o = &mut s.ops;
    o.add(
        Op::read("runs.plan", "Set your plan").describe("Show your steps to the owner and keep them current. Pass the whole list each time, with one step `active`. If the owner requires a plan first, this asks for their yes, and nothing that changes anything works until they give it."),
        |c: Ctx, i: PlanSet| async move { plan::set(&c, i.steps).await },
    );
    o.add(
        Op::read("runs.report", "Say you are stuck").describe("Use only when you cannot get further by yourself: say what is in the way and what would clear it. Then give a short answer and end your turn."),
        |c: Ctx, i: RunReport| async move {
            let run = run::current(&c)?;
            let mut why = needed(&i.blocked, "Say what is in the way.")?;
            if let Some(t) = i.tried.filter(|t| !t.trim().is_empty()) {
                why += &format!(" Tried: {t}");
            }
            c.write(|tx| {
                if c.actor.agent_id() != Some(run.agent_id.as_str())
                    || c.workspace()? != run.workspace_id
                    || !run::holds(tx, &run.id, run.turn)?
                    || run.task_id.as_deref().is_some_and(|id| {
                        !crate::task::get(tx, id).is_ok_and(|task| task.is_attempt(&run))
                    })
                {
                    return Err(Error::new(Code::Cancelled, "This work was stopped."));
                }
                tx.execute("UPDATE runs SET stuck=? WHERE id=?", params![brief(&why, 1000), run.id])?;
                Ok(())
            })?;
            Ok(told("Noted. Tell the owner in a sentence or two and end your turn. You continue when it is cleared."))
        },
    );
    o.add(
        Op::read("runs.wait", "Wait for something").describe("Continue by yourself later: after some minutes, at a time, or when a routine has run. For a routine give routine_id: the one already under way or that you just ran, else its next time. This chat shows one card that follows it, and the routine still reports where it always does. You do not need this for teammates, approvals or connections you already wait for. End your turn after calling it."),
        |c: Ctx, i: RunWait| async move {
            let run = run::current(&c)?;
            let what = needed(&i.what, "Say what you are waiting for.")?;
            let at = i.until.or(i.minutes.map(|m| c.k.now() + i64::from(m) * MINUTE));
            let routine = i.routine_id.as_deref().map(str::trim).filter(|r| !r.is_empty());
            // A routine that never comes round must not hold the work for ever.
            let at = at.or(routine.map(|_| c.k.now() + 90 * chausar_kernel::DAY));
            let Some(at) = at else {
                if run.waiting.is_empty() {
                    return Err(Error::invalid("Say for how long: minutes or until."));
                }
                return Ok(told("You are already waiting for that. End your turn now and you will be told."));
            };
            if at < c.k.now() || at > c.k.now() + 90 * chausar_kernel::DAY {
                return Err(Error::invalid("Choose a time from now to 90 days ahead."));
            }
            if let Some(routine) = routine {
                return run::wait_for_routine(&c, &run, routine, at);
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
    question::register(o);
    local_file::register(o);
    teammate::register(o);
    run::routine_report::register(o);
}
