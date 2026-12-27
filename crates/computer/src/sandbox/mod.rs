//! Workspace-owned disposable Linux containers. A timed-out start is reconciled by
//! deletion, never by starting the same request again.

mod lifecycle;
mod runtime;
#[cfg(test)]
mod tests;

use chausar_kernel::shown::Shown;
use chausar_kernel::{Actor, Code, Ctx, Effect, Error, Facts, Kernel, MINUTE, Ms, Op, Result, Setup, Tx};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

use self::runtime::{Config, Local, Runtime, container_name};

const MAX_ACTIVE: u32 = 2;
const MAX_MINUTES: u32 = 120;

chausar_kernel::machine! {
    /// The lifecycle of a disposable Linux development sandbox.
    Sandbox: "computer_sandbox" on "computer_sandboxes";
    states State {
        Queued = "queued" ("Waiting for a worker."),
        Starting = "starting" ("Podman is starting the sandbox."),
        Active = "active" ("The sandbox started."),
        Closing = "closing" ("Waiting for Podman to remove the sandbox."),
        Closed = "closed" final ("The sandbox has been removed."),
    }
    events Event {
        Begin = "begin", Ready = "ready", Cancel = "cancel", Close = "close", Removed = "removed",
    }
    Queued: Begin => Starting, Cancel => Closed;
    Starting: Ready => Active, Close => Closing;
    Active: Close => Closing;
    Closing: Removed => Closed;
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Create {
    #[serde(default = "default_minutes")]
    ttl_minutes: u32,
}

fn default_minutes() -> u32 {
    30
}

impl Create {
    fn check(&self) -> Result<()> {
        if (1..=MAX_MINUTES).contains(&self.ttl_minutes) {
            Ok(())
        } else {
            Err(Error::invalid("Choose a sandbox lifetime between 1 and 120 minutes."))
        }
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ById {
    id: String,
}

#[derive(Serialize, JsonSchema)]
struct Record {
    id: String,
    workspace_id: String,
    state: State,
    image: String,
    container_name: String,
    created_at: Ms,
    updated_at: Ms,
    expires_at: Ms,
    start_error: Option<Error>,
    cleanup_error: Option<Error>,
}

struct Row {
    record: Record,
    store: String,
    cleanup_after: Option<Ms>,
}

#[derive(Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum RuntimeState {
    Running,
    Stopped,
    Missing,
    Unavailable,
}

#[derive(Serialize, JsonSchema)]
struct Inspection {
    sandbox: Record,
    runtime_state: Option<RuntimeState>,
    runtime_error: Option<Error>,
}

fn row(r: &rusqlite::Row) -> rusqlite::Result<Row> {
    let id: String = r.get("id")?;
    let error = |column| -> rusqlite::Result<Option<Error>> {
        r.get::<_, Option<String>>(column)?
            .map(|s| {
                let mut error: Error = serde_json::from_str(&s).map_err(|e| {
                    rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(e))
                })?;
                error.detail = None;
                Ok(error)
            })
            .transpose()
    };
    Ok(Row {
        record: Record {
            container_name: container_name(&id),
            id,
            workspace_id: r.get("workspace_id")?,
            state: chausar_kernel::enum_col(r, "state")?,
            image: r.get("image")?,
            created_at: r.get("created_at")?,
            updated_at: r.get("updated_at")?,
            expires_at: r.get("expires_at")?,
            start_error: error("start_error")?,
            cleanup_error: error("cleanup_error")?,
        },
        store: r.get("runtime_store")?,
        cleanup_after: r.get("cleanup_after")?,
    })
}

fn lookup(db: &Connection, ws: &str, id: &str) -> Result<Option<Row>> {
    Ok(db
        .query_row("SELECT * FROM computer_sandboxes WHERE workspace_id=? AND id=?", params![ws, id], row)
        .optional()?)
}

fn get(db: &Connection, ws: &str, id: &str) -> Result<Row> {
    lookup(db, ws, id)?.ok_or_else(|| Error::not_found("development sandbox", id))
}

fn by_approval(db: &Connection, ws: &str, approval: Option<&str>) -> Result<Option<Row>> {
    let Some(approval) = approval else { return Ok(None) };
    Ok(db
        .query_row(
            "SELECT * FROM computer_sandboxes WHERE workspace_id=? AND approval_id=?",
            params![ws, approval],
            row,
        )
        .optional()?)
}

fn workspace_ready(db: &Connection, ws: &str) -> Result<bool> {
    let exists: bool =
        db.query_row("SELECT EXISTS(SELECT 1 FROM workspaces WHERE id=?)", [ws], |r| r.get(0))?;
    Ok(exists && !chausar_kernel::hold::is_held(db, ws)?)
}

fn allowance(db: &Connection, ws: &str) -> Result<()> {
    if !workspace_ready(db, ws)? {
        return Err(Error::new(
            Code::NotAllowedNow,
            "This workspace cannot start a development sandbox now.",
        ));
    }
    let active: u32 = db.query_row(
        "SELECT COUNT(*) FROM computer_sandboxes WHERE workspace_id=? AND state!='closed'",
        [ws],
        |r| r.get(0),
    )?;
    if active >= MAX_ACTIVE {
        return Err(Error::new(
            Code::BudgetExceeded,
            "This workspace already has two development sandboxes.",
        )
        .recovery("Close a sandbox and wait for Podman to remove it before trying again."));
    }
    Ok(())
}

fn runtime(k: &Kernel) -> Result<Arc<Runtime>> {
    k.ext::<Runtime>().ok_or_else(runtime::missing)
}

fn store_changed() -> Error {
    Error::unavailable("The sandbox's original Podman storage is unavailable.")
        .recovery("Restore access to the same Podman storage on the Linux engine host.")
}

async fn same_store(c: &Ctx, row: &Row, starting: bool) -> Result<Arc<Runtime>> {
    let runtime = runtime(&c.k)?;
    if runtime.store(c.k.home().root(), starting).await? != row.store {
        return Err(store_changed());
    }
    Ok(runtime)
}

async fn create(c: Ctx, input: Create) -> Result<Record> {
    if !matches!(c.actor, Actor::Owner)
        && !(matches!(c.actor, Actor::Agent { .. } | Actor::Workflow { .. }) && c.approval().is_some())
    {
        return Err(Error::new(Code::Denied, "Starting a development sandbox needs the owner's approval."));
    }
    input.check()?;
    let ws = c.workspace()?;
    let approval = c.approval();
    if let Some(existing) = c.read(|db| by_approval(db, ws, approval))? {
        return Ok(existing.record);
    }
    let runtime = runtime(&c.k)?;
    let image = runtime.config.image.as_deref().ok_or_else(runtime::missing)?;
    let store = runtime.store(c.k.home().root(), true).await?;
    let id = chausar_kernel::new_id("sandbox");
    c.write(|tx| {
        if let Some(existing) = by_approval(tx, ws, approval)? {
            return Ok(existing.record);
        }
        allowance(tx, ws)?;
        tx.execute(
            "INSERT INTO computer_sandboxes(id,workspace_id,state,approval_id,image,runtime_store,expires_at,created_at,updated_at)
             VALUES(?,?,'queued',?,?,?,?,?,?)",
            params![id, ws, approval, image, store, tx.now + i64::from(input.ttl_minutes) * MINUTE, tx.now, tx.now],
        )?;
        lifecycle::schedule(tx, ws, &id)?;
        Ok(get(tx, ws, &id)?.record)
    })
}

async fn inspect(c: Ctx, input: ById) -> Result<Inspection> {
    let item = c.read(|db| get(db, c.workspace()?, &input.id))?;
    let observation = match item.record.state {
        State::Starting | State::Active | State::Closing => {
            async {
                let runtime = same_store(&c, &item, false).await?;
                runtime.inspect(c.k.home().root(), &item.record.id).await
            }
            .await
        }
        _ => return Ok(Inspection { sandbox: item.record, runtime_state: None, runtime_error: None }),
    };
    let (state, error) = match observation {
        Ok(Some(container)) if container.running() => (RuntimeState::Running, None),
        Ok(Some(_)) => (RuntimeState::Stopped, None),
        Ok(None) => (RuntimeState::Missing, None),
        Err(mut error) => {
            error.detail = None;
            (RuntimeState::Unavailable, Some(error))
        }
    };
    Ok(Inspection { sandbox: item.record, runtime_state: Some(state), runtime_error: error })
}

fn close(tx: &Tx, ws: &str, id: &str) -> Result<Record> {
    let item = get(tx, ws, id)?.record;
    match item.state {
        State::Closed => return Ok(item),
        State::Queued => {
            tx.advance::<Sandbox>(id, Event::Cancel, Some("owner cancelled before start"))?;
            return Ok(get(tx, ws, id)?.record);
        }
        State::Closing => {}
        _ => {
            tx.advance::<Sandbox>(id, Event::Close, Some("owner requested close"))?;
        }
    }
    lifecycle::schedule(tx, ws, id)?;
    Ok(get(tx, ws, id)?.record)
}

pub(super) fn start(k: &Kernel) -> Result<()> {
    // Recover cancelled work and any interrupted provisioning on the original engine.
    k.db().write(|tx| {
        let open = tx
            .prepare("SELECT workspace_id,id FROM computer_sandboxes WHERE state!='closed'")?
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for (ws, id) in open {
            lifecycle::schedule(tx, &ws, &id)?;
        }
        Ok(())
    })
}

pub(super) fn register(s: &mut Setup) {
    if let Some(config) = Config::local() {
        s.provide(Arc::new(Runtime { config, runner: Box::new(Local) }));
    }
    s.machine::<Sandbox>();
    s.job(lifecycle::JOB, lifecycle::Worker);
    s.ops.add(
        Op::new(Effect::Act, "computer.sandbox_create", "Start a development sandbox")
            .owners_yes("Starting a Linux development sandbox requires the owner's approval each time.")
            .fixed_approval()
            .ready(|c, v| async move {
                let input: Create = chausar_kernel::op::parse(v)?;
                input.check()?;
                runtime(&c.k)?.config.image.as_ref().ok_or_else(runtime::missing)?;
                c.read(|db| allowance(db, c.workspace()?))
            })
            .facts_in(|c, _| async move {
                Facts { content: runtime(&c.k).ok().map(|r| r.config.approval_content()), ..Facts::default() }
            })
            .shows_or(|c, v| async move {
                let input: Create = chausar_kernel::op::parse(v)?;
                let runtime = runtime(&c.k)?;
                let image = runtime.config.image.as_ref().ok_or_else(runtime::missing)?;
                Ok(vec![
                    Shown::new("Local Linux image", image),
                    Shown::new("Maximum lifetime", format!("{} minutes from reservation", input.ttl_minutes)),
                    Shown::new("Resources", "One container with 1 CPU, 512 MiB of memory, 128 processes and 256 MiB of workspace storage."),
                    Shown::new("Access", "Network access is disabled. No host folders or credentials are shared."),
                ])
            }),
        create,
    );
    s.ops.add(
        Op::read("computer.sandbox_list", "List development sandboxes").ui_only(),
        |c: Ctx, _: crate::ops::Empty| async move {
            let ws = c.workspace()?;
            c.read(|db| {
                let mut query = db.prepare(
                    "SELECT * FROM computer_sandboxes WHERE workspace_id=? ORDER BY state='closed',created_at DESC,id DESC LIMIT 50",
                )?;
                Ok(query.query_map([ws], row)?.map(|row| row.map(|item| item.record))
                    .collect::<rusqlite::Result<Vec<_>>>()?)
            })
        },
    );
    s.ops.add(Op::read("computer.sandbox_inspect", "Inspect a development sandbox").ui_only(), inspect);
    s.ops.add(
        Op::new(Effect::Delete, "computer.sandbox_close", "Close a development sandbox")
            .ui_only()
            .idempotent()
            .input_says("Closing a sandbox removes its temporary files."),
        |c: Ctx, input: ById| async move {
            let ws = c.workspace()?;
            c.write(|tx| close(tx, ws, &input.id))
        },
    );
}
