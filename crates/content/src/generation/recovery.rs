//! An accepted job is a receipt to check, never another order. All checks are tied to
//! the workspace, original connector, server, sealed credential revision and provider job.
use super::{
    GenerateInput, Generation, GenerationEvent as Event, GenerationMachine as Machine,
    GenerationState as State, JOB, Poll, Provider,
    adapters::{self, Queue},
    base_in, chat, finish, get, pin, provider, spend, store_outputs,
};
use chausar_kernel::{
    Code, Ctx, Error, JobCtx, Kernel, NewJob, Outcome, Result, SECOND, Secret, Tx,
    external::{self, Receipt, ReceiptState},
    rusqlite::{Connection, OptionalExtension, params},
};
use serde_json::{Value, json};

pub(super) fn notice(state: State, paid: bool, can_resume: bool) -> Option<String> {
    if !paid {
        return None;
    }
    Some(match state {
        State::Paused if !can_resume => "Check the job with the original provider. Its account cannot be verified here. Do not submit it again.",
        State::Paused => "Checks stopped. The provider may still finish and charge. Resume checks for the same job instead of ordering again.",
        State::Stopping => "Waiting for the original response. The provider may still finish and charge. Do not submit again.",
        State::Uncertain => "The provider may have accepted this order. Check the original account before making another request.",
        State::Cancelled => "Chausar stopped waiting. Check the provider for any charges.",
        State::Submitted | State::Dispatching => "Stopping checks does not cancel work at the provider or guarantee a refund.",
        _ => return None,
    }.into())
}

pub(super) struct Account {
    pub key: Secret,
    pub base: String,
    pub binding: String,
}

pub(super) fn account(db: &Connection, k: &Kernel, ws: &str, p: &Provider) -> Result<Option<Account>> {
    let Some(connector) = p.connector else {
        return Ok(Some(Account { key: Secret::new(""), base: String::new(), binding: String::new() }));
    };
    let has: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='connections')",
        [],
        |r| r.get(0),
    )?;
    if !has {
        return Ok(None);
    }
    let id:Option<String>=db.query_row(
        "SELECT id FROM connections WHERE workspace_id=? AND connector=? AND state IN ('ready','needs_attention') ORDER BY state='ready' DESC, coalesce(last_ok_at,0) DESC,id LIMIT 1",
        [ws,connector],|r|r.get(0)).optional()?;
    let Some(id) = id else {
        return Ok(None);
    };
    let Some((key, revision)) = k.vault().versioned_in(db, &format!("connection:{id}:token"))? else {
        return Ok(None);
    };
    let base = base_in(db, p, &format!("content.provider.{}.base_url", p.id))?;
    let binding = pin::digest(&[ws.into(), p.id.into(), id, revision, base.clone()]);
    Ok(Some(Account { key, base, binding }))
}

pub(super) fn bound(db: &Connection, k: &Kernel, ws: &str, g: &Generation, p: &Provider) -> Result<Account> {
    let saved: Option<String> = db.query_row(
        "SELECT json_extract(input,'$._account') FROM content_generations WHERE id=? AND workspace_id=?",
        [&g.id, ws],
        |r| r.get(0),
    )?;
    account(db,k,ws,p)?.filter(|a|!p.paid || saved.as_ref()==Some(&a.binding)).ok_or_else(||
        Error::conflict("The original generation account or server is unavailable or has changed. Check the order with the original provider."))
}

// After a quick stop and resume, a previous worker must never pause the replacement job.
pub(super) fn current(db: &Connection, job: &JobCtx, g: &Generation) -> Result<bool> {
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM content_generations WHERE workspace_id=? AND id=? AND job_id=?)",
        [job.workspace()?, &g.id, &job.job.id],
        |r| r.get(0),
    )?)
}

pub(super) fn stop(c: &Ctx, id: &str) -> Result<Generation> {
    let ws = c.workspace()?;
    c.write(|tx| {
        let g = get(tx, ws, id)?;
        let event = match g.state {
            State::Submitted => Event::Pause,
            State::Dispatching if g.quote.paid => Event::Stop,
            State::Dispatching | State::Queued => Event::Cancel,
            State::Paused | State::Stopping | State::Cancelled => return Ok(g),
            _ => return Err(Error::conflict("This request is no longer running. Check its latest result.")),
        };
        tx.advance::<Machine>(id, event, Some("stopped on request"))?;
        if !g.quote.paid {
            let job: Option<String> = tx.query_row(
                "SELECT job_id FROM content_generations WHERE id=? AND workspace_id=?",
                [id, ws],
                |r| r.get(0),
            )?;
            if let Some(job) = job
                && let Ok(j) = chausar_kernel::job::get(tx, &job)
                && j.kind == JOB
                && j.workspace_id.as_deref() == Some(ws)
                && j.payload["generation_id"] == id
            {
                let _ = tx.cancel_job(&job, "local generation stopped");
            }
        }
        chat::settled(tx, &c.k, ws, id)?;
        get(tx, ws, id)
    })
}

fn original(db: &Connection, ws: &str, g: &Generation) -> Result<Receipt> {
    let missing = || {
        Error::conflict(
            "The original provider receipt is missing or does not match. Check with the provider.",
        )
    };
    let id = g.receipt_id.as_deref().ok_or_else(missing)?;
    let receipt = external::get(db, id).map_err(|_| missing())?;
    if receipt.state != ReceiptState::Confirmed
        || receipt.workspace_id.as_deref() != Some(ws)
        || receipt.tool != "content.generate"
        || receipt.key != format!("content-gen:{}", g.id)
        || receipt.request["provider"] != g.provider
        || receipt.request["model"] != g.model
        || g.provider_job_id.as_deref().is_none_or(str::is_empty)
        || receipt.response.as_ref().and_then(|v| v["job_id"].as_str()) != g.provider_job_id.as_deref()
    {
        return Err(missing());
    }
    Ok(receipt)
}

pub(super) fn resume(c: &Ctx, id: &str) -> Result<Generation> {
    let ws = c.workspace()?;
    c.write(|tx| {
        let g = get(tx, ws, id)?;
        if !g.can_resume {
            return Err(Error::conflict(
                "Only a paused provider job with its original receipt can be checked again.",
            ));
        }
        original(tx, ws, &g)?;
        bound(tx, &c.k, ws, &g, &provider(&g.provider)?)?;
        tx.advance::<Machine>(id, Event::Resume, None)?;
        let job = tx.enqueue(NewJob::new(ws, JOB, json!({"generation_id":id})).attempts(4))?;
        tx.execute(
            "UPDATE content_generations SET job_id=?,error=NULL WHERE id=? AND workspace_id=?",
            [job.as_str(), id, ws],
        )?;
        get(tx, ws, id)
    })
}

fn receipt_id(db: &Connection, ws: &str, id: &str) -> Result<Option<String>> {
    Ok(db
        .query_row(
            "SELECT id FROM receipts WHERE workspace_id=? AND key=? AND tool='content.generate'",
            params![ws, format!("content-gen:{id}")],
            |r| r.get(0),
        )
        .optional()?)
}

// On crash, use only the pre-existing receipt. A missing response is never evidence that
// it is safe to make another purchase.
pub(super) fn reconcile(job: &JobCtx, g: &Generation, input: &GenerateInput) -> Result<Outcome> {
    let ws = job.workspace()?;
    let receipt = job.read(|db| receipt_id(db, ws, &g.id)?.map(|id| external::get(db, &id)).transpose())?;
    if let Some(r) = receipt {
        if r.state == ReceiptState::Confirmed {
            return accept(job, g, input, &r);
        }
        if r.state == ReceiptState::Failed {
            return failed(job, g, &Error::invalid("The provider did not accept the request."));
        }
    }
    failed(
        job,
        g,
        &Error::new(
            Code::Uncertain,
            "Check the original provider account. The request will not be repeated.",
        ),
    )
}

pub(super) fn failed(job: &JobCtx, g: &Generation, e: &Error) -> Result<Outcome> {
    let ws = job.workspace()?;
    job.write(|tx| {
        if !current(tx, job, g)?
            || !matches!(get(tx, ws, &g.id)?.state, State::Dispatching | State::Stopping | State::Queued)
        {
            return Ok(());
        }
        let receipt = receipt_id(tx, ws, &g.id)?;
        tx.execute(
            "UPDATE content_generations SET error=?,receipt_id=? WHERE id=? AND workspace_id=?",
            params![e.message, receipt, g.id, ws],
        )?;
        let event = if e.code == Code::Uncertain { Event::LoseTrack } else { Event::Fail };
        tx.advance::<Machine>(&g.id, event, Some(&e.message))?;
        chat::settled(tx, &job.k, ws, &g.id)
    })?;
    Outcome::done()
}

pub(super) fn accept(
    job: &JobCtx,
    g: &Generation,
    input: &GenerateInput,
    receipt: &Receipt,
) -> Result<Outcome> {
    let ws = job.workspace()?;
    let resp = receipt.response.as_ref().unwrap_or(&Value::Null);
    if let Some(pj) = resp["job_id"].as_str().filter(|pj| !pj.is_empty()) {
        let state=job.write(|tx|{
            tx.execute("UPDATE content_generations SET provider_job_id=?, receipt_id=? WHERE id=? AND workspace_id=?",
                params![pj,receipt.id,g.id,ws])?;
            let state=tx.advance::<Machine>(&g.id,Event::Submit,None)?;
            chat::settled(tx,&job.k,ws,&g.id)?;
            Ok(state)
        })?;
        return if state == State::Submitted {
            Ok(Outcome::Again { at: job.k.now() + 2 * SECOND })
        } else {
            Outcome::done()
        };
    }
    let Some(hashes) = resp.get("hashes") else {
        return failed(
            job,
            g,
            &Error::new(
                Code::Uncertain,
                "The provider did not return a job reference. Check the original account before ordering again.",
            ),
        );
    };
    let hashes: Vec<(String, String, i64)> = serde_json::from_value(hashes.clone())?;
    job.write(|tx| {
        tx.execute(
            "UPDATE content_generations SET receipt_id=? WHERE id=? AND workspace_id=?",
            params![receipt.id, g.id, ws],
        )?;
        Ok(())
    })?;
    finish(job, ws, g, input, &hashes)?;
    Outcome::done()
}

fn check_failed(tx: &Tx, job: &JobCtx, g: &Generation, why: &str, event: Event) -> Result<()> {
    if !current(tx, job, g)? {
        return Ok(());
    }
    let state = get(tx, job.workspace()?, &g.id)?.state;
    if state == State::Submitted || (state == State::Paused && event == Event::Fail) {
        tx.execute(
            "UPDATE content_generations SET error=? WHERE id=? AND workspace_id=?",
            [why, g.id.as_str(), job.workspace()?],
        )?;
        tx.advance::<Machine>(&g.id, event, Some(why))?;
        chat::settled(tx, &job.k, job.workspace()?, &g.id)?;
    }
    Ok(())
}

pub(super) async fn poll(
    job: &JobCtx,
    g: &Generation,
    p: &Provider,
    q: Option<Queue>,
    input: &GenerateInput,
) -> Result<Outcome> {
    let ws = job.workspace()?;
    let checked = async {
        let (a, receipt) = job.read(|db| Ok((bound(db, &job.k, ws, g, p)?, original(db, ws, g)?)))?;
        let q = q.ok_or_else(|| Error::invalid("This provider does not support job checks."))?;
        let response = receipt.response.unwrap_or_default();
        let id = g.provider_job_id.as_deref().unwrap_or_default();
        let result = adapters::queue_poll(
            q,
            &a.base,
            &a.key,
            id,
            response["status_url"].as_str(),
            response["result_url"].as_str(),
        )
        .await?;
        match result {
            Poll::Pending => Ok(Outcome::Again { at: job.k.now() + 3 * SECOND }),
            Poll::Failed(why, amount) => {
                spend::provider_charge(job, &g.id, &amount)?;
                job.write(|tx| check_failed(tx, job, g, &why, Event::Fail))?;
                Outcome::done()
            }
            Poll::Done(outs, amount) => {
                spend::provider_charge(job, &g.id, &amount)?;
                let hashes = store_outputs(&job.k, outs, (q == Queue::Replicate).then_some(&a.key)).await?;
                finish(job, ws, g, input, &hashes)?;
                Outcome::done()
            }
        }
    }
    .await;
    match checked {
        Ok(out) => Ok(out),
        Err(e) => {
            job.write(|tx| check_failed(tx, job, g, &e.message, Event::Pause))?;
            Outcome::done()
        }
    }
}
