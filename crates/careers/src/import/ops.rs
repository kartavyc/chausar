//! Checking, running and looking at imports.

use super::contact::{self, Contact, Said};
use super::{Old, Options, Report, Safety, bring, get, line, record};
use crate::db::{all, count, strings};
use crate::machines::*;
use chausar_kernel::rusqlite::params;
use chausar_kernel::{
    Actor, ById, Ctx, Empty, Error, JobCtx, JobHandler, Kernel, NewJob, Op, Outcome, Result, Setup, Tx,
};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;

/// Do the import and undo it, to learn exactly what it would do.
fn rehearse(c: &Ctx, ws: &str, old: &Old, opt: &Options, contact: &Contact) -> Result<Report> {
    let mut out = None;
    let undone = c.write::<()>(|tx| {
        out = Some(bring(tx, ws, "rehearsal", old, opt, contact)?);
        Err(Error::internal("undone on purpose"))
    });
    match (out, undone) {
        (Some(r), _) => Ok(r),
        (None, Err(e)) => Err(e),
        (None, Ok(())) => Err(Error::internal("a rehearsal ended without a report")),
    }
}
fn remember(tx: &Tx, ws: &str, import: &str, s: &Said) -> Result<()> {
    tx.execute(
        "INSERT INTO careers_import_rows(workspace_id,source,key,checksum,outcome,import_id,at) VALUES(?,'consent',?,?,'added',?,?) ON CONFLICT DO NOTHING",
        params![ws, s.key, crate::text::sha(&s.text), import, tx.now],
    )?;
    Ok(())
}
async fn apply(c: &Ctx, id: &str) -> Result<()> {
    let ws = c.workspace()?.to_string();
    let i = c.read(|db| {
        crate::out::may_import(db, &ws)?;
        get(db, &ws, id)
    })?;
    let old = Old::open(&i.folder)?;
    if old.files != i.files {
        return Err(Error::conflict("The copies have changed since they were checked.")
            .recovery("Check them again, then import."));
    }
    let mut contact = Contact::read(&old, &i.options, c.k.now())?;
    let erased = |v: &str| c.read(|db| crate::stages::tombstoned(db, &ws, v));
    contact.leave(erased)?;
    let seen = |key: &str| {
        c.read(|db| {
            Ok(count(db, "SELECT count(*) FROM careers_import_rows WHERE workspace_id=? AND source='consent' AND key=?", [&ws, key])? > 0)
        })
    };
    let safety =
        contact::carry(c, &contact, erased, seen, |s| c.write(|tx| remember(tx, &ws, id, s))).await?;
    // Erased over there since the last import, so erased here as well.
    for gone in old.rows("case.tombstones")? {
        let held = "SELECT id FROM careers_candidates WHERE workspace_id=? AND ref=? AND name!='Erased'";
        for who in c.read(|db| strings(db, held, [&ws, &gone.key]))? {
            crate::forget::everywhere(c, &who, "erased in the old service")?;
        }
    }
    c.write(|tx| {
        // Looked at again here, where nobody can be turned on in between.
        crate::out::may_import(tx, &ws)?;
        get(tx, &ws, id)?;
        let mut r = bring(tx, &ws, id, &old, &i.options, &contact)?;
        r.safety = safety;
        tx.execute(
            "UPDATE careers_imports SET report=?, problem=NULL, updated_at=? WHERE workspace_id=? AND id=?",
            params![serde_json::to_string(&r)?, tx.now, ws, id],
        )?;
        tx.advance::<ImportMachine>(id, ImportEvent::Finish, None)?;
        Ok(())
    })
}

struct ImportJob;
#[derive(Deserialize)]
struct Payload {
    id: String,
}
#[async_trait::async_trait]
impl JobHandler for ImportJob {
    async fn run(&self, job: JobCtx) -> Result<Outcome> {
        let p: Payload = job.payload()?;
        // A restart can hand over a job whose work had just been saved.
        if job.read(|c| get(c, job.workspace()?, &p.id))?.state == ImportState::Running {
            apply(&Ctx::clone(&job).with_actor(Actor::system("careers")), &p.id).await?;
        }
        Outcome::done()
    }
    async fn gave_up(&self, k: &Kernel, job: &chausar_kernel::job::Job, error: &Error) {
        let Some(id) = job.payload["id"].as_str() else { return };
        let Some(ws) = job.workspace_id.as_deref() else { return };
        let done = k.db().write_as("system:careers", |tx| {
            // Jobs queued by older versions may reference another desk.
            // Never mark that desk's import failed on a retry.
            if get(tx, ws, id)?.state != ImportState::Running {
                return Ok(());
            }
            let why = [error.message.as_str(), error.recovery.as_deref().unwrap_or_default()].join(" ");
            tx.execute(
                "UPDATE careers_imports SET problem=?, updated_at=? WHERE workspace_id=? AND id=?",
                params![why.trim(), tx.now, ws, id],
            )?;
            tx.advance::<ImportMachine>(id, ImportEvent::Fail, Some(why.trim()))?;
            Ok(())
        });
        if let Err(e) = done {
            tracing::error!(error = %e.message, "could not record a failed import");
        }
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct Check {
    /// Full path of a folder with copies of the old service's seven databases.
    pub folder: String,
    #[serde(default)]
    pub options: Options,
}

pub fn register(s: &mut Setup) {
    s.job("careers.import", ImportJob);
    s.ops.add(
        Op::write("careers.import_check", "Check copies of the old service's records")
            .describe("Reads the copies and shows, table by table, what an import would add, leave out or hold back. Brings nothing in.")
            .ui_only()
            .timeout(600),
        |c: Ctx, i: Check| async move {
            let ws = c.workspace()?.to_string();
            let old = Old::open(&i.folder)?;
            let mut contact = Contact::read(&old, &i.options, c.k.now())?;
            contact.leave(|v| c.read(|db| crate::stages::tombstoned(db, &ws, v)))?;
            let mut r = rehearse(&c, &ws, &old, &i.options, &contact)?;
            let yes = contact.said.iter().filter(|s| s.granted).count() as u32;
            r.safety = Safety { blocks: contact.blocks.len() as u32, blocks_checked: 0, refusals: contact.said.len() as u32 - yes, agreements: yes };
            c.write(|tx| record(tx, &ws, &i.folder, &old, &i.options, &r))
        },
    );
    s.ops.add(
        Op::write("careers.import_apply", "Bring in records that were checked")
            .describe("Blocks and consent first, then the rest. Nothing is sent for anyone brought in until you turn that on. Running it again adds nothing.")
            .ui_only(),
        |c: Ctx, i: ById| async move {
            let ws = c.workspace()?.to_string();
            c.read(|db| {
                crate::out::may_import(db, &ws)?;
                get(db, &ws, &i.id)
            })?;
            crate::out::settle_down(&c, "Sending is off until moving over is finished.").await?;
            c.write(|tx| {
                get(tx, &ws, &i.id)?;
                crate::out::may_import(tx, &ws)?;
                tx.advance::<ImportMachine>(&i.id, ImportEvent::Apply, None)?;
                tx.enqueue(NewJob::new(&ws, "careers.import", json!({"id": i.id})).dedupe(format!("careers.import:{ws}")).attempts(3))?;
                get(tx, &ws, &i.id)
            })
        },
    );
    s.ops.add(Op::read("careers.import", "See one import"), |c: Ctx, i: ById| async move {
        c.read(|db| get(db, c.workspace()?, &i.id))
    });
    s.ops.add(
        Op::read("careers.imports", "List imports from the old service"),
        |c: Ctx, _: Empty| async move {
            let ws = c.workspace()?.to_string();
            c.read(|db| {
                all(
                    db,
                    "SELECT * FROM careers_imports WHERE workspace_id=? ORDER BY created_at DESC",
                    [&ws],
                    line,
                )
            })
        },
    );
}
