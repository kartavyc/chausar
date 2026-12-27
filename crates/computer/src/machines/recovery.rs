//! Owner-reviewed repair and last-saved disk restore for one durable computer.

use super::lifecycle::{fence, has_active_members, store_status, workspace_active};
use super::operations::{ById, check_workspace, owner};
use super::{
    Backend, Event, Machine, Phase, Record, RecoveryAction, RecoveryCondition, RecoveryStatus, Request,
    Response, Snapshot, State, Status, Target, get, request_stop, same_backend, schedule, unavailable,
};
use chausar_kernel::{Code, Ctx, Dispatch, Effect, Error, JobCtx, MINUTE, Ms, Op, Result, Setup, new_id};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

const REVIEW_FOR: Ms = 5 * MINUTE;

#[derive(Serialize, JsonSchema)]
#[schemars(rename = "ComputerRecoveryPreview")]
struct Preview {
    review_id: String,
    can_repair: bool,
    disk_present: bool,
    restore_supported: bool,
    snapshot_saved_at: Option<Ms>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Recover {
    id: String,
    review_id: String,
    action: RecoveryAction,
}

#[derive(PartialEq, Eq, Serialize, Deserialize)]
struct Binding {
    target: Target,
    backend: String,
    generation: u64,
    state: State,
    members: Vec<(String, String)>,
}

fn members(db: &Connection, item: &Record) -> Result<Vec<(String, String)>> {
    Ok(db
        .prepare(
            "SELECT a.agent_id,bot.state FROM computer_machine_assignments a JOIN agents bot
             ON bot.id=a.agent_id AND bot.workspace_id=a.workspace_id
             WHERE a.workspace_id=? AND a.machine_id=? ORDER BY a.agent_id",
        )?
        .query_map(params![item.workspace_id, item.id], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?)
}

fn binding(db: &Connection, item: &Record) -> Result<Binding> {
    check_workspace(db, &item.workspace_id)?;
    if item.recovery_pending {
        return Err(pending());
    }
    Ok(Binding {
        target: item.target(),
        backend: item.backend_id.clone(),
        generation: item.generation,
        state: item.state,
        members: members(db, item)?,
    })
}

#[derive(Serialize, Deserialize)]
struct Options {
    repair: bool,
    restore_supported: bool,
    provider_generation: u64,
    phase: Phase,
    disk_revision: Option<String>,
    snapshot: Option<Snapshot>,
}

impl Options {
    fn from_status(probe: RecoveryStatus) -> Self {
        Self {
            repair: probe.repair_supported && probe.disk_revision.is_some(),
            restore_supported: probe.restore_supported,
            provider_generation: probe.status.generation,
            phase: probe.status.phase,
            disk_revision: probe.disk_revision,
            snapshot: probe.latest_snapshot,
        }
    }

    fn condition(&self, action: RecoveryAction) -> Result<RecoveryCondition> {
        let snapshot =
            match action {
                RecoveryAction::Repair if self.repair => None,
                RecoveryAction::Repair => {
                    return Err(Error::new(
                        Code::NotAllowedNow,
                        "This computer’s original disk cannot be repaired.",
                    ));
                }
                RecoveryAction::Restore if !self.restore_supported => return Err(unsupported()),
                RecoveryAction::Restore if self.phase != Phase::Missing => {
                    return Err(Error::conflict(
                        "A disk still exists for this computer. Restoring it would overwrite files.",
                    ));
                }
                RecoveryAction::Restore => Some(self.snapshot.clone().ok_or_else(|| {
                    Error::new(Code::NotFound, "There is no saved disk for this computer.")
                })?),
            };
        Ok(RecoveryCondition {
            generation: self.provider_generation,
            phase: self.phase,
            disk_revision: self.disk_revision.clone(),
            snapshot,
        })
    }
}

#[derive(Serialize, Deserialize)]
struct Review {
    binding: Binding,
    options: Options,
}

#[derive(Serialize, Deserialize)]
struct Work {
    recovery_id: String,
    review_expires_at: Ms,
    action: RecoveryAction,
    condition: RecoveryCondition,
    members: Vec<(String, String)>,
}

fn unsupported() -> Error {
    Error::unavailable("This remote computer provider does not support recovery.")
}

fn changed() -> Error {
    Error::conflict("The computer or its saved disk changed since the review.")
        .recovery("Check recovery again before continuing.")
}

pub(super) fn pending() -> Error {
    Error::new(Code::NotAllowedNow, "Recovery is already in progress for this computer.")
        .recovery("Wait for recovery to finish or stop this computer.")
}

async fn inspect(backend: &Backend, target: &Target) -> Result<RecoveryStatus> {
    if !backend.supports_recovery() {
        return Err(unsupported());
    }
    match backend.call(Request::InspectRecovery { target: target.clone() }).await? {
        Response::Recovery { recovery } => recovery.checked(target),
        Response::Unsupported => Err(unsupported()),
        _ => Err(unavailable()),
    }
}

async fn options(backend: &Backend, item: &Record) -> Result<Options> {
    let probe = inspect(backend, &item.target()).await?;
    if probe.status.generation > item.generation {
        return Err(changed());
    }
    if !probe.repair_supported && !probe.restore_supported {
        return Err(unsupported());
    }
    Ok(Options::from_status(probe))
}

async fn preview(c: Ctx, input: ById) -> Result<Preview> {
    owner(&c)?;
    let ws = c.workspace()?;
    let item = c.read(|db| get(db, ws, &input.id))?;
    let backend = same_backend(&c.k, &item)?;
    let _guard = backend.gate.lock().await;
    let (item, before) = c.read(|db| {
        let item = get(db, ws, &input.id)?;
        let before = binding(db, &item)?;
        Ok((item, before))
    })?;
    let options = options(&backend, &item).await?;
    c.write(|tx| {
        let item = get(tx, ws, &input.id)?;
        if binding(tx, &item)? != before {
            return Err(changed());
        }
        let review_id = new_id("rcr");
        let answer = Preview {
            review_id: review_id.clone(),
            can_repair: options.repair && has_active_members(tx, &item)?,
            disk_present: options.disk_revision.is_some(),
            restore_supported: options.restore_supported,
            snapshot_saved_at: options.snapshot.as_ref().map(|snapshot| snapshot.saved_at),
        };
        let details = serde_json::to_string(&Review { binding: before, options })?;
        tx.execute(
            "INSERT INTO computer_machine_recovery_reviews(machine_id,review_id,expires_at,details)
             VALUES(?,?,?,?) ON CONFLICT(machine_id) DO UPDATE
             SET review_id=excluded.review_id,expires_at=excluded.expires_at,details=excluded.details",
            params![item.id, review_id, tx.now + REVIEW_FOR, details],
        )?;
        Ok(answer)
    })
}

async fn recover(c: Ctx, input: Recover) -> Result<Record> {
    owner(&c)?;
    let ws = c.workspace()?;
    let item = c.read(|db| get(db, ws, &input.id))?;
    let backend = same_backend(&c.k, &item)?;
    let _guard = backend.gate.lock().await;
    let (item, review, review_expires_at) = c.read(|db| {
        let item = get(db, ws, &input.id)?;
        let (details, expires_at): (String, Ms) = db
            .query_row(
                "SELECT details,expires_at FROM computer_machine_recovery_reviews
                 WHERE machine_id=? AND review_id=? AND expires_at>?",
                params![item.id, input.review_id, c.k.now()],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?
            .ok_or_else(changed)?;
        let review: Review = serde_json::from_str(&details)?;
        if binding(db, &item)? != review.binding {
            return Err(changed());
        }
        Ok((item, review, expires_at))
    })?;
    let condition = review.options.condition(input.action)?;
    if options(&backend, &item).await?.condition(input.action).ok().as_ref() != Some(&condition) {
        return Err(changed());
    }
    c.write(|tx| {
        let item = get(tx, ws, &input.id)?;
        if binding(tx, &item)? != review.binding || review_expires_at <= tx.now {
            return Err(changed());
        }
        let event = match input.action {
            RecoveryAction::Repair if !has_active_members(tx, &item)? => {
                return Err(Error::new(
                    Code::NotAllowedNow,
                    "Assign an agent before repairing this remote computer.",
                ));
            }
            RecoveryAction::Repair => Event::Repair,
            RecoveryAction::Restore => Event::Restore,
        };
        let work = serde_json::to_string(&Work {
            recovery_id: input.review_id.clone(),
            review_expires_at,
            action: input.action,
            condition,
            members: review.binding.members,
        })?;
        fence(tx, &item, event)?;
        tx.execute("UPDATE computer_machines SET recovery_work=? WHERE id=?", params![work, item.id])?;
        tx.execute(
            "DELETE FROM computer_machine_recovery_reviews WHERE machine_id=? AND review_id=?",
            params![item.id, input.review_id],
        )?;
        schedule(tx, ws, &item.id)?;
        get(tx, ws, &item.id)
    })
}

fn applied(item: &Record, work: &Work, probe: &RecoveryStatus) -> bool {
    probe.status.generation == item.generation
        && probe.applied_recovery_id.as_deref() == Some(work.recovery_id.as_str())
        && match work.action {
            RecoveryAction::Repair => {
                probe.status.phase == Phase::Running && probe.disk_revision == work.condition.disk_revision
            }
            RecoveryAction::Restore => probe.status.phase == Phase::Stopped,
        }
}

pub(super) async fn reconcile(job: &JobCtx, backend: &Backend, item: &Record) -> Result<()> {
    let work: Work = serde_json::from_str(
        item.recovery_work.as_deref().ok_or_else(|| Error::internal("missing computer recovery work"))?,
    )?;
    let target = item.target();
    let probe = inspect(backend, &target).await?;
    let status = if applied(item, &work, &probe) {
        probe.status
    } else {
        if Options::from_status(probe).condition(work.action).ok().as_ref() != Some(&work.condition) {
            return Err(changed());
        }
        dispatch(job, backend, item, &work).await?
    };
    finish(job, backend, item, &work, &status)
}

async fn dispatch(job: &JobCtx, backend: &Backend, item: &Record, work: &Work) -> Result<Status> {
    let target = item.target();
    let generation = item.generation;
    let key = receipt_key(work);
    let receipt = job
        .external(
            super::lifecycle::JOB,
            &key,
            "Recover a remote computer",
            json!({"id":item.id,"workspace_id":item.workspace_id,"action":work.action}),
            || async {
                let ready = job.read(|db| {
                    let current = get(db, &item.workspace_id, &item.id)?;
                    Ok(current.generation == generation
                        && current.state == item.state
                        && current.recovery_pending
                        && work.review_expires_at > job.k.now()
                        && workspace_active(db, &item.workspace_id)?
                        && members(db, &current)? == work.members
                        && (work.action == RecoveryAction::Restore || has_active_members(db, &current)?))
                });
                if !matches!(ready, Ok(true)) {
                    return Dispatch::Rejected(changed());
                }
                let request = Request::Recover {
                    target: target.clone(),
                    generation,
                    recovery_id: work.recovery_id.clone(),
                    condition: work.condition.clone(),
                    action: work.action,
                };
                match backend.call(request).await {
                    Ok(Response::Recovery { recovery }) => match recovery.checked(&target) {
                        Ok(probe) if applied(item, work, &probe) => Dispatch::Confirmed(json!(probe.status)),
                        _ => Dispatch::Unknown(unavailable().message),
                    },
                    Ok(Response::Unsupported) => Dispatch::Rejected(unsupported()),
                    Ok(Response::RecoveryConflict) => Dispatch::Rejected(changed()),
                    _ => Dispatch::Unknown(unavailable().message),
                }
            },
        )
        .await
        .map_err(|error| {
            if error.code == Code::Uncertain {
                Error::new(Code::Uncertain, "The provider has not confirmed recovery yet.")
            } else {
                error
            }
        })?;
    serde_json::from_value::<Status>(receipt.response.ok_or_else(unavailable)?)?.checked(&target)
}

fn receipt_key(work: &Work) -> String {
    format!("verified:computer-recovery:{}", work.recovery_id)
}

fn finish(job: &JobCtx, backend: &Backend, item: &Record, work: &Work, status: &Status) -> Result<()> {
    job.write(|tx| {
        let uncertain: Option<String> = tx
            .query_row(
                "SELECT id FROM receipts WHERE workspace_id IS ? AND key=? AND state='uncertain'",
                params![job.workspace_opt(), receipt_key(work)],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(id) = uncertain {
            chausar_kernel::external::settle(tx, &id, true, None)?;
        }
        let current = get(tx, &item.workspace_id, &item.id)?;
        if current.generation != item.generation || current.state != item.state || !current.recovery_pending {
            return Ok(());
        }
        tx.execute(
            "UPDATE computer_machines SET recovery_work=NULL,last_used_at=NULL,
             disk_used_bytes=?,disk_free_bytes=?,metering=? WHERE id=?",
            params![
                status.disk_used_bytes,
                status.disk_free_bytes,
                chausar_kernel::enum_str(&backend.metering())?,
                item.id,
            ],
        )?;
        store_status(tx, item, status)?;
        match work.action {
            RecoveryAction::Repair if has_active_members(tx, &current)? => {
                tx.advance::<Machine>(&item.id, Event::Ready, None)?;
                tx.execute(
                    "UPDATE computer_machines SET running_since=? WHERE id=?",
                    params![tx.now, item.id],
                )?;
            }
            RecoveryAction::Repair => request_stop(tx, &current)?,
            RecoveryAction::Restore => {
                tx.advance::<Machine>(&item.id, Event::Stopped, None)?;
            }
        }
        Ok(())
    })
}

pub(super) fn register(setup: &mut Setup) {
    setup.ops.add(
        Op::new(Effect::Fetch, "computer.machine_recovery_preview", "Check recovery for a remote computer")
            .ui_only()
            .owner_only(),
        preview,
    );
    setup.ops.add(
        Op::new(Effect::Spend, "computer.machine_recover", "Recover one remote computer")
            .ui_only()
            .owner_only()
            .input_says("Repair restarts the existing disk and can use paid compute. Restore uses the reviewed saved disk only when the original is missing."),
        recover,
    );
}
