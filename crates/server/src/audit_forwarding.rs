//! Owner-enrolled delivery of a fixed projection of committed administrative events.
use chausar_kernel::external::{self, ReceiptState};
use chausar_kernel::rusqlite::{Connection, OptionalExtension, params};
use chausar_kernel::{
    Code, Ctx, DONE, Dispatch, Done, Effect, Empty, Error, JobCtx, JobHandler, MINUTE, Ms, NewEvent, NewJob,
    Op, Outcome, Result, SECOND, Secret, Setup, Vault, new_id,
};
use chausar_net::{Guard, Url};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{sync::Arc, time::Duration};
use tokio::sync::Mutex;

#[cfg(test)]
mod tests;

const FORWARDING_DESCRIPTION: &str =
    "Send redacted administrative audit events from this point onward to one monitoring endpoint.";
const DELIVERY_UNCONFIRMED: &str = "The audit receiver did not confirm delivery.";
const ENABLE: &str = "audit.forwarding_enable";
const DISABLE: &str = "audit.forwarding_disable";
const STATUS: &str = "audit.forwarding_status";
const JOB: &str = "kernel.audit_forward";
const TOOL: &str = "audit.forward";
const DESTINATION: &str = "audit:forwarding_destination";
const SETTLE: Ms = MINUTE;
const POLL: Ms = MINUTE;
const TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Enable {
    destination: String,
}

#[derive(Serialize, JsonSchema)]
struct Status {
    enabled: bool,
    cursor: Option<i64>,
    failures: u32,
    retry_at: Option<Ms>,
    uncertain_receipt: Option<String>,
}

struct Stream {
    id: String,
    cursor: i64,
    settled_through: i64,
    settle_at: Ms,
    failures: u32,
    retry_at: Option<Ms>,
    uncertain_receipt: Option<String>,
}

fn stream(c: &Connection) -> Result<Option<Stream>> {
    // A home put back from a backup or opened on another installation gets a new lineage.
    let lineage = chausar_kernel::mark::lineage(c)?;
    Ok(c.query_row(
        "SELECT stream_id,cursor,settled_through,settle_at,failures,retry_at,uncertain_receipt
         FROM audit_forwarding WHERE singleton=1 AND lineage=?",
        [lineage],
        |r| {
            Ok(Stream {
                id: r.get(0)?,
                cursor: r.get(1)?,
                settled_through: r.get(2)?,
                settle_at: r.get(3)?,
                failures: r.get(4)?,
                retry_at: r.get(5)?,
                uncertain_receipt: r.get(6)?,
            })
        },
    )
    .optional()?)
}

fn owner(c: &Ctx) -> Result<()> {
    if c.is_host_owner() {
        Ok(())
    } else {
        Err(Error::new(Code::Denied, "Only the owner on this computer can manage audit forwarding."))
    }
}

fn destination(raw: &str) -> Result<Url> {
    let invalid =
        || Error::invalid("Enter an HTTPS audit destination without credentials, a query, or a fragment.");
    let url = Url::parse(raw.trim()).map_err(|_| invalid())?;
    if url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || !(url.scheme() == "https" || url.scheme() == "http" && chausar_net::secret::this_computer(&url))
    {
        return Err(invalid());
    }
    Ok(url)
}

fn head(c: &Connection) -> Result<i64> {
    Ok(c.query_row("SELECT coalesce(max(seq),0) FROM events", [], |r| r.get(0))?)
}

fn changed(tx: &chausar_kernel::Tx, kind: &str) -> Result<()> {
    tx.emit(NewEvent {
        workspace_id: None,
        topic: "audit_forwarding".into(),
        kind: kind.into(),
        entity_id: "audit_forwarding".into(),
        data: json!({}),
    })?;
    Ok(())
}

fn enroll(c: &Ctx, url: &Url) -> Result<Done> {
    c.write(|tx| {
        if stream(tx)?.is_some() {
            return if c.k.vault().get_in(tx, DESTINATION)?.is_some_and(|old| old.expose() == url.as_str()) {
                Ok(DONE)
            } else {
                Err(Error::conflict("Turn off audit forwarding before choosing another destination."))
            };
        }
        let id = new_id("audit");
        let lineage = chausar_kernel::mark::lineage(tx)?
            .ok_or_else(|| Error::unavailable("Audit forwarding could not start."))?;
        let cursor = head(tx)?;
        tx.execute("DELETE FROM audit_forwarding WHERE singleton=1", [])?;
        c.k.vault().put(tx, DESTINATION, &Secret::new(url.to_string()))?;
        tx.execute(
            "INSERT INTO audit_forwarding(singleton,stream_id,lineage,cursor,settled_through,settle_at)
             VALUES(1,?1,?2,?3,?3,0)",
            params![id, lineage, cursor],
        )?;
        let mut job = NewJob::new("", JOB, json!(id)).dedupe(format!("{JOB}:{id}"));
        job.workspace_id = None;
        tx.enqueue(job)?;
        changed(tx, "enabled")?;
        Ok(DONE)
    })
}

pub(super) fn register(s: &mut Setup) {
    // Disable waits for the current attempt and prevents a later one after it returns.
    let gate = Arc::new(Mutex::new(()));
    s.job(JOB, Forward(gate.clone()));
    let enable = gate.clone();
    s.ops.add(
        Op::new(Effect::Admin, ENABLE, "Turn on audit forwarding").describe(FORWARDING_DESCRIPTION).ui_only(),
        move |c: Ctx, i: Enable| {
            let gate = enable.clone();
            async move {
                owner(&c)?;
                let url = destination(&i.destination)?;
                let _hold = gate.lock().await;
                enroll(&c, &url)
            }
        },
    );
    s.ops.add(
        Op::new(Effect::Admin, DISABLE, "Turn off audit forwarding").ui_only(),
        move |c: Ctx, _: Empty| {
            let gate = gate.clone();
            async move {
                owner(&c)?;
                let _hold = gate.lock().await;
                c.write(|tx| {
                    Vault::remove_named(tx, DESTINATION)?;
                    if tx.execute("DELETE FROM audit_forwarding WHERE singleton=1", [])? > 0 {
                        changed(tx, "disabled")?;
                    }
                    Ok(DONE)
                })
            }
        },
    );
    s.ops.add(
        Op::new(Effect::Admin, STATUS, "Check audit forwarding").ui_only(),
        |c: Ctx, _: Empty| async move {
            owner(&c)?;
            let current = c.read(stream)?;
            Ok(Status {
                enabled: current.is_some(),
                cursor: current.as_ref().map(|s| s.cursor),
                failures: current.as_ref().map_or(0, |s| s.failures),
                retry_at: current.as_ref().and_then(|s| s.retry_at),
                uncertain_receipt: current.and_then(|s| s.uncertain_receipt),
            })
        },
    );
}

/// Return only a hard-coded classification and timestamp. Workspaces that are personal,
/// archived, gone or held contribute no records.
fn next_event(c: &Connection, after: i64, through: i64) -> Result<Option<(i64, String, Ms)>> {
    Ok(c.prepare_cached(
        "SELECT seq, action, at FROM (
           SELECT e.seq, e.at, CASE
             WHEN e.workspace_id IS NULL THEN CASE e.topic || '.' || e.kind
               WHEN 'devices.paired' THEN 'device.paired'
               WHEN 'devices.revoked' THEN 'device.revoked'
               WHEN 'devices.updated' THEN 'device.access_changed'
               WHEN 'devices.chrome_access' THEN 'device.browser_access_changed'
               WHEN 'devices.custom_roles_changed' THEN 'device.roles_changed'
               WHEN 'devices.directory' THEN 'directory.changed'
               WHEN 'devices.team_created' THEN 'team.created'
               WHEN 'devices.team_admin_granted' THEN 'device.access_changed'
               WHEN 'devices.team_admin_ended' THEN 'device.access_changed'
               WHEN 'account.updated' THEN 'account.settings_changed'
               WHEN 'account_sessions.updated' THEN 'account.settings_changed'
             END
             WHEN w.kind='business' AND w.state='active' AND h.workspace_id IS NULL THEN
               CASE e.topic || '.' || e.kind
                 WHEN 'policies.created' THEN 'permission.created'
                 WHEN 'policies.updated' THEN 'permission.updated'
                 WHEN 'policies.deleted' THEN 'permission.deleted'
                 WHEN 'approvals.created' THEN 'approval.requested'
                 WHEN 'approvals.state' THEN 'approval.state_changed'
                 WHEN 'workspaces.created' THEN 'workspace.created'
               END
           END AS action
           FROM events e
           LEFT JOIN workspaces w ON w.id=e.workspace_id
           LEFT JOIN holds h ON h.workspace_id=e.workspace_id
           WHERE e.seq>?1 AND e.seq<=?2
         ) WHERE action IS NOT NULL ORDER BY seq LIMIT 1",
    )?
    .query_row(params![after, through], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
    .optional()?)
}

struct Forward(Arc<Mutex<()>>);

#[async_trait::async_trait]
impl JobHandler for Forward {
    async fn run(&self, job: JobCtx) -> Result<Outcome> {
        let _hold = self.0.lock().await;
        let id: String = job.payload()?;
        forward(&job.ctx, &id).await
    }
}

fn again(at: Ms) -> Result<Outcome> {
    Ok(Outcome::Again { at })
}

async fn forward(c: &Ctx, id: &str) -> Result<Outcome> {
    let Some(s) = c.read(stream)?.filter(|s| s.id == id) else {
        return Outcome::done();
    };
    let now = c.k.now();
    if let Some(receipt) = &s.uncertain_receipt
        && matches!(
            c.read(|db| external::get(db, receipt))?.state,
            ReceiptState::Sending | ReceiptState::Uncertain
        )
    {
        return again(now + POLL);
    }
    if let Some(at) = s.retry_at
        && at > now
    {
        return again(at);
    }
    if s.cursor >= s.settled_through {
        // Age the high-water mark after observing it committed. A long transaction cannot
        // backdate its way past this mark, and a newer sequence cannot jump the cursor.
        let (last, found) = c.read(|db| {
            let last = head(db)?;
            Ok((last, next_event(db, s.cursor, last)?.is_some()))
        })?;
        let ready = now + SETTLE;
        change(c, id, |tx| {
            if found {
                tx.execute(
                    "UPDATE audit_forwarding SET settled_through=?,settle_at=? WHERE stream_id=?",
                    params![last, ready, id],
                )?;
            } else if last > s.cursor {
                tx.execute("UPDATE audit_forwarding SET cursor=? WHERE stream_id=?", params![last, id])?;
            }
            Ok(())
        })?;
        return again(if found { ready } else { now + POLL });
    }
    if s.settle_at > now {
        return again(s.settle_at);
    }
    let Some((seq, action, at)) = c.read(|db| next_event(db, s.cursor, s.settled_through))? else {
        advance(c, id, s.settled_through)?;
        return again(now);
    };
    let event_id = hex::encode(Sha256::digest(format!("{id}:{seq}")));
    let mut body = serde_json::to_vec(&json!({"id": event_id, "action": action, "at": at}))?;
    body.push(b'\n');
    let saved =
        c.k.vault()
            .get(DESTINATION)?
            .ok_or_else(|| Error::unavailable("Audit forwarding could not start."))?;
    let url = destination(saved.expose())?;
    let record = c
        .external(
            TOOL,
            &format!("audit:{event_id}"),
            "Forward one redacted audit event",
            json!({"id": event_id}),
            || async { post(c, seq, &url, &event_id, body).await },
        )
        .await;
    match record {
        Ok(_) => {
            advance(c, id, seq)?;
            again(c.k.now())
        }
        Err(e) if e.code == Code::Uncertain => {
            let receipt = e
                .data
                .as_ref()
                .and_then(|d| d["receipt_id"].as_str())
                .ok_or_else(|| Error::internal("audit receipt missing from uncertain delivery"))?;
            change(c, id, |tx| {
                tx.execute(
                    "UPDATE audit_forwarding SET uncertain_receipt=? WHERE stream_id=?",
                    params![receipt, id],
                )?;
                Ok(())
            })?;
            again(c.k.now() + POLL)
        }
        Err(_) => {
            let failures = s.failures.saturating_add(1);
            let retry = c.k.now() + (30 * SECOND * (1 << failures.saturating_sub(1).min(7))).min(60 * MINUTE);
            change(c, id, |tx| {
                tx.execute(
                    "UPDATE audit_forwarding SET failures=?,retry_at=?,uncertain_receipt=NULL WHERE stream_id=?",
                    params![failures, retry, id],
                )?;
                Ok(())
            })?;
            again(retry)
        }
    }
}

fn change(c: &Ctx, id: &str, f: impl FnOnce(&chausar_kernel::Tx) -> Result<()>) -> Result<()> {
    c.write(|tx| {
        if stream(tx)?.is_some_and(|s| s.id == id) {
            f(tx)?;
        }
        Ok(())
    })
}

fn advance(c: &Ctx, id: &str, cursor: i64) -> Result<()> {
    change(c, id, |tx| {
        tx.execute(
            "UPDATE audit_forwarding SET cursor=?,failures=0,retry_at=NULL,uncertain_receipt=NULL WHERE stream_id=?",
            params![cursor, id],
        )?;
        Ok(())
    })
}

fn rejected() -> Error {
    Error::unavailable("The audit receiver did not accept the event.")
}

async fn post(c: &Ctx, seq: i64, url: &Url, id: &str, body: Vec<u8>) -> Dispatch {
    let local = chausar_net::secret::this_computer(url);
    let guard = Guard {
        allowed_hosts: if local {
            vec![url.host_str().unwrap_or_default().trim_matches(['[', ']']).into()]
        } else {
            vec![]
        },
        ..Guard::default()
    };
    let addrs = match tokio::time::timeout(TIMEOUT, chausar_net::resolve(url, &guard)).await {
        Ok(Ok(addrs)) if !local || addrs.iter().all(|a| a.ip().is_loopback()) => addrs,
        _ => return Dispatch::Rejected(rejected()),
    };
    let Ok(client) = chausar_net::pinned(url, &addrs, TIMEOUT) else {
        return Dispatch::Rejected(rejected());
    };
    // A hold can change while the receipt is saved or the address is looked up.
    if !matches!(c.read(|db| next_event(db, seq - 1, seq)), Ok(Some(_))) {
        return Dispatch::Rejected(rejected());
    }
    let result = client
        .post(url.clone())
        .header("Content-Type", "application/x-ndjson")
        .header("Idempotency-Key", id)
        .body(body)
        .send()
        .await;
    match result {
        Ok(r) if r.status().is_success() => Dispatch::Confirmed(json!({})),
        // A receiver must use non-2xx only for rejected events. Response bodies never enter Chausar.
        Ok(_) => Dispatch::Rejected(rejected()),
        Err(e) if e.is_connect() => Dispatch::Rejected(rejected()),
        Err(_) => Dispatch::Unknown(DELIVERY_UNCONFIRMED.into()),
    }
}
