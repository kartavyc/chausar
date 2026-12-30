//! Installing programs is a host action. A remote or paired owner can manage other
//! settings but cannot install, start, select or remove a copy through this API.
use super::{Desk, Look, store};
use crate::codex::{
    ID,
    managed::{CodexAction, CodexProgram, Copies, PendingSwitch, busy, denied, stale},
};
use chausar_kernel::{
    Ctx, Effect, Empty, JobCtx, JobHandler, Kernel, NewJob, Op, Outcome, Result, SECOND, Setup, Tx, base,
    rusqlite::Connection,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};

const JOB: &str = "providers.codex_switch";
// Private host setting, excluded from settings.get/set and workspace moves.
// The job alone cannot authorize a switch, including after a cancel or retry.
const REQUEST: &str = "account:codex-switch";
pub const PROGRAM_READY: &str = "codex:program-ready";

#[derive(Serialize, Deserialize)]
struct Request {
    id: String,
    revision: String,
    sha256: Option<String>,
    accounts: String,
    was_default: bool,
}

fn pending(db: &Connection) -> Result<Option<Request>> {
    Ok(base::setting(db, REQUEST)?.map(serde_json::from_value).transpose()?)
}

impl Request {
    fn stalled(&self, db: &Connection) -> Result<bool> {
        Ok(!db
            .prepare_cached(
                "SELECT 1 FROM jobs WHERE id=? AND kind=? AND workspace_id IS NULL
            AND state IN ('queued','running','waiting')",
            )?
            .exists([&self.id, JOB])?)
    }
    fn current(&self, db: &Connection) -> Result<()> {
        if pending(db)?.is_none_or(|r| r.id != self.id) || self.stalled(db)? || accounts(db)? != self.accounts
        {
            return Err(stale());
        }
        Ok(())
    }
}

// Busy and waiting counts necessarily change as work drains. Keep the reviewed
// clients, account identities, grants and choices, including intervening revocations.
fn accounts(db: &Connection) -> Result<String> {
    let mut digest = Sha256::new();
    for p in codex_accounts(db)? {
        let last: Option<i64> = db.query_row(
            "SELECT max(seq) FROM events WHERE topic='providers' AND entity_id=?
             AND kind IN ('review_account_changed','access_revoked')",
            [&p.id],
            |r| r.get(0),
        )?;
        let grants = db
            .prepare_cached(
                "SELECT workspace_id FROM provider_allowed WHERE provider_id=? ORDER BY workspace_id",
            )?
            .query_map([&p.id], |r| r.get::<_, String>(0))?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        digest.update(serde_json::to_vec(&(
            p.id,
            p.name,
            p.reach,
            p.connected,
            p.disabled,
            p.default,
            p.account,
            p.known_as,
            last,
            grants,
        ))?);
    }
    digest.update(serde_json::to_vec(&store::choices(db)?)?);
    Ok(hex::encode(digest.finalize()))
}

// Cancelling an earlier request must not revive the dialog that created
// it, even if the selected copy and every account stayed the same.
fn review(db: &Connection, revision: &str, accounts: &str) -> Result<String> {
    let last: Option<i64> =
        db.query_row("SELECT max(seq) FROM events WHERE topic='settings' AND entity_id=?", [REQUEST], |r| {
            r.get(0)
        })?;
    Ok(hex::encode(Sha256::digest(serde_json::to_vec(&(revision, accounts, last))?)))
}

fn reviewed(
    desk: &Desk,
    c: &Ctx,
    db: &Connection,
    revision: &str,
    seen: &str,
    connection: Option<&str>,
) -> Result<String> {
    desk.reviewed_connection(db, ID, connection, c)?;
    let current = accounts(db)?;
    if (store::get(db, ID)?.connected && connection.is_none()) || review(db, revision, &current)? != seen {
        return Err(stale());
    }
    Ok(current)
}

/// A queue can test its actual recipients without exposing host status or any login.
pub struct ProgramHold {
    id: String,
    providers: Vec<String>,
    default: bool,
    pub needs_review: bool,
}

fn codex_accounts(db: &Connection) -> Result<impl Iterator<Item = super::Provider>> {
    Ok(store::list(db)?.into_iter().filter(|p| p.id == ID || p.codex_account.is_some()))
}

impl ProgramHold {
    pub fn read(db: &Connection) -> Result<Option<Self>> {
        let Some(request) = pending(db)? else { return Ok(None) };
        let mut default = request.was_default;
        let mut providers = vec![];
        for p in codex_accounts(db)? {
            default |= p.default;
            providers.push(p.id);
        }
        Ok(Some(Self { needs_review: request.stalled(db)?, id: request.id, providers, default }))
    }

    pub fn affects(&self, choice: &crate::Choice) -> bool {
        choice.provider_id.as_ref().map_or(self.default, |id| self.providers.contains(id))
    }

    pub fn key(&self, chat: &str) -> String {
        format!("program:{}:{chat}", self.id)
    }
}

fn local(c: &Ctx) -> Result<()> {
    if !c.is_host_owner() || c.approval().is_some() || c.is_optional_fetch() {
        return Err(denied());
    }
    Ok(())
}

fn in_use(desk: &Desk) -> bool {
    desk.hub.all().iter().any(|(_, e)| {
        e.backend.as_ref().and_then(|b| b.codex()).is_some_and(|x| x.switch_busy() || e.in_use())
    })
}

fn status(desk: &Desk, c: &Ctx, manager: &Copies) -> Result<CodexProgram> {
    let mut status = manager.status(c.k.now())?;
    status.switch_busy = Some(in_use(desk));
    c.read(|db| {
        if let Some(r) = pending(db)? {
            status.pending_switch =
                Some(PendingSwitch { needs_review: r.stalled(db)?, id: r.id, sha256: r.sha256 });
        }
        status.switch_review = Some(review(db, &status.revision, &accounts(db)?)?);
        Ok(status)
    })
}

pub(super) fn register(s: &mut Setup, desk: Desk) {
    s.job(JOB, Switch(desk.clone()));
    let reader = desk.clone();
    s.ops.add(
        Op::read("providers.codex_status", "Show Codex copies on this Mac").ui_only(),
        move |c: Ctx, _: Empty| {
            let d = reader.clone();
            async move {
                local(&c)?;
                let b = d.backend(ID)?;
                b.codex().and_then(|x| x.copies.as_ref()).map(|m| status(&d, &c, m)).transpose()
            }
        },
    );
    s.ops.add(
        Op::new(Effect::Admin, "providers.codex_program", "Manage Codex copies on this Mac")
            .ui_only()
            .timeout(1100),
        move |c: Ctx, i: CodexAction| {
            let desk = desk.clone();
            async move { run(desk, c, i).await }
        },
    );
}

// A large package must not delay provider health checks or sign-in recovery.
pub(super) async fn watch(desk: Desk, k: Kernel) {
    let stopping = k.stopping();
    loop {
        if let Err(error) = check_due(&desk, &k).await {
            tracing::debug!(?error, "could not check the Codex release");
        }
        tokio::select! {
            _ = stopping.cancelled() => return,
            _ = tokio::time::sleep(std::time::Duration::from_secs(60)) => {}
        }
    }
}

async fn check_due(desk: &Desk, k: &Kernel) -> Result<()> {
    if let Ok(b) = desk.backend(ID)
        && let Some(manager) = b.codex().and_then(|x| x.copies.as_ref())
    {
        manager
            .check_due(k.clock(), &k.stopping(), || Ok(!in_use(desk) && k.db().read(pending)?.is_none()))
            .await?;
    }
    Ok(())
}

fn release(tx: &Tx) -> Result<()> {
    tx.execute("DELETE FROM settings WHERE key=?", [REQUEST])?;
    tx.wake_jobs(PROGRAM_READY)?;
    store::told(tx, ID)
}

fn available(db: &Connection) -> Result<()> {
    if pending(db)?.is_some() {
        return Err(stale());
    }
    Ok(())
}

async fn run(desk: Desk, c: Ctx, i: CodexAction) -> Result<CodexProgram> {
    local(&c)?;
    let b = desk.backend(ID)?;
    let manager = b.codex().and_then(|x| x.copies.as_ref()).ok_or_else(denied)?;
    let (revision, sha, connection, review) = match i {
        CodexAction::CancelSwitch { id, revision, switch_review, reviewed_connection } => {
            c.write(|tx| {
                let r = pending(tx)?.filter(|r| r.id == id).ok_or_else(stale)?;
                if manager.status(tx.now)?.revision != revision {
                    return Err(stale());
                }
                reviewed(&desk, &c, tx, &revision, &switch_review, reviewed_connection.as_deref())?;
                if !r.stalled(tx)? {
                    tx.cancel_job(&id, "owner cancelled switch")?;
                }
                release(tx)
            })?;
            return status(&desk, &c, manager);
        }
        CodexAction::Use { revision, sha256, reviewed_connection, switch_review } => {
            (revision, Some(sha256), reviewed_connection, switch_review)
        }
        CodexAction::UseSystem { revision, reviewed_connection, switch_review } => {
            (revision, None, reviewed_connection, switch_review)
        }
        other => {
            if matches!(other, CodexAction::Remove { .. } | CodexAction::Download { .. }) {
                c.read(available)?;
            }
            manager.apply(c.k.clock(), other).await?;
            return status(&desk, &c, manager);
        }
    };
    if let Some(accounts_seen) = review {
        manager.reserve(&revision, sha.as_deref(), || {
            c.write(|tx| {
                available(tx)?;
                let accounts = reviewed(&desk, &c, tx, &revision, &accounts_seen, connection.as_deref())?;
                let mut job = NewJob::new("", JOB, json!({})).priority(10);
                job.workspace_id = None;
                let request = Request {
                    id: tx.enqueue(job)?,
                    revision: revision.clone(),
                    sha256: sha.clone(),
                    accounts,
                    was_default: codex_accounts(tx)?.any(|p| p.default),
                };
                base::set_setting(tx, REQUEST, &serde_json::to_value(request)?)?;
                store::told(tx, ID)
            })
        })?;
    } else {
        switch(&desk, &c.k, &revision, sha, None, |db| {
            available(db)?;
            desk.reviewed_connection(db, ID, connection.as_deref(), &c)
        })
        .await?;
    }
    status(&desk, &c, manager)
}

async fn switch(
    desk: &Desk,
    k: &Kernel,
    revision: &str,
    sha: Option<String>,
    receipt: Option<&str>,
    authorize: impl Fn(&Connection) -> Result<()>,
) -> Result<()> {
    let b = desk.backend(ID)?;
    let codex = b.codex().ok_or_else(denied)?;
    let manager = codex.copies.as_ref().ok_or_else(denied)?;
    let entries = desk.hub.all();
    let mut idle = vec![];
    for (id, entry) in &entries {
        if id != ID
            && let Some(other) = entry.backend.as_ref().and_then(|b| b.codex())
        {
            idle.push(other.pause_for_switch()?);
        }
    }
    let applied = if let Some(id) = receipt {
        let saved = manager.status(k.now())?;
        saved.revision == id && saved.selected == sha
    } else {
        false
    };
    if !applied {
        manager
            .switch(codex, revision, sha, receipt, |save| {
                k.db().write(|tx| {
                    authorize(tx)?;
                    if desk.hub.all().iter().any(|(id, e)| {
                        e.backend.as_ref().is_some_and(|b| b.codex().is_some())
                            && (e.in_use() || !entries.iter().any(|(saved, _)| saved == id))
                    }) {
                        return Err(busy());
                    }
                    save()
                })
            })
            .await?;
    }
    for retire in idle {
        retire();
    }
    // Only refresh installation metadata. Starting a paid test or signing
    // in is never part of a program change.
    for (id, entry) in &entries {
        if entry.backend.as_ref().is_some_and(|b| b.codex().is_some()) {
            desk.look(k, id, Look::Glance).await?;
        }
    }
    Ok(())
}

struct Switch(Desk);
#[async_trait::async_trait]
impl JobHandler for Switch {
    async fn run(&self, job: JobCtx) -> Result<Outcome> {
        let Some(r) = job.read(pending)?.filter(|r| r.id == job.job.id) else { return Outcome::done() };
        let result =
            switch(&self.0, &job.k, &r.revision, r.sha256.clone(), Some(&r.id), |db| r.current(db)).await;
        if let Err(e) = &result
            && e.data.as_ref().is_some_and(|v| v["need"] == "codex_idle")
        {
            return Ok(Outcome::Wait { key: "codex:idle".into(), until: Some(job.k.now() + SECOND) });
        }
        job.k.db().write(|tx| {
            if pending(tx)?.is_none_or(|v| v.id != r.id) || r.stalled(tx)? {
                return Outcome::done();
            }
            if result.is_err() || accounts(tx)? != r.accounts {
                // Keep the queue closed. A generic retry must not resurrect an
                // obsolete choice or silently continue on the previous copy.
                tx.cancel_job(&r.id, "program review required")?;
                store::told(tx, ID)?;
            } else {
                release(tx)?;
            }
            Outcome::done()
        })
    }
}
