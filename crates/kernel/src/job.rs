//! Durable work. A job survives crashes, runs at most one holder at a time through a lease, retries
//! with backoff, and remembers finished steps so a restart does not repeat them.

use crate::clock::{MINUTE, Ms, SECOND};
use crate::db::{Tx, json_col, new_id};
use crate::error::{Code, Error, Result};
use crate::event::NewEvent;
use crate::kernel::{Ctx, Kernel};
use crate::machine::Machine;
use rusqlite::{OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;
use std::collections::HashMap;
use std::future::Future;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio_util::sync::CancellationToken;

crate::machine! {
    /// A unit of durable background work.
    JobMachine: "job" on "jobs";
    states JobState {
        Queued = "queued" ("Waiting for its turn."),
        Running = "running" ("Working on it."),
        Waiting = "waiting" ("Waiting for something before it continues."),
        Done = "done" final ("Finished."),
        Failed = "failed" ("Stopped after an error. It can be tried again."),
        Cancelled = "cancelled" final ("Stopped on request."),
    }
    events JobEvent {
        Claim = "claim", Finish = "finish", Wait = "wait", Wake = "wake", Retry = "retry",
        Fail = "fail", Cancel = "cancel", LeaseExpired = "lease_expired",
    }
    Queued: Claim => Running, Cancel => Cancelled;
    Running: Finish => Done, Wait => Waiting, Retry => Queued, Fail => Failed, Cancel => Cancelled, LeaseExpired => Queued;
    Waiting: Wake => Queued, Cancel => Cancelled, Fail => Failed;
    Failed: Retry => Queued, Cancel => Cancelled;
}

const LEASE: Ms = 30 * SECOND;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Job {
    pub id: String,
    pub workspace_id: Option<String>,
    pub kind: String,
    pub payload: Value,
    pub state: JobState,
    pub attempts: u32,
    pub max_attempts: u32,
    pub run_at: Ms,
    /// What a waiting job is waiting for.
    pub wait_for: Option<String>,
    pub result: Option<Value>,
    pub error: Option<Error>,
    pub created_at: Ms,
    pub updated_at: Ms,
}

#[derive(Debug, Clone)]
pub struct NewJob {
    pub workspace_id: Option<String>,
    pub kind: String,
    pub payload: Value,
    pub priority: i64,
    pub run_at: Option<Ms>,
    pub max_attempts: u32,
    /// Only one unfinished job may hold this key; enqueueing again returns the existing one.
    pub dedupe: Option<String>,
    /// Jobs sharing this key run one at a time, in order.
    pub lane: Option<String>,
}
impl NewJob {
    pub fn new(workspace_id: &str, kind: &str, payload: Value) -> Self {
        Self {
            workspace_id: Some(workspace_id.into()),
            kind: kind.into(),
            payload,
            priority: 0,
            run_at: None,
            max_attempts: 5,
            dedupe: None,
            lane: None,
        }
    }
    pub fn dedupe(mut self, k: impl Into<String>) -> Self {
        self.dedupe = Some(k.into());
        self
    }
    pub fn lane(mut self, k: impl Into<String>) -> Self {
        self.lane = Some(k.into());
        self
    }
    pub fn at(mut self, t: Ms) -> Self {
        self.run_at = Some(t);
        self
    }
    pub fn priority(mut self, p: i64) -> Self {
        self.priority = p;
        self
    }
    pub fn attempts(mut self, n: u32) -> Self {
        self.max_attempts = n;
        self
    }
}

/// How a handler leaves a job.
pub enum Outcome {
    Done(Value),
    /// Continue when `Tx::wake_jobs(key)` is called, or at `until` if given.
    Wait {
        key: String,
        until: Option<Ms>,
    },
    /// Run again at this time without counting a failure.
    Again {
        at: Ms,
    },
}
impl Outcome {
    pub fn done() -> Result<Outcome> {
        Ok(Outcome::Done(Value::Null))
    }
}

#[async_trait::async_trait]
pub trait JobHandler: Send + Sync {
    async fn run(&self, job: JobCtx) -> Result<Outcome>;
    /// Called once when the job has finally failed.
    async fn gave_up(&self, _k: &Kernel, _job: &Job, _error: &Error) {}
}

/// What a handler works with. Dereferences to `Ctx`.
#[derive(Clone)]
pub struct JobCtx {
    pub ctx: Ctx,
    pub job: Arc<Job>,
}
impl std::ops::Deref for JobCtx {
    type Target = Ctx;
    fn deref(&self) -> &Ctx {
        &self.ctx
    }
}
impl JobCtx {
    pub fn payload<T: DeserializeOwned>(&self) -> Result<T> {
        crate::op::parse(self.job.payload.clone())
    }
    /// Run `f` once for this job. After a crash the saved result is returned instead.
    /// Use `Ctx::external` inside for anything the outside world can notice.
    pub async fn step<T, Fut>(&self, name: &str, f: impl FnOnce() -> Fut) -> Result<T>
    where
        T: Serialize + DeserializeOwned,
        Fut: Future<Output = Result<T>>,
    {
        let id = self.job.id.clone();
        let saved: Option<String> = self.k.db().read(|c| {
            Ok(c.query_row(
                "SELECT output FROM job_steps WHERE job_id=? AND name=?",
                params![id, name],
                |r| r.get(0),
            )
            .optional()?)
        })?;
        if let Some(s) = saved {
            return Ok(serde_json::from_str(&s)?);
        }
        let out = f().await?;
        let text = serde_json::to_string(&out)?;
        self.k.db().write(|tx| {
            tx.execute(
                "INSERT OR REPLACE INTO job_steps(job_id,name,output,at) VALUES(?,?,?,?)",
                params![id, name, text, tx.now],
            )?;
            Ok(())
        })?;
        Ok(out)
    }
}

fn load(r: &rusqlite::Row) -> rusqlite::Result<Job> {
    let opt = |name: &str| -> rusqlite::Result<Option<Value>> {
        Ok(r.get::<_, Option<String>>(name)?.and_then(|s| serde_json::from_str(&s).ok()))
    };
    Ok(Job {
        id: r.get("id")?,
        workspace_id: r.get("workspace_id")?,
        kind: r.get("kind")?,
        payload: json_col(r, "payload")?,
        state: crate::db::enum_col(r, "state")?,
        attempts: r.get("attempts")?,
        max_attempts: r.get("max_attempts")?,
        run_at: r.get("run_at")?,
        wait_for: r.get("wait_for")?,
        result: opt("result")?,
        error: opt("error")?.and_then(|v| serde_json::from_value(v).ok()),
        created_at: r.get("created_at")?,
        updated_at: r.get("updated_at")?,
    })
}
pub fn get(c: &rusqlite::Connection, id: &str) -> Result<Job> {
    c.query_row("SELECT * FROM jobs WHERE id=?", [id], load)
        .optional()?
        .ok_or_else(|| Error::not_found("job", id))
}
pub fn list(c: &rusqlite::Connection, ws: Option<&str>, limit: usize) -> Result<Vec<Job>> {
    let mut q = c.prepare_cached(
        "SELECT * FROM jobs WHERE (?1 IS NULL OR workspace_id=?1) ORDER BY updated_at DESC LIMIT ?2",
    )?;
    Ok(q.query_map(params![ws, limit as i64], load)?.collect::<rusqlite::Result<_>>()?)
}

impl Tx<'_> {
    pub fn enqueue(&self, j: NewJob) -> Result<String> {
        if let Some(k) = &j.dedupe {
            let old: Option<String> = self
                .query_row(
                    "SELECT id FROM jobs WHERE dedupe=? AND state IN ('queued','running','waiting')",
                    [k],
                    |r| r.get(0),
                )
                .optional()?;
            if let Some(id) = old {
                return Ok(id);
            }
        }
        let id = new_id("job");
        self.execute(
            "INSERT INTO jobs(id,workspace_id,kind,payload,state,priority,run_at,attempts,max_attempts,dedupe,lane,created_at,updated_at) VALUES(?,?,?,?,'queued',?,?,0,?,?,?,?,?)",
            params![id, j.workspace_id, j.kind, j.payload.to_string(), j.priority, j.run_at.unwrap_or(self.now), j.max_attempts, j.dedupe, j.lane, self.now, self.now],
        )?;
        self.emit(NewEvent {
            workspace_id: j.workspace_id,
            topic: "jobs".into(),
            kind: "created".into(),
            entity_id: id.clone(),
            data: serde_json::json!({"kind": j.kind}),
        })?;
        Ok(id)
    }
    /// Wake every job waiting on `key`. Returns how many.
    pub fn wake_jobs(&self, key: &str) -> Result<usize> {
        let ids: Vec<String> = {
            let mut q = self.prepare_cached("SELECT id FROM jobs WHERE state='waiting' AND wait_for=?")?;
            q.query_map([key], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?
        };
        self.woken.borrow_mut().push(key.to_string());
        for id in &ids {
            self.execute("UPDATE jobs SET run_at=?, wait_for=NULL WHERE id=?", params![self.now, id])?;
            self.advance::<JobMachine>(id, JobEvent::Wake, Some(key))?;
        }
        Ok(ids.len())
    }
    pub fn cancel_job(&self, id: &str, reason: &str) -> Result<JobState> {
        self.advance::<JobMachine>(id, JobEvent::Cancel, Some(reason))
    }
    pub fn retry_job(&self, id: &str) -> Result<JobState> {
        self.execute("UPDATE jobs SET attempts=0, run_at=?, error=NULL WHERE id=?", params![self.now, id])?;
        self.advance::<JobMachine>(id, JobEvent::Retry, Some("owner asked"))
    }
}

/// Exponential backoff with deterministic jitter: 2s, 8s, 32s, ... capped at 30 minutes.
pub fn backoff(id: &str, attempt: u32) -> Ms {
    let base =
        (2 * SECOND).saturating_mul(4_i64.saturating_pow(attempt.saturating_sub(1).min(10))).min(30 * MINUTE);
    let jitter = id.bytes().fold(attempt as i64, |a, b| (a * 31 + b as i64) % 1000);
    base + base * jitter / 4000
}

pub(crate) struct Runner {
    owner: String,
    running: Mutex<HashMap<String, (u64, CancellationToken)>>,
    holds: std::sync::atomic::AtomicU64,
    wake: tokio::sync::Notify,
    slots: usize,
}
/// A job this process has in hand. Let go only by whoever took it: by then the same job may be in hand again.
struct Hold {
    of: Arc<Runner>,
    id: String,
    n: u64,
    token: CancellationToken,
}
impl Drop for Hold {
    fn drop(&mut self) {
        let mut all = self.of.running();
        if all.get(&self.id).is_some_and(|(n, _)| *n == self.n) {
            all.remove(&self.id);
        }
    }
}
impl Runner {
    pub fn new(slots: usize) -> Self {
        Self {
            owner: new_id("wkr"),
            running: Mutex::default(),
            holds: Default::default(),
            wake: tokio::sync::Notify::new(),
            slots,
        }
    }
    fn running(&self) -> std::sync::MutexGuard<'_, HashMap<String, (u64, CancellationToken)>> {
        self.running.lock().unwrap_or_else(|p| p.into_inner())
    }
    pub fn poke(&self) {
        self.wake.notify_one();
    }
    pub fn stop_job(&self, id: &str) {
        if let Some((_, t)) = self.running().get(id) {
            t.cancel();
        }
    }

    fn claim(&self, k: &Kernel) -> Result<Option<Job>> {
        k.db().write(|tx| {
            // Due timers on waiting jobs, and leases whose holder died.
            let mut due = tx.prepare_cached("SELECT id, state FROM jobs WHERE (state='waiting' AND run_at<=?1 AND run_at>0) OR (state='running' AND lease_until<?1)")?;
            let stale: Vec<(String, String)> = due.query_map([tx.now], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
            for (id, state) in stale {
                if state == "running" && self.running().contains_key(&id) {
                    // The computer slept, so the lease lapsed while we still hold the job.
                    tx.execute("UPDATE jobs SET lease_until=? WHERE id=?", params![tx.now + LEASE, id])?;
                    continue;
                }
                let ev = if state == "waiting" { JobEvent::Wake } else { JobEvent::LeaseExpired };
                tx.advance::<JobMachine>(&id, ev, None)?;
            }
            let kinds = k.job_kinds();
            let mut q = tx.prepare_cached(
                "SELECT * FROM jobs j WHERE state='queued' AND run_at<=?1
                 AND (j.workspace_id IS NULL OR j.kind='kernel.forget_again' OR NOT EXISTS (SELECT 1 FROM holds h WHERE h.workspace_id=j.workspace_id))
                 AND (lane IS NULL OR NOT EXISTS (SELECT 1 FROM jobs o WHERE o.lane=j.lane AND o.id<>j.id AND (o.state='running' OR (o.state IN ('queued','waiting') AND o.created_at<j.created_at))))
                 ORDER BY priority DESC, run_at, created_at LIMIT 50",
            )?;
            let next = q.query_map([tx.now], load)?.collect::<rusqlite::Result<Vec<_>>>()?.into_iter().find(|j| kinds.contains(&j.kind.as_str()));
            let Some(mut job) = next else { return Ok(None) };
            tx.execute(
                "UPDATE jobs SET lease_owner=?, lease_until=?, attempts=attempts+1 WHERE id=?",
                params![self.owner, tx.now + LEASE, job.id],
            )?;
            tx.advance::<JobMachine>(&job.id, JobEvent::Claim, None)?;
            job.attempts += 1;
            job.state = JobState::Running;
            Ok(Some(job))
        })
    }

    pub async fn run(self: Arc<Self>, k: Kernel) {
        let stop = k.stopping();
        let permits = Arc::new(tokio::sync::Semaphore::new(self.slots));
        loop {
            if stop.is_cancelled() {
                break;
            }
            let Ok(permit) = permits.clone().acquire_owned().await else { break };
            match self.claim(&k) {
                Ok(Some(job)) => {
                    // Ours from this moment until its result is written. A clock that jumps in between (a
                    // computer that slept) must not make it look abandoned and run it a second time.
                    let hold = self.hold(&job.id, k.stopping().child_token());
                    let (me, k) = (self.clone(), k.clone());
                    tokio::spawn(async move {
                        me.execute(k, job, &hold.token).await;
                        drop(hold);
                        drop(permit);
                        me.poke();
                    });
                    continue;
                }
                Ok(None) => {}
                Err(e) => tracing::error!(error = ?e, "could not claim a job"),
            }
            drop(permit);
            tokio::select! {
                _ = stop.cancelled() => break,
                _ = self.wake.notified() => {}
                _ = tokio::time::sleep(Duration::from_millis(1000)) => {}
            }
        }
    }

    fn hold(self: &Arc<Self>, id: &str, token: CancellationToken) -> Hold {
        let n = self.holds.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.running().insert(id.to_string(), (n, token.clone()));
        Hold { of: self.clone(), id: id.to_string(), n, token }
    }

    async fn execute(&self, k: Kernel, job: Job, token: &CancellationToken) {
        let Some(handler) = k.job_handler(&job.kind) else { return };
        let began = k.db().wakes();
        let job = Arc::new(job);
        let ctx = k.ctx_for_job(&job).with_cancel(token.clone());
        let work = tokio::spawn({
            let (h, jc) = (handler.clone(), JobCtx { ctx, job: job.clone() });
            async move { h.run(jc).await }
        });
        let abort = work.abort_handle();
        tokio::pin!(work);
        let result = loop {
            tokio::select! {
                r = &mut work => break r.unwrap_or_else(|e| Err(if e.is_panic() { Error::internal("job panicked") } else { e.into() })),
                _ = token.cancelled() => {
                    // Give the handler a moment to stop cleanly, then cut it off.
                    match tokio::time::timeout(Duration::from_secs(5), &mut work).await {
                        Ok(Ok(r)) => break r,
                        _ => { abort.abort(); break Err(Error::new(Code::Cancelled, "Stopped.")); }
                    }
                }
                _ = tokio::time::sleep(Duration::from_millis((LEASE / 3) as u64)) => {
                    let r = k.db().write(|tx| Ok(tx.execute("UPDATE jobs SET lease_until=? WHERE id=? AND lease_owner=? AND state='running'", params![tx.now + LEASE, job.id, self.owner])?));
                    if matches!(r, Ok(0)) { token.cancel(); }
                }
            }
        };
        if k.stopping().is_cancelled() && result.is_err() {
            // Shutting down: leave the job leased to nobody so the next start picks it up at once.
            let _ = k.db().write(|tx| {
                Ok(tx.execute(
                    "UPDATE jobs SET lease_until=0, attempts=attempts-1 WHERE id=? AND state='running'",
                    [&job.id],
                )?)
            });
            return;
        }
        if let Err(e) = self.settle(&k, &job, &handler, began, result).await {
            tracing::error!(job = %job.id, error = ?e, "could not record a job result");
        }
    }

    async fn settle(
        &self,
        k: &Kernel,
        job: &Job,
        h: &Arc<dyn JobHandler>,
        began: u64,
        result: Result<Outcome>,
    ) -> Result<()> {
        let gave_up = k.db().write(|tx| {
            let state: String = tx.query_row("SELECT state FROM jobs WHERE id=?", [&job.id], |r| r.get(0))?;
            if JobMachine::parse(&state) != Some(JobState::Running) {
                return Ok(None); // cancelled or taken over while we worked
            }
            match result {
                Ok(Outcome::Done(v)) => {
                    tx.execute(
                        "UPDATE jobs SET result=?, error=NULL, lease_until=NULL WHERE id=?",
                        params![v.to_string(), job.id],
                    )?;
                    tx.advance::<JobMachine>(&job.id, JobEvent::Finish, None)?;
                    tx.wake_jobs(&job.id)?;
                }
                // What it wants to wait for happened while it was still at work: it looks again at once.
                Ok(Outcome::Wait { key, .. }) if k.db().woken_since(began, &key) => {
                    tx.execute(
                        "UPDATE jobs SET run_at=?, attempts=0, lease_until=NULL WHERE id=?",
                        params![tx.now, job.id],
                    )?;
                    tx.advance::<JobMachine>(&job.id, JobEvent::Retry, Some(&key))?;
                }
                Ok(Outcome::Wait { key, until }) => {
                    tx.execute(
                        "UPDATE jobs SET wait_for=?, run_at=?, attempts=0, lease_until=NULL WHERE id=?",
                        params![key, until.unwrap_or(0), job.id],
                    )?;
                    tx.advance::<JobMachine>(&job.id, JobEvent::Wait, Some(&key))?;
                }
                Ok(Outcome::Again { at }) => {
                    tx.execute(
                        "UPDATE jobs SET run_at=?, attempts=0, lease_until=NULL WHERE id=?",
                        params![at, job.id],
                    )?;
                    tx.advance::<JobMachine>(&job.id, JobEvent::Retry, Some("scheduled again"))?;
                }
                Err(e) => {
                    tx.execute(
                        "UPDATE jobs SET error=?, lease_until=NULL WHERE id=?",
                        params![serde_json::to_string(&e)?, job.id],
                    )?;
                    if e.code == Code::Cancelled {
                        tx.advance::<JobMachine>(&job.id, JobEvent::Cancel, Some(&e.message))?;
                    } else if job.attempts < job.max_attempts
                        && (e.code.is_transient() || e.code == Code::Internal)
                    {
                        tx.execute(
                            "UPDATE jobs SET run_at=? WHERE id=?",
                            params![tx.now + backoff(&job.id, job.attempts), job.id],
                        )?;
                        tx.advance::<JobMachine>(&job.id, JobEvent::Retry, Some(&e.message))?;
                    } else {
                        tx.advance::<JobMachine>(&job.id, JobEvent::Fail, Some(&e.message))?;
                        tx.wake_jobs(&job.id)?;
                        return Ok(Some(e));
                    }
                }
            }
            Ok(None)
        })?;
        if let Some(e) = gave_up {
            h.gave_up(k, job, &e).await;
        }
        Ok(())
    }
}
