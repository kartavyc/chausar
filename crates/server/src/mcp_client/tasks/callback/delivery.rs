use super::super::http::Snapshot;
use super::{Client, TIMEOUT, address, binding, check_grant, destination, resume, secret, unavailable, wake};
use crate::devices::hash;
use chausar_kernel::external::{self, ReceiptState};
use chausar_kernel::rusqlite::{OptionalExtension, params};
use chausar_kernel::{
    Code, Ctx, DAY, Dispatch, Error, HOUR, JobCtx, JobHandler, MINUTE, Ms, Outcome, Result, SECOND, Secret,
};
use chausar_net::Guard;
use hmac::{Hmac, KeyInit, Mac};
use serde_json::{Value, json};
use sha2::Sha256;

#[cfg(test)]
mod tests;

const POLL: Ms = 5 * MINUTE;
const LIMIT: usize = 64 * 1024;
const MAX_BODY: usize = 96 * 1024;
const UNCONFIRMED: &str = "The receiver did not confirm the task update.";

pub(super) struct Deliver;
#[async_trait::async_trait]
impl JobHandler for Deliver {
    async fn run(&self, job: JobCtx) -> Result<Outcome> {
        let run: String = job.payload()?;
        match deliver(&job, &run).await {
            Err(e) if matches!(e.code, Code::Denied | Code::NotFound | Code::AuthRequired) => Outcome::done(),
            result => result,
        }
    }
}

fn wait(run: &str, at: Ms) -> Result<Outcome> {
    Ok(Outcome::Wait { key: wake(run), until: Some(at) })
}

async fn deliver(c: &Ctx, run: &str) -> Result<Outcome> {
    let (client, grant, guard) = resume(c, run)?;
    let task = client.snapshot(run).await?;
    let now = c.k.now();
    if now >= task.run.created_at.saturating_add(7 * DAY) {
        return Outcome::done();
    }
    let needs_input = match task.view["status"].as_str() {
        Some("completed" | "failed" | "cancelled") => false,
        Some("needs_input") => true,
        _ => return wait(run, now + POLL),
    };
    let id = delivery_id(&grant, &task);
    let key = format!("task_callback:{id}");
    let result = attempt(c, &key, &id, || async {
        tokio::select! {
            biased;
            _ = guard.cancelled() => Dispatch::Unknown(UNCONFIRMED.into()),
            _ = client.grant.cancelled() => Dispatch::Unknown(UNCONFIRMED.into()),
            _ = client.member.cancelled() => Dispatch::Unknown(UNCONFIRMED.into()),
            outcome = post(&client, &grant, &task, &id) => outcome,
        }
    })
    .await?;
    match result {
        Some(at) => wait(run, at),
        None if needs_input => wait(run, c.k.now() + POLL),
        None => Outcome::done(),
    }
}

// The receipt is the retry journal. Waking on a new run event cannot bypass
// backoff. An ambiguous attempt waits for explicit reconciliation.
async fn attempt<F, Fut>(c: &Ctx, key: &str, id: &str, post: F) -> Result<Option<Ms>>
where
    F: FnOnce() -> Fut,
    Fut: Future<Output = Dispatch>,
{
    let prior = c.read(|db| {
        let receipt: Option<String> = db
            .query_row(
                "SELECT id FROM receipts WHERE workspace_id=? AND key=?",
                params![c.workspace()?, key],
                |r| r.get(0),
            )
            .optional()?;
        receipt.map(|r| external::get(db, &r)).transpose()
    })?;
    let now = c.k.now();
    let delay = |attempts: u32| (30 * SECOND * (1 << attempts.saturating_sub(1).min(7))).min(HOUR);
    let mut number = 1;
    if let Some(r) = prior {
        match r.state {
            ReceiptState::Confirmed => return Ok(None),
            ReceiptState::Sending | ReceiptState::Uncertain => return Ok(Some(now + POLL)),
            ReceiptState::Failed => {
                let due = r.updated_at + delay(r.attempts);
                if now < due {
                    return Ok(Some(due));
                }
            }
            ReceiptState::NotDone => {}
        }
        number = r.attempts.saturating_add(1);
    }
    let sent = c.external("tasks.callback", key, "Send one task update", json!({"id": id}), post).await;
    match sent {
        Ok(_) => Ok(None),
        Err(e) if e.code == Code::Uncertain => Ok(Some(c.k.now() + POLL)),
        Err(e) if e.code.is_transient() => Ok(Some(c.k.now() + delay(number))),
        Err(e) => Err(e),
    }
}

fn delivery_id(grant: &str, task: &Snapshot) -> String {
    // A second card can ask the very same question. Bind its identity without
    // disclosing any engine wait IDs or using a timestamp as the dedupe key.
    let input = if task.view["status"] != "needs_input" {
        Value::Null
    } else if let Some(q) = &task.question {
        q["id"].clone()
    } else {
        let mut ids: Vec<_> = task.run.waiting.iter().filter_map(|w| w["id"].as_str()).collect();
        ids.sort_unstable();
        json!([task.run.turn, task.run.state, ids])
    };
    hash(&json!([grant, task.run.id, task.view["status"], input]).to_string())
}

fn payload(id: &str, view: &Value) -> Result<Vec<u8>> {
    // New fields added to a local task response are private until explicitly reviewed here.
    let mut task = json!({});
    for field in [
        "id",
        "object",
        "bot_id",
        "status",
        "question",
        "options",
        "multiple",
        "error",
        "created_at",
        "updated_at",
        "revision",
    ] {
        if let Some(value) = view.get(field) {
            task[field] = value.clone();
        }
    }
    let output = view["output"].as_str().unwrap_or_default();
    let start = output.ceil_char_boundary(output.len().saturating_sub(LIMIT));
    let truncated = start != 0;
    task["output"] = json!(&output[start..]);
    // JSON escaping and a very large question can each exceed the wire budget.
    // Preserve a usable ID and revision so the client can read the rest locally.
    let encode = |task: &Value, truncated| {
        serde_json::to_vec(&json!({
            "type":"task.settled", "id":id, "task":task, "truncated":truncated,
        }))
    };
    let mut bytes = encode(&task, truncated)?;
    if bytes.len() > MAX_BODY {
        task["output"] = json!("");
        if encode(&task, true)?.len() > MAX_BODY - LIMIT {
            task["question"] = Value::Null;
            task["options"] = Value::Null;
        }
        let room = MAX_BODY.saturating_sub(encode(&task, true)?.len());
        let mut used = 0;
        let mut tail = output.len();
        for (i, ch) in output[start..].char_indices().rev() {
            used += match ch {
                '"' | '\\' | '\n' | '\r' | '\t' | '\u{08}' | '\u{0c}' => 2,
                '\0'..='\u{1f}' => 6,
                _ => ch.len_utf8(),
            };
            if used > room {
                break;
            }
            tail = start + i;
        }
        task["output"] = json!(&output[tail..]);
        bytes = encode(&task, true)?;
    }
    if bytes.len() > MAX_BODY {
        return Err(unavailable());
    }
    Ok(bytes)
}

fn signature(secret: &Secret, body: &[u8], timestamp: Ms) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.expose().as_bytes()).expect("HMAC key");
    mac.update(format!("{timestamp}.").as_bytes());
    mac.update(body);
    format!("t={timestamp},v1={}", hex::encode(mac.finalize().into_bytes()))
}

fn rejected() -> Dispatch {
    Dispatch::Rejected(Error::unavailable("The receiver did not accept the task update."))
}

async fn post(client: &Client, grant: &str, task: &Snapshot, id: &str) -> Dispatch {
    let Ok(Some(saved)) = client.k.vault().get(&address(grant)) else { return rejected() };
    let Ok(url) = destination(saved.expose()) else { return rejected() };
    let Ok(Ok(addrs)) = tokio::time::timeout(TIMEOUT, chausar_net::resolve(&url, &Guard::default())).await
    else {
        return rejected();
    };
    let Ok(http) = chausar_net::pinned(&url, &addrs, TIMEOUT) else { return rejected() };
    let Ok(body) = payload(id, &task.view) else { return rejected() };
    let Ok(key) = secret(client, grant) else { return rejected() };
    let signature = signature(&key, &body, client.k.now() / SECOND);
    // Recheck after the receipt, DNS and signing. Never post a stale question
    // or a task the original reader can no longer retrieve.
    if current(client, grant, task).is_err() {
        return rejected();
    }
    let result = http
        .post(url)
        .header("Content-Type", "application/json")
        .header("Idempotency-Key", id)
        .header("X-Chausar-Delivery", id)
        .header("X-Chausar-Signature", signature)
        .body(body)
        .send()
        .await;
    match result {
        Ok(response) if response.status().is_success() => Dispatch::Confirmed(json!({})),
        Ok(_) => rejected(),
        Err(e) if e.is_connect() => rejected(),
        Err(_) => Dispatch::Unknown(UNCONFIRMED.into()),
    }
}

fn current(client: &Client, grant: &str, task: &Snapshot) -> Result<()> {
    client.current()?;
    client.k.db().read(|db| {
        check_grant(db, &client.key, grant)?;
        if binding(db, &task.run.workspace_id, &task.run.id)?.as_deref() != Some(grant) {
            return Err(unavailable());
        }
        task.verify(&client.k, db, &client.key)?;
        if task.view["status"] == "needs_input" {
            let mut q = db.prepare_cached(
                "SELECT id FROM run_waits WHERE run_id=? AND workspace_id=? AND state='open' ORDER BY created_at,id",
            )?;
            let ids = q.query_map(params![task.run.id, task.run.workspace_id], |r| r.get::<_, String>(0))?
                .collect::<chausar_kernel::rusqlite::Result<Vec<_>>>()?;
            if !ids.iter().map(String::as_str).eq(task.run.waiting.iter().filter_map(|w| w["id"].as_str())) {
                return Err(unavailable());
            }
        }
        Ok(())
    })
}
