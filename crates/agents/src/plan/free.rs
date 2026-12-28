//! Programs that may use tools of their own right now. The engine cannot see what they do with them,
//! so the rule is asked before a program gets any, and they are taken back the moment it says no.

use super::closed;
use crate::run::live::Live;
use chausar_kernel::{Code, Error, Event, Kernel, Result};
use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};
use tokio::sync::broadcast::{self, error::RecvError};
use tokio_util::sync::CancellationToken;

/// Longer than a program may take to stop (`run::turn::GRACE`).
const PATIENCE: Duration = Duration::from_secs(40);
/// What killing a program that would not stop may still take.
pub(crate) const KILLED: Duration = Duration::from_secs(3);
const LOOK: Duration = Duration::from_millis(10);

#[derive(Default)]
struct Book {
    next: u64,
    used: HashMap<u64, Use>,
    /// Agents whose switch is being turned on, and how many are at it.
    barred: HashMap<String, usize>,
}
struct Use {
    run: String,
    workspace: String,
    /// The agents whose plans this run answers to.
    plan_agents: Vec<String>,
    stop: CancellationToken,
}
#[derive(Default)]
pub struct Programs {
    book: Mutex<Book>,
    settings: Mutex<()>,
}
impl Programs {
    fn book(&self) -> MutexGuard<'_, Book> {
        self.book.lock().unwrap_or_else(PoisonError::into_inner)
    }
    /// Whether a program works on this run with tools of its own.
    pub fn used(&self, run: &str) -> bool {
        self.book().used.values().any(|u| u.run == run)
    }
}

/// A program has tools of its own for as long as this is held.
pub struct Free {
    k: Kernel,
    live: Arc<Live>,
    n: u64,
    agent: String,
    workspace: String,
    run: String,
    stop: CancellationToken,
    events: broadcast::Receiver<Arc<Event>>,
}
impl Free {
    /// `None` when this run may not change anything. Waits while somebody is turning the switch on.
    pub async fn take(k: &Kernel, agent: &str, run: &str) -> Result<Option<Free>> {
        let live = k.ext::<Live>().ok_or_else(|| Error::internal("agents module is not registered"))?;
        let (workspace, agents) = k.db().read(|c| {
            let workspace: String =
                c.query_row("SELECT workspace_id FROM runs WHERE id=?", [run], |r| r.get(0))?;
            let agents = line(c, &workspace, run)?;
            Ok((workspace, agents))
        })?;
        let stop = CancellationToken::new();
        // Listens before it looks, so nothing that closes the gate in between is missed.
        let events = k.db().watch();
        let n = loop {
            {
                let mut b = live.free.book();
                if !agents.iter().any(|(a, _)| b.barred.contains_key(a)) {
                    b.next += 1;
                    let n = b.next;
                    let plan_agents =
                        agents.into_iter().filter_map(|(a, in_line)| in_line.then_some(a)).collect();
                    b.used.insert(
                        n,
                        Use {
                            run: run.into(),
                            workspace: workspace.clone(),
                            plan_agents,
                            stop: stop.clone(),
                        },
                    );
                    break n;
                }
            }
            tokio::time::sleep(LOOK).await;
        };
        let free =
            Free { k: k.clone(), live, n, agent: agent.into(), workspace, run: run.into(), stop, events };
        Ok((!free.closed()?).then_some(free))
    }
    fn closed(&self) -> Result<bool> {
        self.k.db().read(|c| {
            if closed(c, &self.agent, &self.run)? {
                return Ok(true);
            }
            // Work already queued by another agent must also respect its current ceiling.
            Ok(c.prepare_cached(
                "WITH RECURSIVE line(id, agent, parent, hands) AS (
                    SELECT id, agent_id, parent_run_id, hands FROM runs
                      WHERE id=?1 AND workspace_id=?2 AND autonomy<>'suggest'
                    UNION SELECT r.id, r.agent_id, r.parent_run_id, r.hands
                      FROM runs r JOIN line p ON r.id=p.parent WHERE r.workspace_id=?2
                ), contributors(agent) AS (
                    SELECT agent FROM line WHERE id<>?1
                    UNION SELECT h.value FROM line, json_each(line.hands) h
                      WHERE h.type='text' AND (line.id<>?1 OR h.value<>line.agent)
                ) SELECT 1 FROM contributors c JOIN agents a ON a.id=c.agent
                  WHERE a.workspace_id=?2 AND json_extract(a.profile,'$.autonomy')='suggest'",
            )?
            .exists([&self.run, &self.workspace])?)
        })
    }
    /// Comes back when the program must stop: this run may not change anything any more, or is
    /// about to be told so.
    pub async fn over(&mut self) {
        loop {
            tokio::select! {
                _ = self.stop.cancelled() => return,
                e = self.events.recv() => if matches!(e, Err(RecvError::Closed)) {
                    return self.stop.cancelled().await;
                },
                _ = tokio::time::sleep(Duration::from_secs(5)) => {}
            }
            if self.closed().unwrap_or(true) {
                return;
            }
        }
    }
}
impl Drop for Free {
    fn drop(&mut self) {
        self.live.free.book().used.remove(&self.n);
    }
}
fn line(c: &rusqlite::Connection, workspace: &str, run: &str) -> Result<Vec<(String, bool)>> {
    let mut q = c.prepare_cached(
        "WITH RECURSIVE line(agent, parent, hands) AS (
            SELECT agent_id, parent_run_id, hands FROM runs WHERE id=?1 AND workspace_id=?2
            UNION SELECT r.agent_id, r.parent_run_id, r.hands
              FROM runs r JOIN line p ON r.id=p.parent WHERE r.workspace_id=?2
        ), contributors(agent, plan) AS (
            SELECT agent, 1 FROM line
            UNION SELECT h.value, 0 FROM line, json_each(line.hands) h WHERE h.type='text'
        ) SELECT a.id, max(c.plan) FROM contributors c JOIN agents a ON a.id=c.agent
          WHERE a.workspace_id=?2 GROUP BY a.id",
    )?;
    Ok(q.query_map([run, workspace], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?)
}

/// While this is held, no program works for this agent with tools of its own. The switch is saved
/// under it, so there is no moment at which it says "waits for your yes" and one still can.
pub struct Bar {
    live: Arc<Live>,
    agent: String,
}

#[derive(Default)]
pub(crate) struct Leases {
    pub(crate) runs: BTreeSet<String>,
    pub(crate) stopping: BTreeSet<String>,
    pub(crate) for_agent: BTreeSet<String>,
}

impl Bar {
    /// A batch preference change must not stop work, even a delegated program in a child run.
    pub(crate) fn when_idle(k: &Kernel, agent: &str) -> Result<Option<Bar>> {
        let live = k.ext::<Live>().ok_or_else(|| Error::internal("agents module is not registered"))?;
        {
            let mut b = live.free.book();
            if b.barred.contains_key(agent)
                || b.used.values().any(|u| u.plan_agents.iter().any(|a| a == agent))
            {
                return Ok(None);
            }
            b.barred.insert(agent.into(), 1);
        }
        Ok(Some(Bar { live, agent: agent.into() }))
    }

    pub async fn put(k: &Kernel, agent: &str) -> Result<Bar> {
        let bar = Self::reserve(k, agent)?;
        let pending = bar.interrupt(|u| u.plan_agents.contains(&bar.agent));
        bar.wait(&pending).await?;
        Ok(bar)
    }

    /// Close admission while the settings transaction fences the turns that will lose access.
    pub(crate) fn reserve(k: &Kernel, agent: &str) -> Result<Bar> {
        let live = k.ext::<Live>().ok_or_else(|| Error::internal("agents module is not registered"))?;
        *live.free.book().barred.entry(agent.into()).or_default() += 1;
        Ok(Bar { live, agent: agent.into() })
    }

    /// Publish each committed revocation to the leases before another edit can look for its drain.
    pub(crate) fn settings(&self) -> MutexGuard<'_, ()> {
        self.live.free.settings.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn leases(&self, workspace: &str) -> Leases {
        let mut leases = Leases::default();
        for u in self.live.free.book().used.values().filter(|u| u.workspace == workspace) {
            leases.runs.insert(u.run.clone());
            if u.stop.is_cancelled() {
                leases.stopping.insert(u.run.clone());
            }
            if u.plan_agents.contains(&self.agent) {
                leases.for_agent.insert(u.run.clone());
            }
        }
        leases
    }

    pub(crate) fn interrupt_runs(&self, workspace: &str, runs: &BTreeSet<String>) -> BTreeSet<u64> {
        self.interrupt(|u| u.workspace == workspace && runs.contains(&u.run))
    }

    fn interrupt(&self, matches: impl Fn(&Use) -> bool) -> BTreeSet<u64> {
        self.live
            .free
            .book()
            .used
            .iter()
            .filter(|(_, u)| matches(u))
            .map(|(&id, u)| {
                u.stop.cancel();
                id
            })
            .collect()
    }

    pub(crate) async fn wait(&self, pending: &BTreeSet<u64>) -> Result<()> {
        let start = Instant::now();
        while {
            let book = self.live.free.book();
            pending.iter().any(|id| book.used.contains_key(id))
        } {
            if start.elapsed() > PATIENCE {
                return Err(Error::new(
                    Code::Timeout,
                    "A program this agent works with could not be stopped, so nothing was changed.",
                )
                .recovery("Stop its work, then try again."));
            }
            tokio::time::sleep(LOOK).await;
        }
        Ok(())
    }
}
impl Drop for Bar {
    fn drop(&mut self) {
        let mut b = self.live.free.book();
        if let Some(n) = b.barred.get_mut(&self.agent) {
            *n -= 1;
            if *n == 0 {
                b.barred.remove(&self.agent);
            }
        }
    }
}
