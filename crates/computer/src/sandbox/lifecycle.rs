use super::{Event, Row, Sandbox, State, get, lookup, same_store, workspace_ready};
use chausar_kernel::{Error, JobCtx, JobHandler, MINUTE, Ms, NewJob, Outcome, Result, SECOND, Tx};
use rusqlite::params;
use serde::Deserialize;
use serde_json::json;

// Cleanup must still run if the workspace is held, deleted or moved. A fixed
// engine job only touches a previously reserved row and its exact Podman container.
pub(super) const JOB: &str = "kernel.computer_sandbox";
const SETTLE: Ms = 15 * SECOND;

#[derive(Deserialize)]
struct Payload {
    workspace_id: String,
    id: String,
}

fn key(id: &str) -> String {
    format!("computer_sandbox:{id}")
}

pub(super) fn schedule(tx: &Tx, ws: &str, id: &str) -> Result<()> {
    let mut work = NewJob::new(ws, JOB, json!({"workspace_id": ws, "id": id})).dedupe(key(id)).lane(key(id));
    work.workspace_id = None;
    tx.enqueue(work)?;
    tx.wake_jobs(&key(id))?;
    Ok(())
}

fn wait(id: &str, at: Ms) -> Result<Outcome> {
    Ok(Outcome::Wait { key: key(id), until: Some(at) })
}

fn expired() -> Error {
    Error::unavailable(
        "The development sandbox could not start before its workspace or lifetime became unavailable.",
    )
}

fn interrupted() -> Error {
    Error::unavailable(
        "Starting the sandbox was interrupted. Chausar will check for a container and remove it.",
    )
}

fn failed(tx: &Tx, item: &Row, error: &Error) -> Result<()> {
    let id = &item.record.id;
    if item.record.state == State::Starting {
        tx.advance::<Sandbox>(id, Event::Close, Some("start interrupted or failed"))?;
    }
    tx.execute(
        "UPDATE computer_sandboxes SET start_error=?,cleanup_after=? WHERE id=?",
        params![serde_json::to_string(error)?, tx.now + SETTLE, id],
    )?;
    Ok(())
}

pub(super) struct Worker;

#[async_trait::async_trait]
impl JobHandler for Worker {
    async fn run(&self, job: JobCtx) -> Result<Outcome> {
        let Payload { workspace_id: ws, id } = job.payload()?;
        let claimed = job.write(|tx| {
            let Some(item) = lookup(tx, &ws, &id)? else { return Ok(None) };
            let state = item.record.state;
            if matches!(state, State::Queued | State::Active)
                && (item.record.expires_at <= tx.now || !workspace_ready(tx, &ws)?)
            {
                let event = if state == State::Queued { Event::Cancel } else { Event::Close };
                tx.advance::<Sandbox>(&id, event, Some("lifetime or workspace ended"))?;
            } else if state == State::Queued {
                tx.advance::<Sandbox>(&id, Event::Begin, None)?;
                return Ok(Some(item));
            } else if state == State::Starting {
                // This job used to own the attempt. A crash may have happened after Podman
                // created or started the container. Only removal can be retried safely.
                failed(tx, &item, &interrupted())?;
            }
            Ok(None)
        })?;
        if let Some(item) = claimed {
            let started = job.step("start container", || provision(&job, &item)).await;
            job.write(|tx| {
                let current = get(tx, &ws, &id)?;
                match started {
                    Ok(()) if current.record.state == State::Starting => {
                        if current.record.expires_at <= tx.now || !workspace_ready(tx, &ws)? {
                            tx.advance::<Sandbox>(&id, Event::Close, Some("lifetime or workspace ended"))?;
                        } else {
                            tx.advance::<Sandbox>(&id, Event::Ready, None)?;
                        }
                    }
                    Err(ref error) => failed(tx, &current, error)?,
                    _ => {}
                }
                Ok(())
            })?;
        }
        let item = job.read(|db| get(db, &ws, &id))?;
        match item.record.state {
            State::Active => wait(&id, item.record.expires_at),
            State::Closing => cleanup(&job, &item).await,
            _ => Outcome::done(),
        }
    }
}

fn time_left(job: &JobCtx, item: &Row) -> Result<u64> {
    job.read(|db| {
        let current = get(db, &item.record.workspace_id, &item.record.id)?.record;
        let seconds = (current.expires_at - job.k.now()) / SECOND;
        if current.state != State::Starting || seconds < 1 || !workspace_ready(db, &current.workspace_id)? {
            return Err(expired());
        }
        Ok(seconds as u64)
    })
}

async fn provision(job: &JobCtx, item: &Row) -> Result<()> {
    let runtime = same_store(job, item, true).await?;
    let home = job.k.home().root();
    let id = &item.record.id;
    runtime.create(home, id, &item.record.image, time_left(job, item)?).await?;
    let container = runtime
        .inspect(home, id)
        .await?
        .ok_or_else(|| Error::unavailable("Podman did not find the sandbox it just created."))?;
    container.check_mounts()?;
    time_left(job, item)?;
    runtime.start(home, &container).await?;
    let running = runtime.inspect(home, id).await?.is_some_and(|container| container.running());
    if !running {
        return Err(Error::unavailable("The development sandbox did not stay running.")
            .recovery("Check that the configured image contains a working /usr/bin/sleep."));
    }
    Ok(())
}

async fn cleanup(job: &JobCtx, item: &Row) -> Result<Outcome> {
    let id = &item.record.id;
    if let Some(at) = item.cleanup_after.filter(|at| *at > job.k.now()) {
        return wait(id, at);
    }
    let removed = job
        .step("remove container", || async {
            let runtime = same_store(job, item, false).await?;
            runtime.remove(job.k.home().root(), id).await
        })
        .await;
    let retry = removed.is_err();
    job.write(|tx| {
        let error = removed.as_ref().err().map(serde_json::to_string).transpose()?;
        tx.execute("UPDATE computer_sandboxes SET cleanup_error=? WHERE id=?", params![error, id])?;
        if !retry {
            tx.advance::<Sandbox>(id, Event::Removed, None)?;
        }
        Ok(())
    })?;
    if retry { wait(id, job.k.now() + MINUTE) } else { Outcome::done() }
}
