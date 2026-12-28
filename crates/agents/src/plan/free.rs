//! Programs that may use tools of their own right now. The engine cannot see what they do with them,
//! so the rule is asked before a program gets any, and they are taken back the moment it says no.

use super::closed;
use crate::access::run_contributors;
use crate::run::live::Live;
use chausar_kernel::{Autonomy, Code, Error, Event, Kernel, Result};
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
    pub(crate) fn settings(&self) -> MutexGuard<'_, ()> {
        self.settings.lock().unwrap_or_else(PoisonError::into_inner)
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
        loop {
            // Use the same writer-then-book order as revocation. A settings change sees the lease,
            // or admission reads the contributors after that change commits.
            let free = k.db().write(|tx| {
                let workspace: String =
                    tx.query_row("SELECT workspace_id FROM runs WHERE id=?", [run], |r| r.get(0))?;
                let agents = run_contributors(tx, &workspace, run)?;
                let stop = CancellationToken::new();
                let events = k.db().watch();
                let mut b = live.free.book();
                if agents.iter().any(|a| b.barred.contains_key(&a.id)) {
                    return Ok(None);
                }
                b.next += 1;
                let n = b.next;
                let plan_agents = agents.into_iter().filter(|a| a.in_line).map(|a| a.id).collect();
                b.used.insert(
                    n,
                    Use { run: run.into(), workspace: workspace.clone(), plan_agents, stop: stop.clone() },
                );
                Ok(Some(Free {
                    k: k.clone(),
                    live: live.clone(),
                    n,
                    agent: agent.into(),
                    workspace,
                    run: run.into(),
                    stop,
                    events,
                }))
            })?;
            if let Some(free) = free {
                return Ok((!free.is_stopped() && !free.closed()?).then_some(free));
            }
            tokio::time::sleep(LOOK).await;
        }
    }

    pub(crate) fn is_stopped(&self) -> bool {
        self.stop.is_cancelled()
    }

    fn closed(&self) -> Result<bool> {
        self.k.db().read(|c| {
            let run = crate::run::get(c, &self.run)?;
            if !crate::toolbox::native_tools(c, &run)? || closed(c, &self.agent, &self.run)? {
                return Ok(true);
            }
            // A program that already started at Suggest can ask for each action. Revoke its
            // tools if another contributor lowered work that was handed on at a higher level.
            let stronger = c
                .prepare_cached("SELECT 1 FROM runs WHERE id=? AND autonomy<>'suggest'")?
                .exists([&self.run])?;
            Ok(stronger
                && run_contributors(c, &self.workspace, &self.run)?
                    .iter()
                    .any(|a| a.id != self.agent && a.autonomy == Autonomy::Suggest))
        })
    }
    /// Comes back when the program must stop: this run may not change anything any more, or is
    /// about to be told so.
    pub async fn over(&mut self) {
        loop {
            if self.is_stopped() || self.closed().unwrap_or(true) {
                return;
            }
            tokio::select! {
                _ = self.stop.cancelled() => return,
                e = self.events.recv() => if matches!(e, Err(RecvError::Closed)) {
                    return self.stop.cancelled().await;
                },
                _ = tokio::time::sleep(Duration::from_secs(5)) => {}
            }
        }
    }
}
impl Drop for Free {
    fn drop(&mut self) {
        self.live.free.book().used.remove(&self.n);
    }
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
        self.live.free.settings()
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
