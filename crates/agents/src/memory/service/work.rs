use super::{Copy, MemoryShare, REVOKE, SHARE, ShareEvent, ShareState, get, selection, transport};
use chausar_kernel::{Code, Dispatch, Error, JobCtx, JobHandler, NewJob, Outcome, Result, Tx};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub(super) const JOB: &str = "agents.memory_service";

#[derive(Deserialize)]
struct Request {
    id: String,
    purge: bool,
}

#[derive(Deserialize, Serialize)]
enum Attempt {
    Confirmed,
    Uncertain,
    Stopped,
}

pub(super) fn key(id: &str, purge: bool) -> String {
    let action = if purge { "purge" } else { "store" };
    format!("verified:memory-service:{id}:{action}")
}

pub(super) fn enqueue(tx: &Tx, ws: &str, id: &str, purge: bool) -> Result<()> {
    let job = tx.enqueue(
        NewJob::new(ws, JOB, json!({ "id": id, "purge": purge }))
            .lane(format!("memory-service:{id}"))
            .dedupe(key(id, purge))
            .attempts(8),
    )?;
    tx.execute("UPDATE conversation_memory_shares SET job_id=? WHERE id=?", params![job, id])?;
    Ok(())
}

pub(super) fn retry(tx: &Tx, row: &Copy) -> Result<()> {
    let purge = match row.share.state {
        ShareState::Queued => false,
        ShareState::Purging => true,
        _ => return Ok(()),
    };
    match (row.job_id.as_deref(), row.share.job_state.as_deref()) {
        (Some(id), Some("failed")) => {
            tx.retry_job(id)?;
        }
        (_, None | Some("cancelled")) => enqueue(tx, &row.workspace_id, &row.share.id, purge)?,
        _ => {}
    }
    Ok(())
}

fn current(job: &JobCtx, row: &Copy) -> Result<Option<Value>> {
    job.read(|db| {
        let ws = &row.workspace_id;
        let chat = &row.conversation_id;
        let Some(latest) = get(db, ws, &row.share.id)? else { return Ok(None) };
        if latest.share.state != ShareState::Queued
            || selection::chat_agent(db, ws, chat)?.as_deref() != Some(row.agent_id.as_str())
        {
            return Ok(None);
        }
        let Some(turns) = selection::selection(db, job.k.vault(), ws, chat, &row.agent_id, &row.message_ids)?
        else {
            return Ok(None);
        };
        Ok((selection::hash(&turns)? == row.content_hash).then(|| selection::body(turns)))
    })
}

pub(super) struct Deliver;

#[async_trait::async_trait]
impl JobHandler for Deliver {
    async fn run(&self, job: JobCtx) -> Result<Outcome> {
        let Request { id, purge } = job.payload()?;
        let ws = job.workspace()?;
        let expected = if purge { ShareState::Purging } else { ShareState::Queued };
        let Some(row) = job.read(|db| get(db, ws, &id))? else { return Outcome::done() };
        if row.share.state != expected {
            return Outcome::done();
        }
        let (tool, summary, done, unknown) = if purge {
            (REVOKE, "Remove a memory service copy", ShareEvent::Purge, ShareEvent::LosePurge)
        } else {
            (SHARE, "Send reviewed chat text to a memory service", ShareEvent::Deliver, ShareEvent::LoseTrack)
        };
        let result = job
            .step("receipt", || async {
                let receipt = job
                    .external(
                        tool,
                        &key(&id, purge),
                        summary,
                        json!({ "destination": row.share.destination, "copy_id": id }),
                        || async {
                            let prepared = transport::prepare(&row.origin, &id).await;
                            let (client, url) = match prepared {
                                Ok(client) => client,
                                Err(e) => return Dispatch::Rejected(e),
                            };
                            // Recheck consent and the exact text after DNS and the durable receipt.
                            let body = if purge {
                                None
                            } else {
                                match current(&job, &row) {
                                    Ok(Some(body)) => Some(body),
                                    Ok(None) => {
                                        return Dispatch::Rejected(Error::conflict(
                                            "The reviewed chat text is no longer available to send.",
                                        ));
                                    }
                                    Err(e) => return Dispatch::Rejected(e),
                                }
                            };
                            transport::request(client, url, body).await
                        },
                    )
                    .await;
                match receipt {
                    Ok(_) => Ok(Attempt::Confirmed),
                    Err(e) if e.code == Code::Uncertain => Ok(Attempt::Uncertain),
                    Err(e) if !purge && e.code == Code::Conflict => Ok(Attempt::Stopped),
                    Err(e) => Err(e),
                }
            })
            .await?;
        let event = match result {
            Attempt::Confirmed => done,
            Attempt::Uncertain => unknown,
            Attempt::Stopped => ShareEvent::Stop,
        };
        job.write(|tx| {
            if get(tx, ws, &id)?.is_some_and(|c| c.share.state == expected) {
                tx.advance::<MemoryShare>(&id, event, None)?;
            }
            Ok(())
        })?;
        Outcome::done()
    }
}
