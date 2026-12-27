//! Whose hand is in a piece of work. Work runs with the least freedom among everyone who wrote it,
//! changed it or started it, however many steps lie between, and its words are shown as theirs.

use crate::agent;
use crate::only;
use crate::run::{self, Run};
use crate::types::Sender;
use chausar_kernel::db::enum_str;
use chausar_kernel::{Actor, Autonomy, Result, Tx};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::json;

/// Who wrote down what a run must achieve.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GoalBy {
    pub by: Sender,
    /// How many of the criteria are theirs, when the agent doing the work added more.
    pub first: Option<usize>,
}
impl Default for GoalBy {
    fn default() -> Self {
        GoalBy { by: Sender::Owner, first: None }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hand {
    pub autonomy: Autonomy,
    /// The only tools it may hand on. None is no limit.
    pub tools: Option<Vec<String>>,
    /// Whose words it holds.
    pub by: Sender,
    /// Every agent among them: permission for one is not permission for what another asked of it.
    #[serde(default)]
    pub agents: Vec<String>,
    /// Every paired device among them. What the owner lets them use here limits the work.
    #[serde(default)]
    pub people: Vec<String>,
    /// A teammate's participation stays with a task even after access ends.
    #[serde(default = "unknown_origin")]
    pub computer_blocked: bool,
    /// A tool chosen for one agent cannot be passed to another.
    #[serde(default)]
    pub mcp_blocked: bool,
}
fn unknown_origin() -> bool {
    true
}
impl Hand {
    pub fn owner() -> Hand {
        Hand {
            autonomy: Autonomy::Autonomous,
            tools: None,
            by: Sender::Owner,
            agents: vec![],
            people: vec![],
            computer_blocked: false,
            mcp_blocked: false,
        }
    }
    pub fn of(c: &Connection, actor: &Actor) -> Result<Hand> {
        let by = Sender::of(actor);
        Ok(match actor {
            Actor::Owner => Hand::owner(),
            Actor::System { .. } => Hand { by, ..Hand::owner() },
            // Nobody but the owner makes an agent act outside without the owner being asked.
            Actor::Person { device_id, .. } => Hand {
                autonomy: Autonomy::Prepare,
                by,
                people: vec![device_id.clone()],
                computer_blocked: true,
                ..Hand::owner()
            },
            Actor::Agent { agent_id, run_id } => Hand {
                autonomy: agent::autonomy(c, agent_id, run_id)?,
                mcp_blocked: crate::queue::request::restricted(c, run_id)?,
                tools: run::get(c, run_id).ok().and_then(|r| r.tools),
                by,
                agents: of_run(c, agent_id, run_id)?,
                people: crate::access::of_run(c, run_id)?,
                // A helper, task or join must never shed a one-run app restriction.
                computer_blocked: crate::queue::computer::restricted(c, run_id)?
                    || c.query_row(
                        "SELECT computer_blocked FROM runs WHERE id=? AND agent_id=?",
                        params![run_id, agent_id],
                        |r| r.get(0),
                    )
                    .optional()?
                    .unwrap_or(true),
            },
            // Worked out at every step from everyone who shaped it.
            Actor::Workflow { reach: Some(r), .. } => Hand {
                autonomy: r.autonomy,
                tools: r.tools.clone(),
                by,
                agents: r.agents.clone(),
                people: vec![],
                computer_blocked: !workflow_access(r),
                mcp_blocked: false,
            },
            Actor::Workflow { reach: None, .. } => Hand { by, ..Hand::owner() },
        })
    }
    /// Someone else set it going: it can do no more than they can, and the words stay whose they were.
    pub fn set_going_by(self, other: &Hand) -> Hand {
        let people = both(self.people(), &other.people());
        Hand {
            autonomy: self.autonomy.min(other.autonomy),
            tools: only::narrow(self.tools, other.tools.as_deref()),
            by: self.by,
            agents: both(self.agents, &other.agents),
            people,
            computer_blocked: self.computer_blocked || other.computer_blocked,
            mcp_blocked: self.mcp_blocked || other.mcp_blocked,
        }
    }
    /// Someone else changed the words. They stay the owner's only if nobody else touched them.
    pub fn rewritten_by(self, other: &Hand) -> Hand {
        let by = if other.by == Sender::Owner { self.by.clone() } else { other.by.clone() };
        Hand { by, ..self.set_going_by(other) }
    }
    /// Everyone at a paired device with a hand in it, also in work kept from before they were listed.
    pub fn people(&self) -> Vec<String> {
        match &self.by {
            Sender::Person { device_id } => both(self.people.clone(), std::slice::from_ref(device_id)),
            _ => self.people.clone(),
        }
    }
    /// Whether this run may do something they may not, so that they cannot just join in.
    pub fn is_below(&self, run: &Run) -> bool {
        // A teammate must start separately even at the same autonomy level. The
        // owner's live turn may already have heard private notes.
        self.mcp_blocked
            || (self.computer_blocked && !run.computer_blocked)
            || self.autonomy < run.autonomy
            || only::narrow(run.tools.clone(), self.tools.as_deref()) != run.tools
    }
}

/// Both lists, each name once.
pub fn both(mut a: Vec<String>, b: &[String]) -> Vec<String> {
    for x in b {
        if !a.contains(x) {
            a.push(x.clone());
        }
    }
    a
}
/// The agents a run works for, and the one doing it.
pub fn of_run(c: &Connection, agent_id: &str, run_id: &str) -> Result<Vec<String>> {
    let others: Option<String> =
        c.query_row("SELECT hands FROM runs WHERE id=?", [run_id], |r| r.get(0)).optional()?;
    let others: Vec<String> = others.map(|s| serde_json::from_str(&s)).transpose()?.unwrap_or_default();
    Ok(both(vec![agent_id.into()], &others))
}
/// Someone joins work that is under way. It goes on with no more freedom and tools than they have,
/// and is theirs too from now on.
pub fn join(tx: &Tx, run: &Run, actor: &Actor) -> Result<()> {
    let hand = Hand::of(tx, actor)?;
    let now = Hand {
        autonomy: run.autonomy,
        tools: run.tools.clone(),
        by: Sender::Owner,
        agents: of_run(tx, &run.agent_id, &run.id)?,
        people: crate::access::of_run(tx, &run.id)?,
        computer_blocked: run.computer_blocked,
        mcp_blocked: crate::queue::request::blocked(tx, &run.id)?,
    };
    let next = now.clone().set_going_by(&hand);
    crate::access::check(tx, &run.workspace_id, &next.people, &run.agent_id)?;
    crate::access::check_chat(tx, &run.workspace_id, &next.people, &run.conversation_id)?;
    let next = next.here(tx, &run.workspace_id)?;
    if (!now.computer_blocked && next.computer_blocked)
        || (only::within(now.tools.as_deref(), "memory.search")
            && !only::within(next.tools.as_deref(), "memory.search"))
    {
        crate::session::drop_all(tx, &run.conversation_id, Some(&run.agent_id), None)?;
    }
    if !now.mcp_blocked && next.mcp_blocked {
        crate::queue::request::block(tx, &run.id)?;
    }
    if next != now {
        let tools = next.tools.map(|t| json!(t).to_string());
        tx.execute(
            "UPDATE runs SET autonomy=?, tools=?, hands=?, people=?, computer_blocked=max(computer_blocked,?) WHERE id=?",
            params![enum_str(&next.autonomy)?, tools, json!(next.agents).to_string(), json!(next.people).to_string(), next.computer_blocked, run.id],
        )?;
    }
    if !matches!(actor, Actor::Owner) && actor.run_id() != Some(run.id.as_str()) {
        crate::plan::joined(tx, &run.id)?;
    }
    Ok(())
}

/// A person can start a workflow without being its author. Such a run is
/// limited to Prepare or less. Explicit owner-only workflows have no Reach.
fn workflow_access(r: &chausar_kernel::Reach) -> bool {
    r.autonomy > Autonomy::Prepare && !r.author.as_deref().is_some_and(|a| a.starts_with("person:"))
}

/// The authority follows the job even when the originating device disappears.
/// Recheck ancestors as a member can join one after the delegation.
pub(crate) fn computer_origin(db: &Connection, ws: &str, actor: &Actor) -> Result<bool> {
    let mut by = actor.clone();
    for _ in 0..32 {
        match by {
            Actor::Owner | Actor::System { .. } | Actor::Workflow { reach: None, .. } => return Ok(true),
            Actor::Person { .. } => return Ok(false),
            Actor::Workflow { reach: Some(r), .. } => return Ok(workflow_access(&r)),
            Actor::Agent { agent_id, run_id } => {
                let prior: Option<Actor> = db.query_row(
                    "SELECT actor FROM runs WHERE id=? AND workspace_id=? AND agent_id=? AND computer_blocked=0",
                    params![run_id, ws, agent_id],
                    |r| chausar_kernel::json_col(r, "actor"),
                ).optional()?;
                let Some(origin) = prior else { return Ok(false) };
                by = origin;
            }
        }
    }
    Ok(false)
}
