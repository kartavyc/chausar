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
    /// The agent, and everyone up the line it works for.
    agents: Vec<String>,
    stop: CancellationToken,
}
#[derive(Default)]
pub struct Programs(Mutex<Book>);
impl Programs {
    fn book(&self) -> MutexGuard<'_, Book> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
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
    run: String,
    stop: CancellationToken,
    events: broadcast::Receiver<Arc<Event>>,
}
impl Free {
    /// `None` when this run may not change anything. Waits while somebody is turning the switch on.
    pub async fn take(k: &Kernel, agent: &str, run: &str) -> Result<Option<Free>> {
        let live = k.ext::<Live>().ok_or_else(|| Error::internal("agents module is not registered"))?;
        let agents = k.db().read(|c| line(c, agent, run))?;
        let stop = CancellationToken::new();
        // Listens before it looks, so nothing that closes the gate in between is missed.
        let events = k.db().watch();
        let n = loop {
            {
                let mut b = live.free.book();
                if !agents.iter().any(|a| b.barred.contains_key(a)) {
                    b.next += 1;
                    let n = b.next;
                    b.used.insert(n, Use { run: run.into(), agents: agents.clone(), stop: stop.clone() });
                    break n;
                }
            }
            tokio::time::sleep(LOOK).await;
        };
        let free = Free { k: k.clone(), live, n, agent: agent.into(), run: run.into(), stop, events };
        Ok((!free.closed()?).then_some(free))
    }
    fn closed(&self) -> Result<bool> {
        self.k.db().read(|c| {
            if closed(c, &self.agent, &self.run)? {
                return Ok(true);
            }
            // Work already queued by a parent must also respect its current ceiling.
            Ok(c.prepare_cached(
                "WITH RECURSIVE parents(id, next) AS (
                    SELECT p.id, p.parent_run_id FROM runs r JOIN runs p ON p.id=r.parent_run_id
                      WHERE r.id=?1 AND r.autonomy<>'suggest'
                    UNION SELECT r.id, r.parent_run_id FROM runs r JOIN parents p ON r.id=p.next
                ) SELECT 1 FROM parents p JOIN runs r ON r.id=p.id JOIN agents a ON a.id=r.agent_id
                  WHERE json_extract(a.profile,'$.autonomy')='suggest'",
            )?
            .exists([&self.run])?)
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
fn line(c: &rusqlite::Connection, agent: &str, run: &str) -> Result<Vec<String>> {
    let mut q = c.prepare_cached(
        "WITH RECURSIVE up(id, agent, parent) AS (SELECT id, agent_id, parent_run_id FROM runs WHERE id=?1
         UNION SELECT r.id, r.agent_id, r.parent_run_id FROM runs r JOIN up ON r.id=up.parent) SELECT agent FROM up",
    )?;
    let mut out: Vec<String> = q.query_map([run], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    out.push(agent.into());
    Ok(out)
}

/// While this is held, no program works for this agent with tools of its own. The switch is saved
/// under it, so there is no moment at which it says "waits for your yes" and one still can.
pub struct Bar {
    live: Arc<Live>,
    agent: String,
}
impl Bar {
    /// A batch preference change must not stop work, even a delegated program in a child run.
    pub(crate) fn when_idle(k: &Kernel, agent: &str) -> Result<Option<Bar>> {
        let live = k.ext::<Live>().ok_or_else(|| Error::internal("agents module is not registered"))?;
        {
            let mut b = live.free.book();
            if b.barred.contains_key(agent) || b.used.values().any(|u| u.agents.iter().any(|a| a == agent)) {
                return Ok(None);
            }
            b.barred.insert(agent.into(), 1);
        }
        Ok(Some(Bar { live, agent: agent.into() }))
    }

    pub async fn put(k: &Kernel, agent: &str) -> Result<Bar> {
        let bar = Self::reserve(k, agent)?;
        bar.stop(None).await?;
        Ok(bar)
    }

    /// Close admission while the settings transaction fences the turns that will lose access.
    pub(crate) fn reserve(k: &Kernel, agent: &str) -> Result<Bar> {
        let live = k.ext::<Live>().ok_or_else(|| Error::internal("agents module is not registered"))?;
        *live.free.book().barred.entry(agent.into()).or_default() += 1;
        Ok(Bar { live, agent: agent.into() })
    }

    pub(crate) fn runs(&self) -> BTreeSet<String> {
        self.live
            .free
            .book()
            .used
            .values()
            .filter(|u| u.agents.contains(&self.agent))
            .map(|u| u.run.clone())
            .collect()
    }

    pub(crate) async fn stop(&self, runs: Option<&BTreeSet<String>>) -> Result<()> {
        let start = Instant::now();
        while self.still_at_work(runs) {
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
    fn still_at_work(&self, runs: Option<&BTreeSet<String>>) -> bool {
        let b = self.live.free.book();
        let mut any = false;
        for u in b
            .used
            .values()
            .filter(|u| u.agents.contains(&self.agent) && runs.is_none_or(|runs| runs.contains(&u.run)))
        {
            u.stop.cancel();
            any = true;
        }
        any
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
