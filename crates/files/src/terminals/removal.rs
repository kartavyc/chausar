//! What an agent started ends with the agent. The transaction that deletes it marks its commands
//! stopped and queues their private folders. The programs are ended after that has committed, and
//! the queue leaves a folder alone for as long as its command is alive. Saved output, workspace files
//! and folders the owner linked are never part of this.

use super::{Session, Spawn, TerminalEvent, TerminalMachine, Terminals, busy};
use chausar_kernel::{Error, Kernel, Result, Tx};
use rusqlite::{Connection, params};
use std::sync::{Arc, MutexGuard};
use std::time::{Duration, Instant};

/// How long a program has to finish by itself after it is told to stop.
const GRACE: Duration = Duration::from_millis(500);
/// How long a removal waits for it altogether.
const PATIENCE: Duration = Duration::from_secs(5);
const LOOK: Duration = Duration::from_millis(20);

fn by(agent: &str) -> String {
    format!("agent:{agent}")
}

/// The commands an agent has running, as `(id, command line)`. The line is what runs, never the
/// title the agent gave it. An engine without the files module has none.
pub fn running(db: &Connection, ws: &str, agent: &str) -> Result<Vec<(String, String)>> {
    let here = db
        .prepare_cached("SELECT 1 FROM sqlite_master WHERE type='table' AND name='terminals'")?
        .exists([])?;
    if !here {
        return Ok(vec![]);
    }
    let mut q = db.prepare_cached(
        "SELECT id, command FROM terminals WHERE workspace_id=? AND by=? AND state='running' ORDER BY id",
    )?;
    Ok(q.query_map(params![ws, by(agent)], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?)
}

/// While this is held no command starts. Take it before the database writer, as a start does.
pub fn hold_starts() -> MutexGuard<'static, ()> {
    busy::START.lock().unwrap_or_else(|e| e.into_inner())
}

/// A call that was already on its way when its agent was deleted starts nothing.
pub(super) fn admit(k: &Kernel, s: &Spawn) -> Result<()> {
    let Some(agent) = s.by.strip_prefix("agent:") else { return Ok(()) };
    let deleted = k.db().read(|db| {
        Ok(db
            .prepare_cached(
                "SELECT 1 FROM events WHERE entity_id=? AND workspace_id=? AND topic='agents' AND kind='deleted'",
            )?
            .exists(params![agent, s.ws])?)
    })?;
    if deleted { Err(Error::not_found("agent", agent)) } else { Ok(()) }
}

impl Terminals {
    pub(crate) fn live(&self, id: &str) -> bool {
        self.live.0.lock().unwrap_or_else(|p| p.into_inner()).contains_key(id)
    }

    /// In the transaction that deletes the agent. Includes the folders of commands that ended
    /// earlier, in case the engine stopped before it could remove them.
    pub fn leave_agent(&self, tx: &Tx, ws: &str, agent: &str) -> Result<()> {
        for (id, _) in running(tx, ws, agent)? {
            tx.advance::<TerminalMachine>(&id, TerminalEvent::Stop, Some("agent deleted"))?;
        }
        for id in started(tx, ws, agent)? {
            crate::cleanup::queue_command(&self.k, tx, &id)?;
        }
        Ok(())
    }

    /// A stopped row can still have a live process while removal drains the command.
    pub fn agent_is_running(&self, ws: &str, agent: &str) -> Result<bool> {
        if self.live.0.lock().unwrap_or_else(|p| p.into_inner()).is_empty() {
            return Ok(false);
        }
        let ids = self.k.db().read(|db| started(db, ws, agent))?;
        Ok(ids.iter().any(|id| self.live(id)))
    }

    /// After that transaction: end the programs. `false` when one is still running.
    pub async fn end_agent(&self, ws: &str, agent: &str) -> Result<bool> {
        let ids = self.k.db().read(|db| started(db, ws, agent))?;
        let sessions: Vec<(String, Arc<Session>)> = {
            let live = self.live.0.lock().unwrap_or_else(|p| p.into_inner());
            ids.into_iter().filter_map(|id| live.get(&id).cloned().map(|s| (id, s))).collect()
        };
        for (_, s) in &sessions {
            s.ask_to_stop();
        }
        let start = Instant::now();
        let mut forced = false;
        while sessions.iter().any(|(id, _)| self.live(id)) {
            if !forced && start.elapsed() >= GRACE {
                forced = true;
                for (_, s) in sessions.iter().filter(|(id, _)| self.live(id)) {
                    s.end();
                }
            }
            if start.elapsed() >= PATIENCE {
                return Ok(false);
            }
            tokio::time::sleep(LOOK).await;
        }
        Ok(true)
    }
}

/// Every command an agent started, finished ones too.
fn started(db: &Connection, ws: &str, agent: &str) -> Result<Vec<String>> {
    let mut q = db.prepare_cached("SELECT id FROM terminals WHERE workspace_id=? AND by=? ORDER BY id")?;
    Ok(q.query_map(params![ws, by(agent)], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)
}

#[cfg(unix)]
pub(super) fn leader(pid: Option<u32>) -> Option<rustix::process::Pid> {
    pid.and_then(|p| i32::try_from(p).ok()).and_then(rustix::process::Pid::from_raw)
}

impl Session {
    fn ask_to_stop(&self) {
        let _ = self.killer.lock().unwrap_or_else(|p| p.into_inner()).kill();
    }

    /// Wait for the program. Its number is given back only while `reaped` is held, so that `end`
    /// can never reach another program that was given the same number.
    pub(super) fn reap(
        &self,
        child: &mut (dyn portable_pty::Child + Send + Sync),
    ) -> std::io::Result<portable_pty::ExitStatus> {
        #[cfg(unix)]
        {
            use rustix::process::{WaitId, WaitIdOptions, waitid};
            if let Some(pid) = self.leader {
                let ended = WaitIdOptions::EXITED | WaitIdOptions::NOWAIT;
                while matches!(waitid(WaitId::Pid(pid), ended), Err(rustix::io::Errno::INTR)) {}
            }
            let mut reaped = self.reaped.lock().unwrap_or_else(|p| p.into_inner());
            let status = child.wait();
            *reaped = true;
            status
        }
        #[cfg(not(unix))]
        {
            child.wait()
        }
    }

    /// End a program that did not stop when asked, with everything still in its process group.
    fn end(&self) {
        #[cfg(unix)]
        {
            let reaped = self.reaped.lock().unwrap_or_else(|p| p.into_inner());
            if let Some(pid) = self.leader.filter(|_| !*reaped) {
                let _ = rustix::process::kill_process_group(pid, rustix::process::Signal::KILL);
            }
        }
        #[cfg(not(unix))]
        self.ask_to_stop();
    }
}
