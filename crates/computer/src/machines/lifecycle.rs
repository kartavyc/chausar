use super::{
    Event, Machine, Phase, Record, Request, Response, State, Status, get, lookup, recovery, same_backend,
    unavailable,
};
use chausar_kernel::{Dispatch, JobCtx, JobHandler, Kernel, MINUTE, NewJob, Outcome, Result, Subscriber, Tx};
use rusqlite::{Connection, params};
use serde::Deserialize;
use serde_json::json;

pub(super) const JOB: &str = "kernel.computer_machine";
const CHECK_EVERY: i64 = MINUTE;

#[derive(Deserialize)]
struct Payload {
    workspace_id: String,
    id: String,
    generation: u64,
}

fn key(id: &str) -> String {
    format!("computer_machine:{id}")
}

/// Cleanup is reserved by the originating engine and survives a held or moved workspace.
pub fn schedule(tx: &Tx, ws: &str, id: &str) -> Result<()> {
    let generation = get(tx, ws, id)?.generation;
    let key = key(id);
    let mut work = NewJob::new(ws, JOB, json!({"workspace_id":ws,"id":id,"generation":generation}))
        .dedupe(format!("{key}:{generation}"))
        .lane(&key);
    work.workspace_id = None;
    tx.enqueue(work)?;
    tx.wake_jobs(&key)?;
    Ok(())
}

pub(super) fn start(k: &Kernel) -> Result<()> {
    k.db().write(|tx| {
        let pending = tx
            .prepare("SELECT workspace_id,id FROM computer_machines WHERE state<>'stopped'")?
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for (ws, id) in pending {
            schedule(tx, &ws, &id)?;
        }
        Ok(())
    })
}

pub(super) fn workspace_active(db: &Connection, ws: &str) -> Result<bool> {
    let active =
        db.query_row("SELECT EXISTS(SELECT 1 FROM workspaces WHERE id=? AND state='active')", [ws], |r| {
            r.get(0)
        })?;
    Ok(active && !chausar_kernel::hold::is_held(db, ws)?)
}

pub(super) fn has_active_members(db: &Connection, record: &Record) -> Result<bool> {
    if !workspace_active(db, &record.workspace_id)? {
        return Ok(false);
    }
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM computer_machine_assignments AS a
          JOIN agents AS bot ON bot.id=a.agent_id AND bot.workspace_id=a.workspace_id
          WHERE a.workspace_id=? AND a.machine_id=? AND bot.state<>'archived')",
        params![record.workspace_id, record.id],
        |r| r.get(0),
    )?)
}

pub(super) fn fence(tx: &Tx, record: &Record, event: Event) -> Result<()> {
    tx.advance::<Machine>(&record.id, event, None)?;
    tx.execute(
        "UPDATE computer_machines SET generation=generation+1,error=NULL,provider_active=NULL,running_since=NULL,recovery_work=NULL WHERE id=?",
        [&record.id],
    )?;
    Ok(())
}

pub fn request_stop(tx: &Tx, record: &Record) -> Result<()> {
    let current = get(tx, &record.workspace_id, &record.id)?;
    if current.generation != record.generation {
        return Ok(());
    }
    if matches!(current.state, State::Queued | State::Starting | State::Running)
        || (current.state == State::Stopping && current.recovery_pending)
    {
        fence(tx, &current, Event::Stop)?;
    }
    if current.state != State::Stopped {
        schedule(tx, &current.workspace_id, &current.id)?;
    }
    Ok(())
}

pub(super) fn request_start(tx: &Tx, record: &Record) -> Result<()> {
    if record.state == State::Stopped {
        fence(tx, record, Event::Retry)?;
    }
    schedule(tx, &record.workspace_id, &record.id)
}

pub(super) struct AuthorityChanged;

#[async_trait::async_trait]
impl Subscriber for AuthorityChanged {
    async fn on_event(&self, k: &Kernel, event: &chausar_kernel::Event) -> Result<()> {
        let Some(ws) = event.workspace_id.as_deref() else { return Ok(()) };
        k.db().write(|tx| {
            let active = tx
                .prepare("SELECT * FROM computer_machines WHERE workspace_id=? AND state IN ('queued','starting','running')")?
                .query_map([ws], super::row)?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            for item in active {
                if !has_active_members(tx, &item)? {
                    request_stop(tx, &item)?;
                }
            }
            Ok(())
        })
    }
}

pub(super) fn store_status(tx: &Tx, record: &Record, status: &Status) -> Result<()> {
    tx.execute(
        "UPDATE computer_machines SET disk_seen=max(disk_seen,?),disk_used_bytes=coalesce(?,disk_used_bytes),
         disk_free_bytes=coalesce(?,disk_free_bytes),provider_active=?,error=NULL WHERE id=?",
        params![
            status.disk_id.is_some(),
            status.disk_used_bytes,
            status.disk_free_bytes,
            status.active_work,
            record.id
        ],
    )?;
    Ok(())
}

fn claim(job: &JobCtx, ws: &str, id: &str, generation: u64) -> Result<Option<Record>> {
    job.write(|tx| {
        let Some(item) = lookup(tx, ws, id)? else { return Ok(None) };
        if item.generation != generation {
            return Ok(None);
        }
        if matches!(item.state, State::Queued | State::Starting | State::Running)
            && !has_active_members(tx, &item)?
        {
            request_stop(tx, &item)?;
            return Ok(None);
        } else if item.state == State::Queued {
            tx.advance::<Machine>(&item.id, Event::Start, None)?;
        }
        Ok(Some(get(tx, ws, id)?))
    })
}

pub(super) struct Worker;

#[async_trait::async_trait]
impl JobHandler for Worker {
    async fn run(&self, job: JobCtx) -> Result<Outcome> {
        let Payload { workspace_id: ws, id, generation } = job.payload()?;
        let Some(initial) = job.read(|db| lookup(db, &ws, &id))? else { return Outcome::done() };
        if initial.state == State::Stopped || initial.generation != generation {
            return Outcome::done();
        }
        let Ok(backend) = same_backend(&job.k, &initial) else {
            // Keep accepting local stops and revocations with the provider disconnected.
            let Some(item) = claim(&job, &ws, &id, generation)? else { return Outcome::done() };
            remember_error(&job, &item, &unavailable())?;
            return Ok(wait(&job, &id));
        };
        let _guard = backend.gate.lock().await;
        let Some(item) = claim(&job, &ws, &id, generation)? else { return Outcome::done() };
        if item.state == State::Stopped {
            return Outcome::done();
        }
        let result = async {
            if item.recovery_pending {
                recovery::reconcile(&job, &backend, &item).await?;
            } else {
                reconcile(&job, &backend, &item).await?;
            }
            let current = job.read(|db| get(db, &ws, &id))?;
            if current.state == State::Running {
                prepare_layout(&job, &backend, &current).await?;
            }
            Ok::<_, chausar_kernel::Error>(())
        }
        .await;
        if let Err(error) = result {
            let message = if item.recovery_pending { error } else { unavailable() };
            remember_error(&job, &item, &message)?;
        }
        let current = job.read(|db| get(db, &ws, &id))?;
        if current.state == State::Stopped || current.generation != generation {
            Outcome::done()
        } else {
            Ok(wait(&job, &id))
        }
    }
}

fn wait(job: &JobCtx, id: &str) -> Outcome {
    Outcome::Wait { key: key(id), until: Some(job.k.now() + CHECK_EVERY) }
}

fn remember_error(job: &JobCtx, item: &Record, error: &chausar_kernel::Error) -> Result<()> {
    job.write(|tx| {
        tx.execute(
            "UPDATE computer_machines SET error=?,provider_active=NULL WHERE id=? AND generation=?",
            params![error.message, item.id, item.sql_generation()?],
        )?;
        Ok(())
    })
}

// Called with the backend gate held, using the inspected generation and the
// foreground timestamp re-read in the transaction that will reserve the stop.
fn idle_stop(now: i64, item: &Record, status: &Status) -> bool {
    use super::idle::{BackgroundWork, Decision, IdlePolicy, IdleSnapshot, evaluate};
    let policy = IdlePolicy::default();
    let snapshot = IdleSnapshot {
        metered: item.metering == super::Metering::Running,
        running_since: item.running_since,
        last_foreground_at: item.last_used_at,
        awake_until: status.awake_until,
        active_control_until: item.last_used_at.map(|at| at.saturating_add(policy.idle_ms)),
        passive_view_until: (status.passive_view == Some(true)).then(|| now.saturating_add(CHECK_EVERY)),
        executing: status.active_work == Some(true),
        background: match (status.active_work, status.background_work) {
            (_, Some(true)) => BackgroundWork::Active,
            (None, _) => BackgroundWork::Unknown,
            _ => BackgroundWork::Idle,
        },
    };
    matches!(evaluate(now, policy, &snapshot), Decision::Stop(_))
}

async fn reconcile(job: &JobCtx, backend: &super::Backend, item: &Record) -> Result<()> {
    let target = item.target();
    let seen = backend.call(Request::Inspect { target: target.clone() }).await?.status(&target)?;
    if seen.generation > item.generation
        || (item.state == State::Running && seen.generation != item.generation)
        || (item.state != State::Stopping && item.disk_seen && seen.phase == Phase::Missing)
    {
        return Err(unavailable());
    }
    // Record disk ownership before a dispatch can be interrupted.
    let current = job.write(|tx| {
        let current = get(tx, &item.workspace_id, &item.id)?;
        if current.generation != item.generation || current.state != item.state {
            return Ok(false);
        }
        store_status(tx, item, &seen)?;
        Ok(true)
    })?;
    if !current {
        return Ok(());
    }
    let confirmed = |status: &Status| match item.state {
        State::Starting => status.phase == Phase::Running && status.generation == item.generation,
        State::Stopping => status.phase != Phase::Running && status.generation == item.generation,
        _ => true,
    };
    let status =
        if confirmed(&seen) { seen } else { dispatch(job, backend, item, seen.disk_id.is_some()).await? };
    if !confirmed(&status)
        || status.generation > item.generation
        || (item.state != State::Stopping && item.disk_seen && status.phase == Phase::Missing)
    {
        return Err(unavailable());
    }
    job.write(|tx| {
        let current = get(tx, &item.workspace_id, &item.id)?;
        if current.generation != item.generation || current.state != item.state {
            return Ok(());
        }
        if current.state != State::Stopping && current.disk_seen && status.phase == Phase::Missing {
            return Err(unavailable());
        }
        store_status(tx, item, &status)?;
        match current.state {
            State::Starting if has_active_members(tx, &current)? => {
                tx.advance::<Machine>(&item.id, Event::Ready, None)?;
                tx.execute(
                    "UPDATE computer_machines SET running_since=?,last_used_at=NULL WHERE id=?",
                    params![tx.now, item.id],
                )?;
            }
            State::Starting => request_stop(tx, &current)?,
            State::Running if status.phase != Phase::Running || idle_stop(tx.now, &current, &status) => {
                request_stop(tx, &current)?;
            }
            State::Stopping => {
                tx.advance::<Machine>(&item.id, Event::Stopped, None)?;
            }
            _ => {}
        }
        Ok(())
    })
}

async fn dispatch(job: &JobCtx, backend: &super::Backend, item: &Record, saw_disk: bool) -> Result<Status> {
    let target = item.target();
    let generation = item.generation;
    let (verb, request) = if item.state == State::Starting {
        if !job.read(|db| has_active_members(db, item))? {
            return Err(unavailable());
        }
        (
            "start",
            Request::Start {
                target: target.clone(),
                generation,
                require_existing_disk: item.disk_seen || saw_disk,
            },
        )
    } else {
        ("stop", Request::Stop { target: target.clone(), generation })
    };
    let key = format!("computer-machine:{}:{verb}:{generation}", item.id);
    let receipt = job
        .external(
            JOB,
            &key,
            "Change remote computer power",
            json!({"id":item.id,"workspace_id":item.workspace_id,"operation":verb}),
            || async {
                let ready = job.read(|db| {
                    let current = get(db, &item.workspace_id, &item.id)?;
                    Ok(current.generation == generation
                        && current.state == item.state
                        && (item.state == State::Stopping || has_active_members(db, &current)?))
                });
                if !matches!(ready, Ok(true)) {
                    return Dispatch::Rejected(unavailable());
                }
                match backend.call(request).await.and_then(|response| response.status(&target)) {
                    Ok(status) => Dispatch::Confirmed(json!(status)),
                    Err(_) => Dispatch::Unknown(unavailable().message),
                }
            },
        )
        .await?;
    let status = serde_json::from_value::<Status>(receipt.response.ok_or_else(unavailable)?)?;
    Response::Status { status }.status(&target)
}

async fn prepare_layout(job: &JobCtx, backend: &super::Backend, item: &Record) -> Result<()> {
    let agents = job.read(|db| {
        let mut query = db.prepare(
            "SELECT a.agent_id FROM computer_machine_assignments a JOIN agents bot
             ON bot.id=a.agent_id AND bot.workspace_id=a.workspace_id WHERE a.workspace_id=?
             AND a.machine_id=? AND a.layout_generation IS NOT ? AND bot.state<>'archived'
             ORDER BY a.agent_id LIMIT 8",
        )?;
        Ok(query
            .query_map(params![item.workspace_id, item.id, item.sql_generation()?], |r| {
                r.get::<_, String>(0)
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?)
    })?;
    let mut unavailable_layout = false;
    for agent_id in agents {
        if !super::provider::component(&agent_id) {
            return Err(unavailable());
        }
        let key = format!("computer-machine:{}:layout:{}:{agent_id}", item.id, item.generation);
        let target = item.target();
        let prepared = job
            .external(
                JOB,
                &key,
                "Prepare remote computer folders",
                json!({"id":item.id,"workspace_id":item.workspace_id,"agent_id":agent_id}),
                || async {
                    let ready = job.read(|db| {
                        let current = get(db, &item.workspace_id, &item.id)?;
                        Ok(current.generation == item.generation
                            && current.state == State::Running
                            && workspace_active(db, &item.workspace_id)?)
                    });
                    if !matches!(ready, Ok(true)) {
                        return Dispatch::Rejected(unavailable());
                    }
                    match backend
                        .call(Request::EnsureLayout {
                            target,
                            generation: item.generation,
                            agent_id: agent_id.clone(),
                        })
                        .await
                    {
                        Ok(Response::Ready) => Dispatch::Confirmed(json!({"ready":true})),
                        _ => Dispatch::Unknown(unavailable().message),
                    }
                },
            )
            .await;
        if prepared.is_err() {
            unavailable_layout = true;
            continue;
        }
        job.write(|tx| {
            tx.execute(
                "UPDATE computer_machine_assignments SET layout_generation=? WHERE workspace_id=? AND machine_id=? AND agent_id=?
                 AND EXISTS(SELECT 1 FROM computer_machines WHERE id=? AND generation=? AND state='running')",
                params![item.sql_generation()?,item.workspace_id,item.id,agent_id,item.id,item.sql_generation()?],
            )?;
            Ok(())
        })?;
    }
    if unavailable_layout { Err(unavailable()) } else { Ok(()) }
}
