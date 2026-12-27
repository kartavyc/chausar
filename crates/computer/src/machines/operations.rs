use super::lifecycle::{has_active_members, request_start, workspace_active};
use super::provider::component;
use super::{Backend, Record, Scope, State, backend, get, request_stop, row, same_backend, schedule};
use chausar_kernel::{Actor, Code, Ctx, Effect, Error, NewEvent, Op, Result, Setup, Tx, new_id};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

const START_COST: &str = "Starting a remote computer can use paid compute.";

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Assign {
    agent_id: String,
    scope: Option<Scope>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct ById {
    pub(super) id: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ForAgent {
    agent_id: Option<String>,
}

#[derive(Serialize, JsonSchema)]
struct Assignment {
    agent_id: String,
    machine_id: String,
}

#[derive(Serialize, JsonSchema)]
struct Inventory {
    configured: bool,
    machines: Vec<Record>,
    assignments: Vec<Assignment>,
}

pub(super) fn check_workspace(db: &Connection, ws: &str) -> Result<()> {
    if workspace_active(db, ws)? {
        Ok(())
    } else {
        Err(Error::new(Code::NotAllowedNow, "This workspace cannot use remote computers now."))
    }
}

pub(super) fn check_agent(db: &Connection, ws: &str, agent: &str, active_only: bool) -> Result<()> {
    if component(agent)
        && db.query_row(
            "SELECT EXISTS(SELECT 1 FROM agents WHERE workspace_id=? AND id=? AND
            CASE WHEN ? THEN state='active' ELSE state<>'archived' END)",
            params![ws, agent, active_only],
            |r| r.get(0),
        )?
    {
        Ok(())
    } else {
        Err(Error::not_found("agent", agent))
    }
}

pub(super) fn agent<'a>(c: &'a Ctx, requested: Option<&'a str>) -> Result<&'a str> {
    match &c.actor {
        Actor::Agent { agent_id, .. } if requested.is_none_or(|id| id == agent_id) => Ok(agent_id),
        Actor::Owner => requested.ok_or_else(|| Error::invalid("Choose an agent.")),
        _ => Err(Error::new(Code::Denied, "Only the assigned agent or the owner can use this computer.")),
    }
}

pub(super) fn assigned(db: &Connection, ws: &str, agent: &str) -> Result<Option<Record>> {
    Ok(db
        .query_row(
            "SELECT m.* FROM computer_machine_assignments a JOIN computer_machines m
         ON a.workspace_id=m.workspace_id AND a.machine_id=m.id
         WHERE a.workspace_id=? AND a.agent_id=? AND (m.scope='shared' OR m.agent_id=a.agent_id)",
            params![ws, agent],
            row,
        )
        .optional()?)
}

pub(super) fn owner(c: &Ctx) -> Result<()> {
    if matches!(c.actor, Actor::Owner) {
        Ok(())
    } else {
        Err(Error::new(Code::Denied, "Only the owner can manage remote computers."))
    }
}

async fn inventory(c: Ctx, _: crate::ops::Empty) -> Result<Inventory> {
    owner(&c)?;
    let ws = c.workspace()?;
    let configured = backend(&c.k).is_ok();
    c.read(|db| {
        let machines = db.prepare("SELECT * FROM computer_machines WHERE workspace_id=? ORDER BY scope,created_at,id")?
            .query_map([ws], row)?
            .collect::<rusqlite::Result<_>>()?;
        let assignments = db.prepare(
            "SELECT agent_id,machine_id FROM computer_machine_assignments WHERE workspace_id=? ORDER BY agent_id",
        )?.query_map([ws], |r| Ok(Assignment { agent_id: r.get(0)?, machine_id: r.get(1)? }))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(Inventory { configured, machines, assignments })
    })
}

fn reserve(tx: &Tx, ws: &str, agent: &str, scope: Scope, backend: &Backend) -> Result<Record> {
    let owner = (scope == Scope::Private).then_some(agent);
    let scope = chausar_kernel::enum_str(&scope)?;
    if let Some(existing) = tx
        .query_row(
            "SELECT * FROM computer_machines WHERE workspace_id=? AND scope=? AND agent_id IS ?",
            params![ws, scope, owner],
            row,
        )
        .optional()?
    {
        return Ok(existing);
    }
    let id = new_id("rcm");
    tx.execute(
        "INSERT INTO computer_machines(id,workspace_id,scope,agent_id,backend_id,state,created_at,updated_at,metering)
         VALUES(?,?,?,?,?,'stopped',?,?,?)",
        params![id, ws, scope, owner, backend.identity(), tx.now, tx.now, chausar_kernel::enum_str(&backend.metering())?],
    )?;
    get(tx, ws, &id)
}

async fn assign(c: Ctx, input: Assign) -> Result<Option<Record>> {
    owner(&c)?;
    let ws = c.workspace()?;
    let configured = backend(&c.k).ok();
    let _guard = match &configured {
        Some(driver) => Some(driver.gate.lock().await),
        None => None,
    };
    c.write(|tx| {
        let previous = assigned(tx, ws, &input.agent_id)?;
        let next = match input.scope {
            Some(scope) => {
                check_workspace(tx, ws)?;
                check_agent(tx, ws, &input.agent_id, false)?;
                let driver = configured.as_deref().ok_or_else(super::unavailable)?;
                let item = reserve(tx, ws, &input.agent_id, scope, driver)?;
                same_backend(&c.k, &item)?;
                Some(item)
            }
            None => None,
        };
        if previous.as_ref().map(|m| &m.id) == next.as_ref().map(|m| &m.id) {
            return Ok(next);
        }
        tx.execute(
            "DELETE FROM computer_machine_recovery_reviews WHERE machine_id IN (?,?)",
            params![previous.as_ref().map(|item| &item.id), next.as_ref().map(|item| &item.id)],
        )?;
        tx.execute(
            "DELETE FROM computer_machine_assignments WHERE workspace_id=? AND agent_id=?",
            params![ws, input.agent_id],
        )?;
        if let Some(item) = next.as_ref() {
            tx.execute(
                "INSERT INTO computer_machine_assignments(workspace_id,agent_id,machine_id) VALUES(?,?,?)",
                params![ws, input.agent_id, item.id],
            )?;
            if item.state == State::Running {
                schedule(tx, ws, &item.id)?;
            }
        }
        if let Some(item) = previous {
            let empty = !tx
                .prepare_cached(
                    "SELECT 1 FROM computer_machine_assignments WHERE workspace_id=? AND machine_id=?",
                )?
                .exists(params![ws, item.id])?;
            if empty {
                request_stop(tx, &item)?;
            }
        }
        tx.emit(NewEvent {
            workspace_id: Some(ws.into()),
            topic: "computer_machines".into(),
            kind: "assignment".into(),
            entity_id: input.agent_id.clone(),
            data: json!({"agent_id":input.agent_id,"machine_id":next.as_ref().map(|m| &m.id)}),
        })?;
        Ok(next)
    })
}

async fn start(c: Ctx, input: ById) -> Result<Record> {
    owner(&c)?;
    let ws = c.workspace()?;
    let item = c.read(|db| get(db, ws, &input.id))?;
    let driver = same_backend(&c.k, &item)?;
    let _guard = driver.gate.lock().await;
    c.write(|tx| {
        check_workspace(tx, ws)?;
        let item = get(tx, ws, &input.id)?;
        if item.recovery_pending {
            return Err(super::recovery::pending());
        }
        if item.state == State::Stopping {
            return Err(Error::new(Code::NotAllowedNow, "Wait for the remote computer to finish stopping."));
        }
        if !has_active_members(tx, &item)? {
            return Err(Error::new(
                Code::NotAllowedNow,
                "Assign an agent before starting this remote computer.",
            ));
        }
        if item.state == State::Stopped {
            tx.execute(
                "UPDATE computer_machines SET metering=? WHERE id=?",
                params![chausar_kernel::enum_str(&driver.metering())?, item.id],
            )?;
        }
        request_start(tx, &item)?;
        get(tx, ws, &item.id)
    })
}

async fn stop(c: Ctx, input: ById) -> Result<Record> {
    owner(&c)?;
    let configured = backend(&c.k).ok();
    let _guard = match &configured {
        Some(driver) => Some(driver.gate.lock().await),
        None => None,
    };
    let ws = c.workspace()?;
    c.write(|tx| {
        let item = get(tx, ws, &input.id)?;
        request_stop(tx, &item)?;
        get(tx, ws, &item.id)
    })
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(Op::read("computer.machine_list", "List remote computers").ui_only().owner_only(), inventory);
    s.ops.add(
        Op::new(Effect::Admin, "computer.machine_assign", "Choose an agent’s remote computer")
            .ui_only()
            .owner_only()
            .idempotent(),
        assign,
    );
    s.ops.add(
        Op::new(Effect::Spend, "computer.machine_start", "Start a remote computer")
            .ui_only()
            .owner_only()
            .idempotent()
            .input_says(START_COST),
        start,
    );
    s.ops.add(
        Op::new(Effect::Send, "computer.machine_stop", "Stop a remote computer")
            .ui_only()
            .owner_only()
            .idempotent(),
        stop,
    );
    s.ops.add(
        Op::read("computer.machine_current", "See the assigned remote computer")
            .describe("See the computer assigned to you and whether its disk is available."),
        |c: Ctx, input: ForAgent| async move {
            let ws = c.workspace()?;
            let agent = agent(&c, input.agent_id.as_deref())?;
            c.read(|db| {
                check_workspace(db, ws)?;
                check_agent(db, ws, agent, matches!(c.actor, Actor::Agent { .. }))?;
                assigned(db, ws, agent)
            })
        },
    );
}
