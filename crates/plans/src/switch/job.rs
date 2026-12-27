//! The job that makes everything a person said yes to, or nothing.

use super::make::{begin, make, undo};
use super::{Activation, ActivationEvent, ActivationMachine, ActivationState, line_up, load, made, made_by};
use crate::plan::{self, PlanEvent, PlanMachine, PlanState};
use chausar_kernel::job::Job;
use chausar_kernel::rusqlite::{self, params};
use chausar_kernel::{Actor, Code, Ctx, Error, JobCtx, JobHandler, Kernel, Outcome, Result, Tx, enum_str};
use serde_json::json;

pub struct SwitchOn;

fn get(c: &Ctx, id: &str) -> Result<Activation> {
    c.read(|db| Ok(db.query_row("SELECT * FROM plan_activations WHERE id=?", [id], load)?))
}
/// Try again later, or is it final?
fn passing(e: &Error) -> bool {
    e.code.is_transient() || e.code == Code::Internal
}

#[async_trait::async_trait]
impl JobHandler for SwitchOn {
    async fn run(&self, job: JobCtx) -> Result<Outcome> {
        let id = job.job.payload["activation"].as_str().unwrap_or_default().to_string();
        // The person said yes to every step of this one list, so each is made as they would make it.
        let c = job.ctx.clone().with_actor(Actor::Owner);
        let mut a = get(&c, &id)?;
        if a.state == ActivationState::Working {
            match all(&c, &a).await {
                Ok(()) => return Ok(Outcome::Done(json!({}))),
                Err(e) if passing(&e) && job.job.attempts < job.job.max_attempts => return Err(e),
                Err(e) => failed(&c, &a, &e)?,
            }
            a = get(&c, &id)?;
        }
        if a.state == ActivationState::Undoing {
            back(&c, &a).await?;
        }
        Ok(Outcome::Done(json!({})))
    }
    /// Even taking it back did not work: say what is still there instead of trying for ever.
    async fn gave_up(&self, k: &Kernel, job: &Job, e: &Error) {
        let id = job.payload["activation"].as_str().unwrap_or_default();
        let c = k.ctx(Actor::system(super::JOB), job.workspace_id.as_deref());
        let end = || -> Result<()> {
            let a = get(&c, id)?;
            if a.state == ActivationState::Working {
                return failed(&c, &a, e).and_then(|()| c.write(|tx| line_up(tx, &a.workspace_id, &a.id)));
            }
            if a.state == ActivationState::Undoing {
                let left = c.read(|db| made_by(db, &a.id))?.into_iter().map(|m| m.title).collect();
                undone(&c, &a, left)?;
            }
            Ok(())
        };
        if let Err(e) = end() {
            tracing::error!(activation = id, error = ?e, "switching a plan on could not be ended");
        }
    }
}

/// Every part in its order, each written down as soon as it is there; then everything starts.
async fn all(c: &Ctx, a: &Activation) -> Result<()> {
    for s in &a.steps {
        let there = c.read(|db| made(db, &a.plan_id))?;
        if there.iter().any(|m| m.key == s.key) {
            continue;
        }
        let id = make(c, a, s, &there).await?;
        c.write(|tx| {
            tx.execute(
                "INSERT INTO plan_made(activation_id,key,plan_id,workspace_id,kind,title,made_id,at) VALUES(?,?,?,?,?,?,?,?)",
                params![a.id, s.key, a.plan_id, a.workspace_id, enum_str(&s.kind())?, s.title, id, tx.now],
            )?;
            plan::news(tx, &a.workspace_id, &a.plan_id, None, "step")
        })?;
    }
    let there = c.read(|db| made(db, &a.plan_id))?;
    begin(c, &a.steps, &there).await?;
    c.write(|tx| {
        tx.advance::<ActivationMachine>(&a.id, ActivationEvent::Finish, None)?;
        touch(tx, &a.id)?;
        let r = plan::row(tx, &a.workspace_id, &a.plan_id)?;
        if r.state == PlanState::Ready {
            tx.advance::<PlanMachine>(&a.plan_id, PlanEvent::Activate, None)?;
        }
        tx.execute(
            "UPDATE plans SET started_at=coalesce(started_at,?1), updated_at=?1 WHERE id=?2",
            params![tx.now, a.plan_id],
        )?;
        plan::news(tx, &a.workspace_id, &a.plan_id, r.conversation_id.as_deref(), "switched_on")
    })
}
fn touch(tx: &Tx, id: &str) -> Result<()> {
    tx.execute("UPDATE plan_activations SET updated_at=? WHERE id=?", params![tx.now, id])?;
    Ok(())
}
fn failed(c: &Ctx, a: &Activation, e: &Error) -> Result<()> {
    c.write(|tx| {
        let there = made(tx, &a.plan_id)?;
        let at = a.steps.iter().find(|s| !there.iter().any(|m| m.key == s.key));
        let why = match at {
            Some(s) => format!("{}: {}", s.title, e.message),
            None => e.message.clone(),
        };
        tx.execute("UPDATE plan_activations SET problem=? WHERE id=?", params![why, a.id])?;
        tx.advance::<ActivationMachine>(&a.id, ActivationEvent::Fail, Some(&e.message))?;
        touch(tx, &a.id)?;
        plan::news(tx, &a.workspace_id, &a.plan_id, None, "taking_back")
    })
}

/// Take back what this one made, the last first. What will not go is named.
async fn back(c: &Ctx, a: &Activation) -> Result<()> {
    let mut left = vec![];
    for m in c.read(|db| made_by(db, &a.id))?.into_iter().rev() {
        match undo(c, &m).await {
            Ok(()) => c.write(|tx| {
                tx.execute(
                    "UPDATE plan_made SET removed_at=? WHERE activation_id=? AND key=?",
                    params![tx.now, a.id, m.key],
                )?;
                Ok(())
            })?,
            Err(e) if passing(&e) => return Err(e),
            Err(_) => left.push(m.title),
        }
    }
    undone(c, a, left)
}
/// It is over. What could not be taken away is named, and is the person's own from here.
fn undone(c: &Ctx, a: &Activation, left: Vec<String>) -> Result<()> {
    c.write(|tx| {
        over(tx, &a.id, &left)?;
        let conv = plan::row(tx, &a.workspace_id, &a.plan_id)?.conversation_id;
        plan::news(tx, &a.workspace_id, &a.plan_id, conv.as_deref(), "not_switched_on")
    })
}
fn over(tx: &Tx, id: &str, left: &[String]) -> Result<()> {
    tx.execute(
        "UPDATE plan_made SET removed_at=? WHERE activation_id=? AND removed_at IS NULL",
        params![tx.now, id],
    )?;
    tx.execute(
        "UPDATE plan_activations SET still_there=? WHERE id=?",
        params![serde_json::to_string(left)?, id],
    )?;
    tx.advance::<ActivationMachine>(id, ActivationEvent::Clear, None)?;
    touch(tx, id)
}

/// Activations that were under way when the engine stopped go on.
pub fn resume(k: &Kernel) -> Result<()> {
    k.db().write(|tx| {
        let open: Vec<(String, String)> = {
            let mut q = tx.prepare(
                "SELECT workspace_id, id FROM plan_activations WHERE state IN ('working','undoing')",
            )?;
            q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?
        };
        for (ws, id) in open {
            line_up(tx, &ws, &id)?;
        }
        Ok(())
    })
}
/// A workspace wakes that came from somewhere else. The yes was given there and is none here: what was
/// half made stays and is named, and nothing more is made until the person says yes to a new list.
pub fn arrived(tx: &Tx, ws: &str) -> Result<()> {
    let open: Vec<Activation> = {
        let mut q = tx.prepare(
            "SELECT * FROM plan_activations WHERE workspace_id=? AND state IN ('working','undoing')",
        )?;
        q.query_map([ws], load)?.collect::<rusqlite::Result<_>>()?
    };
    for a in open {
        if a.state == ActivationState::Working {
            let why = "The workspace was moved while the plan was being switched on.";
            tx.execute("UPDATE plan_activations SET problem=? WHERE id=?", params![why, a.id])?;
            tx.advance::<ActivationMachine>(&a.id, ActivationEvent::Fail, Some(why))?;
        }
        let left: Vec<String> = made_by(tx, &a.id)?.into_iter().map(|m| m.title).collect();
        over(tx, &a.id, &left)?;
    }
    Ok(())
}
