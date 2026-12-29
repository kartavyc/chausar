//! One candidate per agent run. The first candidate a run touches is the only one it can see, unless
//! the owner has let that agent work across candidates.

use crate::db::opt;
use chausar_kernel::rusqlite::{Connection, params};
use chausar_kernel::{Actor, Code, Ctx, DONE, Error, Op, Result, Setup};
use schemars::JsonSchema;
use serde::Deserialize;

#[derive(Debug, PartialEq)]
pub enum Scope {
    Everyone,
    /// The run works for this candidate only.
    One(String),
    /// The run has not touched a candidate yet.
    Unset,
}
impl Scope {
    pub fn allows(&self, candidate: Option<&str>) -> bool {
        match (self, candidate) {
            (Scope::Everyone, _) | (_, None) => true,
            (Scope::One(a), Some(b)) => a == b,
            (Scope::Unset, Some(_)) => false,
        }
    }
}

pub fn scope(c: &Ctx) -> Result<Scope> {
    let Actor::Agent { agent_id, run_id } = &c.actor else { return Ok(Scope::Everyone) };
    let ws = c.workspace()?;
    c.read(|db| {
        if let Some(id) = opt(
            db,
            "SELECT candidate_id FROM careers_pins WHERE workspace_id=? AND run_id=?",
            [ws, run_id],
            |r| r.get(0),
        )? {
            return Ok(Scope::One(id));
        }
        let all = opt(
            db,
            "SELECT 1 FROM careers_access WHERE workspace_id=? AND agent_id=? AND mode='all'",
            [ws, agent_id],
            |_| Ok(()),
        )?;
        Ok(if all.is_some() { Scope::Everyone } else { Scope::Unset })
    })
}

pub(crate) fn require_candidate(db: &Connection, ws: &str, candidate: &str) -> Result<()> {
    opt(db, "SELECT 1 FROM careers_candidates WHERE id=? AND workspace_id=?", [candidate, ws], |_| Ok(()))?
        .ok_or_else(|| Error::not_found("candidate", candidate))
}

/// Refuse and record any reach across candidates. Every operation that names a candidate calls this.
pub fn check(c: &Ctx, candidate: &str, what: &str) -> Result<()> {
    crate::policy::check(c, what)?;
    let ws = c.workspace()?.to_string();
    c.read(|db| require_candidate(db, &ws, candidate))?;
    match scope(c)? {
        Scope::Everyone => Ok(()),
        Scope::Unset => {
            let Actor::Agent { run_id, .. } = &c.actor else { return Ok(()) };
            c.write(|tx| {
                tx.execute(
                    "INSERT INTO careers_pins VALUES(?,?,?,?) ON CONFLICT DO NOTHING",
                    params![ws, run_id, candidate, tx.now],
                )?;
                Ok(())
            })?;
            // Two calls of one run may race for the pin; only the winner's candidate is allowed.
            if scope(c)?.allows(Some(candidate)) { Ok(()) } else { refuse(c, &ws, candidate, what) }
        }
        Scope::One(id) if id == candidate => Ok(()),
        Scope::One(_) => refuse(c, &ws, candidate, what),
    }
}
fn refuse(c: &Ctx, ws: &str, candidate: &str, what: &str) -> Result<()> {
    log(c, ws, Some(candidate), what, "this run works for someone else")?;
    Err(Error::new(Code::Denied, "This run is working for a different candidate, so it cannot see this one.")
        .recovery("Start a separate run for the other candidate."))
}
pub fn log(c: &Ctx, ws: &str, candidate: Option<&str>, what: &str, why: &str) -> Result<()> {
    let who = c.actor.to_string();
    c.write(|tx| {
        tx.execute(
            "INSERT INTO careers_refusals(workspace_id,actor,what,candidate_id,why,at) VALUES(?,?,?,?,?,?)",
            params![ws, who, what, candidate, why, tx.now],
        )?;
        Ok(())
    })
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct AccessSave {
    pub agent_id: String,
    /// Let this agent see every candidate. Off means one candidate per run.
    pub everyone: bool,
}
#[derive(Debug, Deserialize, JsonSchema)]
pub struct Pin {
    pub run_id: String,
    pub candidate_id: String,
}
pub fn register(s: &mut Setup) {
    s.ops.add(Op::write("careers.access_save", "Choose which candidates an agent may see").ui_only(), |c: Ctx, i: AccessSave| async move {
        let ws = c.workspace()?.to_string();
        c.write(|tx| {
            tx.execute(
                "INSERT INTO careers_access VALUES(?,?,?,?) ON CONFLICT DO UPDATE SET mode=excluded.mode, at=excluded.at",
                params![ws, i.agent_id, if i.everyone { "all" } else { "one" }, tx.now],
            )?;
            Ok(DONE)
        })
    });
    s.ops.add(
        Op::write("careers.run_pin", "Tie an agent run to one candidate").describe(
            "Used by workflows before they start an agent run, so the run can only ever see this candidate.",
        ),
        |c: Ctx, i: Pin| async move {
            let ws = c.workspace()?.to_string();
            if matches!(c.actor, Actor::Agent { .. }) {
                return Err(Error::new(Code::Denied, "A run cannot choose which candidate it works for."));
            }
            check(&c, &i.candidate_id, "careers.run_pin")?;
            c.write(|tx| {
                tx.execute(
                    "INSERT INTO careers_pins VALUES(?,?,?,?) ON CONFLICT DO NOTHING",
                    params![ws, i.run_id, i.candidate_id, tx.now],
                )?;
                let held: String = tx.query_row(
                    "SELECT candidate_id FROM careers_pins WHERE workspace_id=? AND run_id=?",
                    [&ws, &i.run_id],
                    |r| r.get(0),
                )?;
                if held == i.candidate_id {
                    Ok(DONE)
                } else {
                    Err(Error::conflict("That run is already working for another candidate."))
                }
            })
        },
    );
}
