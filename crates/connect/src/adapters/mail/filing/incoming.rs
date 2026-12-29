//! Choose exactly one rule in the transaction that emits inbox.received.
//! Queued work carries IDs only. It cannot supply an operation, sender or destination.
use super::*;
use crate::inbox::{self, ingest};
use chausar_kernel::{JobCtx, JobHandler, NewJob, Outcome};

pub(super) const JOB: &str = "connect.file_mail";

fn winner<'a>(rules: &'a [Rule], from: &str) -> Option<&'a Rule> {
    email::mailbox(from).ok()?;
    let (_, host) = from.rsplit_once('@')?;
    rules
        .iter()
        .filter(|r| match r.sender.strip_prefix('@') {
            Some(domain) => address::domain_covers(domain, host, true),
            None => r.sender == from,
        })
        .max_by_key(|r| (!r.sender.starts_with('@'), r.sender.len()))
}

pub(crate) fn enqueue(tx: &Tx, row: &Connection, it: &Inbound, id: &str) -> Result<()> {
    if row.orphaned
        || it.group
        || it.meta["folder_ids"] != json!(["INBOX"])
        || it.meta["ambiguous_sender"] == true
        || it.meta["automatic"] == true
        || ingest::is_bounce(it)
        || !it.meta["message_id"].is_string()
    {
        return Ok(());
    }
    let Some((validity, uid)) =
        it.external_id.split_once(':').and_then(|(v, u)| organize::number(v).zip(organize::number(u)))
    else {
        return Ok(());
    };
    let (_, rules) = saved(tx, row)?;
    let Some(rule) = winner(&rules, &it.from.to_lowercase()) else { return Ok(()) };
    // Never fall back to a broader grant if the winning rule cannot run.
    if rule.inbox == validity && uid >= rule.first {
        let payload = json!({"connection_id":row.id,"message_id":id,"rule_id":rule.id});
        tx.enqueue(
            NewJob::new(&row.workspace_id, JOB, payload)
                .lane(format!("file-mail:{}", row.id))
                .dedupe(format!("file-mail:{id}"))
                .attempts(1),
        )?;
    }
    Ok(())
}

#[derive(Deserialize)]
pub(in crate::adapters::mail) struct Pending {
    connection_id: String,
    pub(in crate::adapters::mail) message_id: String,
    pub(in crate::adapters::mail) rule_id: String,
}

impl Pending {
    pub(in crate::adapters::mail) fn verify(&self, c: &Conn, folder: Option<u32>) -> Result<String> {
        let ws = c.ctx.workspace()?;
        c.ctx.read(|db| {
            chausar_kernel::hold::require_running(db, ws)?;
            let state = current(db, c)?;
            let msg = inbox::message(db, ws, &self.message_id)?;
            let source = organize::source(db, ws, &c.row, &msg.id)?;
            let from: String = db
                .query_row(
                    "SELECT i.address FROM inbox_identities i JOIN inbox_people p ON p.id=i.person_id
                 WHERE i.workspace_id=? AND i.channel='mail' AND i.id=? AND p.workspace_id=i.workspace_id
                 AND (p.forgotten_at IS NULL OR p.lifted_at IS NOT NULL)",
                    params![ws, msg.identity_id],
                    |r| r.get(0),
                )
                .optional()?
                .ok_or_else(stale)?;
            let rule = winner(&state.rules, &from).ok_or_else(stale)?;
            if self.rule_id != rule.id
                || rule.credential != state.credential
                || source.folder.is_some()
                || source.validity != rule.inbox
                || source.uid < rule.first
                || folder.is_some_and(|v| v != rule.folder)
                || !msg.meta["approval_mailbox"].is_string()
                || !folders::current_arrival(db, &c.row, &msg)?
            {
                return Err(stale());
            }
            Ok(rule.destination.clone())
        })
    }
}

pub(super) struct File;

#[async_trait::async_trait]
impl JobHandler for File {
    async fn run(&self, job: JobCtx) -> Result<Outcome> {
        let pending: Pending = job.payload()?;
        let row = job.read(|db| connection::get(db, job.workspace()?, &pending.connection_id))?;
        let c = crate::poll::hub(&job)?.conn(&job, row)?;
        job.step("move", || move_inbox::file(&c, &pending)).await?;
        Outcome::done()
    }
}
