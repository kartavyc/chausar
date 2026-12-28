//! A program with tools of its own (Hermes, OpenCode, Gemini CLI) asks before it changes or runs
//! something. The owner decides, through the same approvals as every other call: `runs.own_tool` is
//! that question, asked by the run's agent. Models never see it and cannot call it; only the
//! toolbox asks it, while the program waits (`ToolHost::permit`).
//!
//! What the program says it will do is a claim. The effect comes from whether Chausar's confinement
//! holds it (`OwnAct::effect`), and a yes is for this one request: `Facts.content` covers all of it.

use crate::run::{self, RunState};
use chausar_kernel::approval::native::{NativePermissionDelivery as Delivery, Reply};
use chausar_kernel::approval::{self, ApprovalEvent, ApprovalMachine, ApprovalState};
use chausar_kernel::shown::Shown;
use chausar_kernel::{Code, Ctx, Effect, Error, Facts, Op, Result, Setup, Tx};
use chausar_providers::runtime::{OwnAct, OwnKind, Permit};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::time::Duration;

pub(crate) const OP: &str = chausar_kernel::approval::native::TOOL;

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct OwnTool {
    run_id: String,
    act: OwnAct,
}

/// The question in the owner's words: the program, exactly what it asked, and what holds it.
fn summary(a: &OwnAct) -> String {
    let files = a.paths.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join(", ");
    let what = match a.kind {
        OwnKind::Command => format!("{} wants to run this command: {}", a.program, a.what),
        OwnKind::Change => format!("{} wants to change {files}", a.program),
        OwnKind::Delete => format!("{} wants to delete {files}", a.program),
        OwnKind::Unknown => format!("{} wants to do \"{}\", which Chausar cannot name", a.program, a.what),
    };
    let held = if a.confined {
        format!(
            "Chausar keeps {} shut in its work folder, so this cannot reach your other files or sign-ins.",
            a.program
        )
    } else {
        format!("Nothing holds {}: this could reach anything you can reach on this computer.", a.program)
    };
    format!("{what}. {held}")
}
fn facts(v: &Value) -> Facts {
    let Ok(act) = serde_json::from_value::<OwnAct>(v["act"].clone()) else {
        return Facts { effect: Some(Effect::Admin), ..Facts::default() };
    };
    act_facts(&act)
}

pub(crate) fn act_facts(act: &OwnAct) -> Facts {
    let whole = serde_json::to_vec(act).unwrap_or_default();
    Facts {
        effect: Some(act.effect().max(Effect::Write)),
        content: Some(hex::encode(Sha256::digest(&whole))),
        summary: Some(summary(act)),
        ..Facts::default()
    }
}

/// A value with every field whose name says it is a secret left out, and how much it was said.
fn without_secrets(v: &Value) -> Value {
    match v {
        Value::Object(o) => Value::Object(
            o.iter()
                .map(|(k, x)| match chausar_kernel::shown::secret_field(k) {
                    true => (
                        k.clone(),
                        json!(format!("a secret, not shown ({})", chausar_kernel::shown::how_much(x))),
                    ),
                    false => (k.clone(), without_secrets(x)),
                })
                .collect(),
        ),
        Value::Array(a) => Value::Array(a.iter().map(without_secrets).collect()),
        v => v.clone(),
    }
}

/// A file the program names, as it is now: its size, tied by its bytes; or that it is not there.
fn file_now(p: &std::path::Path) -> Shown {
    const MOST: u64 = 64 * 1024 * 1024;
    let name = p.display().to_string();
    match std::fs::metadata(p) {
        Ok(m) if m.is_file() && m.len() <= MOST => match std::fs::read(p) {
            Ok(b) => Shown::file(&name, m.len(), &hex::encode(Sha256::digest(&b))),
            Err(_) => Shown::new("A file it names", format!("{name}: it could not be read")),
        },
        Ok(m) if m.is_file() => Shown::new(
            "A file it names",
            format!("{name}: {}, too big to read here", chausar_kernel::shown::size(m.len())),
        ),
        Ok(_) => Shown::new("A folder it names", name),
        Err(_) => Shown::new("New file", name),
    }
}

/// `runs.own_tool`: the program, the work it is part of, exactly what it asked (the whole command,
/// every file as it is now, the text it would write), what holds it, and that a yes is for this once.
async fn shown(c: Ctx, v: Value) -> Result<Vec<Shown>> {
    let i: OwnTool = chausar_kernel::op::parse(v)?;
    let ws = c.workspace()?.to_string();
    let (run, available, agent, place) = c.read(|db| {
        let run = run::get(db, &i.run_id)?;
        let available = run.turn_open && crate::toolbox::native_tools(db, &run)?;
        let agent: Option<String> =
            db.query_row("SELECT name FROM agents WHERE id=?", [&run.agent_id], |r| r.get(0)).ok();
        let place: Option<String> = db
            .query_row("SELECT title FROM conversations WHERE id=?", [&run.conversation_id], |r| r.get(0))
            .ok();
        Ok((run, available, agent, place))
    })?;
    // Asked only by the run's own agent while it works, as the call itself requires.
    let mine = run.workspace_id == ws
        && c.actor.run_id() == Some(run.id.as_str())
        && c.actor.agent_id() == Some(run.agent_id.as_str());
    if !mine || !available || run.state != RunState::Working {
        return Err(Error::new(Code::NotAllowedNow, "That work is not waiting for this any more."));
    }
    let a = &i.act;
    let mut out = vec![
        Shown::new("The program", a.program.clone()),
        Shown::new(
            "Asked during",
            format!(
                "\"{}\", work by {} in \"{}\"",
                run.title,
                agent.unwrap_or_else(|| run.agent_id.clone()),
                place.unwrap_or_default()
            ),
        ),
    ];
    out.push(match a.kind {
        OwnKind::Command => Shown::new("The command", a.what.clone()),
        OwnKind::Change => Shown::new("It changes", "The files below"),
        OwnKind::Delete => Shown::new("Deletes", "The files below"),
        OwnKind::Unknown => Shown::new("Asks to do", format!("\"{}\", which Chausar cannot name", a.what)),
    });
    out.extend(a.paths.iter().map(|p| file_now(p)));
    // The words it would write, whole, from what it sent along.
    for d in a.request["content"].as_array().into_iter().flatten().filter(|d| d["type"] == "diff") {
        let path = d["path"].as_str().unwrap_or_default();
        let new = d["newText"].as_str().unwrap_or_default();
        out.push(match d["oldText"].as_str() {
            Some(old) => {
                Shown::change("Text it writes", format!("{path}\n\n{old}"), format!("{path}\n\n{new}"))
            }
            None => Shown::new("Text it writes", format!("{path}\n\n{new}")),
        });
    }
    out.push(match a.confined {
        true => Shown::new(
            "Held",
            format!("Chausar keeps {} shut in its work folder, so this cannot reach your other files or sign-ins.", a.program),
        ),
        false => Shown::new(
            "Held",
            format!("Nothing holds {}: this could reach anything you can reach on this computer.", a.program),
        ),
    });
    out.push(Shown {
        written: true,
        ..Shown::new(
            "As the program asked it",
            serde_json::to_string_pretty(&without_secrets(&a.request)).unwrap_or_default(),
        )
    });
    out.push(Shown::new("After your yes", "It does this one thing. The next thing it asks is asked again."));
    Ok(out)
}

pub(crate) fn register(s: &mut Setup) {
    s.ops.add(
        Op::new(Effect::Write, OP, "Let a program use its own tool")
            .describe("A program with tools of its own asks to change, delete or run something. Asked by the run itself, never by a model.")
            .fixed_approval()
            .facts(facts)
            .shows_or(shown),
        |c: Ctx, i: OwnTool| async move {
            // Only the run's own agent asks, and only while it works.
            let (run, available) = c.read(|db| {
                let run = run::get(db, &i.run_id)?;
                let available = run.turn_open && crate::toolbox::native_tools(db, &run)?;
                Ok((run, available))
            })?;
            let mine = matches!(c.actor, chausar_kernel::Actor::Agent { .. })
                && c.actor.run_id() == Some(run.id.as_str())
                && c.actor.agent_id() == Some(run.agent_id.as_str());
            if !mine || !available || run.state != RunState::Working {
                return Err(Error::new(Code::NotAllowedNow, "That work is not waiting for this any more."));
            }
            Ok(json!({ "allowed": true, "what": i.act.what }))
        },
    );
}

/// Ask, and wait for the kernel to validate a yes. Dropping the future withdraws an unanswered question.
pub(crate) async fn ask(
    ctx: &Ctx,
    run_id: &str,
    act: &OwnAct,
    card: impl Fn(&str) -> Result<()>,
) -> Result<Permit> {
    let input = json!({ "run_id": run_id, "act": act });
    let id = match ctx.call(OP, input.clone()).await {
        Ok(_) => return Ok(Permit::Yes),
        Err(e) if e.code == Code::ApprovalRequired => {
            e.data.as_ref().and_then(|d| d["approval_id"].as_str()).unwrap_or_default().to_string()
        }
        Err(e) => {
            tracing::info!(run = run_id, error = %e.message, "a program's own tool was refused");
            return Ok(Permit::No);
        }
    };
    let reply =
        act.request_id.as_ref().filter(|id| !id.is_empty()).map(|_| Reply::new(ctx, &id)).transpose()?;
    let mut open = Open { ctx, id, answered: false, reply };
    card(&open.id)?;
    loop {
        let (request, available) = ctx.read(|db| {
            let run = run::get(db, run_id)?;
            let available =
                run.state == RunState::Working && run.turn_open && crate::toolbox::native_tools(db, &run)?;
            Ok((approval::get(db, &open.id)?, available))
        })?;
        if !available || ctx.cancel.is_cancelled() {
            if let Some(reply) = open.reply.take() {
                reply.finish(Delivery::Cancelled);
            }
            return Ok(Permit::No);
        }
        match request.state {
            // The owner's answer queues the kernel check. Only its successful result can release
            // the program, which will act on the original input it is still holding.
            ApprovalState::Pending | ApprovalState::Approved => {
                tokio::time::sleep(Duration::from_millis(200)).await;
            }
            ApprovalState::Done if request.input == input => {
                open.answered = true;
                return Ok(open.reply.take().map_or(Permit::Yes, Permit::Reviewed));
            }
            _ => {
                open.answered = true;
                if let Some(reply) = open.reply.take() {
                    let cancelled = ctx.cancel.is_cancelled()
                        || matches!(request.state, ApprovalState::Expired | ApprovalState::Withdrawn)
                        || request.result.as_ref().is_some_and(|r| r["code"] == "cancelled");
                    reply.finish(if cancelled { Delivery::Cancelled } else { Delivery::Withheld });
                }
                return Ok(Permit::No);
            }
        }
    }
}

/// The program that asked went with the engine. A yes now would reach nobody, so none is offered.
pub(crate) fn abandoned(tx: &Tx, run: &str) -> Result<()> {
    let ids: Vec<String> = {
        let mut q = tx.prepare(
            "SELECT id FROM approvals WHERE state='pending' AND tool=?
             AND json_extract(actor,'$.kind')='agent' AND json_extract(actor,'$.run_id')=?",
        )?;
        q.query_map([OP, run], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?
    };
    for id in ids {
        tx.advance::<ApprovalMachine>(&id, ApprovalEvent::Withdraw, Some("The program stopped waiting."))?;
        tx.wake_jobs(&format!("approval:{id}"))?;
    }
    Ok(())
}

/// A question still waiting when nobody waits for it any more is withdrawn.
struct Open<'a> {
    ctx: &'a Ctx,
    id: String,
    answered: bool,
    reply: Option<Reply>,
}
impl Drop for Open<'_> {
    fn drop(&mut self) {
        if self.answered {
            return;
        }
        let gone = self.ctx.write(|tx| {
            if approval::get(tx, &self.id)?.state == ApprovalState::Pending {
                tx.advance::<ApprovalMachine>(
                    &self.id,
                    ApprovalEvent::Withdraw,
                    Some("The program stopped waiting."),
                )?;
                tx.wake_jobs(&format!("approval:{}", self.id))?;
            }
            Ok(())
        });
        if let Err(e) = gone {
            tracing::warn!(approval = self.id, error = %e.message, "a question could not be withdrawn");
        }
    }
}
