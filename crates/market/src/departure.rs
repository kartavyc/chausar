//! Keep the desk in step with the candidate's service lifecycle in Job search.

use crate::final_notice;
use chausar_kernel::{
    Actor, Error, Event, JobCtx, JobHandler, Kernel, NewJob, Outcome, RecordStage, Result, Setup, Subscriber,
};
use rusqlite::{Connection, params};
use serde::Deserialize;
use serde_json::{Map, Value, json};

const JOB: &str = "market.departure";

#[derive(Clone, Deserialize)]
struct Change {
    candidate: String,
    boundary: i64,
    event: String,
    prepare_notice: bool,
}

#[derive(Clone, PartialEq, Eq)]
struct Client {
    id: String,
    version: u32,
    state: String,
    installation: String,
    opted_out: bool,
    fields: Value,
}

impl Change {
    fn current(&self, db: &Connection, ws: &str) -> Result<Option<Client>> {
        if !final_notice::lifecycle(db, ws, &self.candidate)?
            .is_some_and(|(boundary, event)| boundary == self.boundary && event == self.event)
        {
            return Ok(None);
        }
        let mut q = db.prepare_cached(
            "SELECT o.id, o.version, o.state, i.id, c.opted_out_at IS NOT NULL, o.fields
             FROM objects o
             JOIN careers_candidates c ON c.workspace_id=o.workspace_id AND c.id=?2
             JOIN market_installations i ON i.workspace_id=o.workspace_id AND i.kind='playbook'
                 AND i.ref_id='job-search-service' AND i.state IN ('installed','active','paused')
             WHERE o.workspace_id=?1 AND o.type='js_client' AND o.archived_at IS NULL AND o.merged_into IS NULL
               AND o.state IN ('enquired','invited','joining','active','leaving')
               AND o.fields ->> '$.candidate'=c.id AND o.fields ->> '$.ref'=c.ref
               AND c.name<>'Erased' AND (c.state='closed')=?3
             LIMIT 2",
        )?;
        let clients = q
            .query_map(params![ws, self.candidate, self.event == "close"], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, u32>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, bool>(4)?,
                    r.get::<_, String>(5)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let [(id, version, state, installation, opted_out, fields)] = clients.as_slice() else {
            return Ok(None);
        };
        Ok(Some(Client {
            id: id.clone(),
            version: *version,
            state: state.clone(),
            installation: installation.clone(),
            opted_out: *opted_out,
            fields: serde_json::from_str(fields)?,
        }))
    }
}

struct Listen;

#[async_trait::async_trait]
impl Subscriber for Listen {
    async fn on_event(&self, k: &Kernel, e: &Event) -> Result<()> {
        let (Some(ws), Some(event @ ("close" | "reopen" | "restart"))) =
            (e.workspace_id.as_deref(), e.data["event"].as_str())
        else {
            return Ok(());
        };
        if e.kind != "state" || e.data["machine"] != "careers_stage" || k.ops().get("objects.move").is_none()
        {
            return Ok(());
        }
        k.db().write_as("system:market", |tx| {
            let dedupe = format!("{JOB}:{}", e.seq);
            let seen: bool =
                tx.query_row("SELECT EXISTS(SELECT 1 FROM jobs WHERE dedupe=?)", [&dedupe], |r| r.get(0))?;
            if seen {
                return Ok(());
            }
            // A saved version of Client replies may still own these steps. Its draft goes
            // through the same closure and receipt checks as the one prepared here.
            if event == "close"
                && let Some(workflow) = e.actor.strip_prefix("workflow:")
                && legacy_reply(tx, ws, workflow)?
            {
                return Ok(());
            }
            tx.enqueue(
                NewJob::new(
                    ws,
                    JOB,
                    json!({
                        "candidate": e.entity_id, "boundary": e.seq, "event": event,
                        "prepare_notice": !e.actor.starts_with("system:") && !e.actor.starts_with("agent:")
                    }),
                )
                .dedupe(dedupe)
                .lane(format!("{JOB}:{}", e.entity_id))
                .attempts(6),
            )?;
            Ok(())
        })
    }
}

fn legacy_reply(db: &Connection, ws: &str, workflow: &str) -> Result<bool> {
    Ok(db.query_row(
        r#"SELECT EXISTS(
           SELECT 1 FROM market_installations i, json_each(i.items) item,
             json_each(i.files ->> '$."workflows/client-replies.json"', '$.definition.nodes') node
           WHERE i.workspace_id=?1 AND i.ref_id='job-search-service' AND i.kind='playbook'
             AND item.value ->> '$.key'='workflow:client-replies' AND item.value ->> '$.id'=?2
             AND node.value ->> '$.id'='last_send'
         )"#,
        params![ws, workflow],
        |r| r.get(0),
    )?)
}

struct Reconcile;

#[async_trait::async_trait]
impl JobHandler for Reconcile {
    async fn run(&self, job: JobCtx) -> Result<Outcome> {
        let change: Change = job.payload()?;
        let ws = job.workspace()?.to_string();
        let Some(mut client) = job.read(|db| change.current(db, &ws))? else { return Outcome::done() };
        let held = |expected: &Client| {
            let ws = ws.clone();
            let change = change.clone();
            let expected = expected.clone();
            job.ctx.clone().with_write_check(move |db| {
                if change.current(db, &ws)?.as_ref() != Some(&expected) {
                    return Err(Error::conflict("This record changed since you opened it."));
                }
                Ok(())
            })
        };
        if change.event != "close" {
            if client.state == "leaving" {
                held(&client).call("objects.move", json!({"id": client.id, "event": change.event})).await?;
            }
            return Outcome::done();
        }
        if client.state != "leaving" {
            held(&client).call("objects.move", json!({"id": client.id, "event": "leave"})).await?;
            let Some(moved) = job.read(|db| change.current(db, &ws))? else { return Outcome::done() };
            client = moved;
        }

        if client.opted_out || !change.prepare_notice || client.fields["email"].as_str().is_none() {
            return Outcome::done();
        }

        let old = job.read(|db| {
            let mut q = db.prepare_cached(
                "SELECT id FROM outreach_sequences WHERE workspace_id=?1 AND about_type='js_client'
                   AND about_id=?2 AND state IN ('needs_approval','active','paused','attention')
                   AND NOT EXISTS (SELECT 1 FROM events WHERE entity_id=outreach_sequences.id
                      AND workspace_id=?1 AND topic='outreach_sequences' AND kind='created' AND seq>?3)",
            )?;
            Ok(q.query_map(params![ws, client.id, change.boundary], |r| r.get::<_, String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?)
        })?;
        for id in old {
            held(&client).call("outreach.stop", json!({"id": id})).await?;
        }
        let mailbox = job.read(|db| {
            Ok(db.query_row(
                "SELECT answers ->> '$.desk_mailbox' FROM market_installations WHERE workspace_id=? AND id=?",
                params![ws, client.installation],
                |r| r.get::<_, Option<String>>(0),
            )?.filter(|mailbox| !mailbox.is_empty()))
        })?;
        let Some(mailbox) = mailbox else { return Outcome::done() };
        let letter = job
            .call(
                "playbooks.render",
                json!({"installation": client.installation, "record": client.id, "message": final_notice::MESSAGE}),
            )
            .await?;
        let about = json!({"type": "js_client", "id": client.id});
        // The service record is the basis even when the owner closes it from Job search.
        let draft = job.step("last_letter", || async {
            let draft = held(&client).call("outreach.start", json!({
                "recipient": {"address": client.fields["email"], "name": client.fields["name"], "channel": "email"},
                "from": {"connection_id": mailbox},
                "about": about, "basis": about, "purpose": "service", "approval": "each",
                "steps": [{"subject": letter["subject"], "text": letter["body"]}]
            })).await?;
            Ok(json!({"sequence": draft["id"], "step": draft["steps"][0]["id"]}))
        }).await?;
        held(&client)
            .call(
                "objects.update",
                json!({
                    "id": client.id, "version": client.version,
                    "fields": {"final_notice_sequence": draft["sequence"], "final_notice_step": draft["step"]}
                }),
            )
            .await?;
        Outcome::done()
    }
}

fn reset_notice(_: &Connection, _: &str, stage: &RecordStage<'_>) -> Result<Map<String, Value>> {
    let mut fields = Map::new();
    if stage.type_ == "js_client"
        && matches!(stage.event, Some("reopen" | "restart"))
        && matches!(stage.actor, Actor::System { name } if name == JOB)
    {
        for field in [
            "final_notice_sequence",
            "final_notice_step",
            "asked_about",
            "asked_version",
            "asked_sequence",
            "asked_message_version",
        ] {
            fields.insert(field.into(), Value::Null);
        }
        fields.insert("asked".into(), json!("nothing"));
    }
    Ok(fields)
}

pub(super) fn register(s: &mut Setup) {
    s.record_stage(reset_notice);
    s.subscribe(JOB, &["careers_candidates"], Listen);
    s.job(JOB, Reconcile);
}
