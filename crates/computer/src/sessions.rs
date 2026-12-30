//! The host has one keyboard and display. A handover in any workspace wins
//! over work from every other workspace. Only an owner sees across them.
use crate::model::{ControlEvent, ControlMachine, ControlState};
use crate::ops::{Empty, Native, control_id, history};
use chausar_kernel::kernel::{ComputerOrigin, SharedWorkspace};
use chausar_kernel::{Actor, Code, Ctx, DONE, Error, Kernel, MINUTE, NewEvent, Op, Result, Setup, Tx};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::Serialize;
use serde_json::json;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Default)]
struct Starts(AtomicU64);

#[derive(Serialize, JsonSchema)]
struct ComputerUse {
    workspace_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    tray_agent: Option<String>,
    /// A native menu action can be bound to the session the owner saw.
    #[serde(default)]
    revision: i64,
    #[serde(default)]
    reading_window: bool,
    workspace: String,
    state: ControlState,
    app: Option<String>,
}
#[derive(Serialize, JsonSchema)]
struct ComputerSessions {
    active: Vec<ComputerUse>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tray_names: Option<bool>,
    handoff: crate::handoff::HandoffStatus,
    view_role: crate::view::ViewRole,
    view: Option<crate::view::WindowView>,
    view_starts: u64,
    last_view_end: Option<String>,
    window_problem: Option<String>,
    team_view_available: bool,
    live_view_available: bool,
    /// Changes even when a session ended between two menu bar updates.
    starts: u64,
}

pub(crate) fn shared(c: &Ctx, db: &Connection, ws: &str) -> Result<bool> {
    c.k.ext::<SharedWorkspace>().map_or(Ok(false), |f| (f.0)(db, ws, c.k.now()))
}

pub(crate) fn automatic(c: &Ctx, db: &Connection, ws: &str) -> Result<()> {
    if matches!(c.actor, Actor::Owner | Actor::System { .. }) {
        return Ok(());
    }
    crate::task::window::exclusive(c, db, ws)?;
    if matches!(c.actor, Actor::Person { .. })
        || shared(c, db, ws)?
        || !c.k.ext::<ComputerOrigin>().map_or(Ok(true), |f| (f.0)(db, ws, &c.actor))?
    {
        return Err(Error::new(
            Code::Denied,
            "Computer tasks need the owner’s own request in an unshared workspace.",
        )
        .recovery("Start a new task in a workspace with no other readers or unused invitations."));
    }
    Ok(())
}

pub(crate) fn check(c: &Ctx) -> Result<()> {
    let ws = c.workspace()?;
    c.read(|db| {
        automatic(c, db, ws)?;
        crate::task::selected(c, db, ws)?;
        if !matches!(c.actor, Actor::Owner | Actor::System { .. }) {
            available(c, db, ws)?;
        }
        Ok(())
    })
}

pub(crate) fn stopped() -> Error {
    Error::new(
        Code::NotAllowedNow,
        "Computer control is stopped. On the computer running Chausar, the owner can open Settings, then Computer control, and choose Allow again.",
    )
}

fn busy() -> Error {
    Error::new(
        Code::NotAllowedNow,
        "Another task is using the computer running Chausar. Wait for it to finish.",
    )
}

fn availability(db: &Connection, ws: &str, agent: Option<&str>, sharing: bool) -> Result<()> {
    let state = db
        .query_row(
            "SELECT state FROM computer_control WHERE (workspace_id=?1 AND state='stopped')
             OR state='person' OR (state='agent' AND (?3 OR workspace_id!=?1 OR
                 (agent_id IS NOT NULL AND ?2 IS NOT NULL AND agent_id!=?2)))
             ORDER BY CASE state WHEN 'stopped' THEN 0 WHEN 'person' THEN 1 ELSE 2 END LIMIT 1",
            params![ws, agent, sharing],
            |r| chausar_kernel::enum_col::<ControlState>(r, "state"),
        )
        .optional()?;
    match state {
        Some(ControlState::Stopped) => Err(stopped()),
        Some(ControlState::Person) => Err(Error::new(
            Code::NotAllowedNow,
            "The owner has control on the computer running Chausar. Wait until they hand it back.",
        )),
        Some(ControlState::Agent) => Err(busy()),
        _ => Ok(()),
    }
}

pub(crate) fn available(c: &Ctx, db: &Connection, ws: &str) -> Result<()> {
    availability(db, ws, c.actor.agent_id(), false)
}

pub(crate) fn available_for_sharing(db: &Connection, ws: &str) -> Result<()> {
    availability(db, ws, None, true)
}

pub(crate) fn allowed(db: &Connection, ws: &str, key: &str) -> Result<bool> {
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM computer_apps WHERE workspace_id=? AND app=? AND allowed=1)",
        params![ws, key],
        |r| r.get(0),
    )?)
}

/// Claim the computer, or extend the hold only for a real app interaction.
/// Looking at status and listing sessions never count as activity.
pub(crate) fn touch(c: &Ctx, ws: &str, key: &str, app: &str, pid: Option<i32>) -> Result<i64> {
    let id = control_id(ws);
    let (start, revision) = c.write(|tx| {
        automatic(c, tx, ws)?;
        available(c, tx, ws)?;
        let selected = crate::task::selected(c, tx, ws)?;
        if !allowed(tx, ws, key)? || selected.as_ref().is_some_and(|p| !p.matches(key, pid)) {
            return Err(Error::new(Code::Denied, "The owner has not allowed that app."));
        }
        let (state, was): (String, Option<String>) =
            tx.query_row("SELECT state,app FROM computer_control WHERE id=?", [&id], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })?;
        let start = state == "idle";
        if start {
            crate::view::stop(&c.k, tx, None, "control")?;
            tx.advance::<ControlMachine>(&id, ControlEvent::Start, None)?;
        }
        tx.execute(
            "UPDATE computer_control SET app=?,app_key=?,agent_id=coalesce(?,agent_id),reason=NULL,updated_at=? WHERE id=?",
            params![app, key, c.actor.agent_id(), tx.now, id],
        )?;
        if start || was.as_deref() != Some(app) {
            tx.emit(NewEvent::new(
                ws,
                "computer_control",
                if start { "started" } else { "changed" },
                &id,
                json!({"app":app}),
            ))?;
        }
        let revision = tx.query_row("SELECT revision FROM computer_control WHERE id=?", [&id], |r| r.get(0))?;
        crate::handoff::observe(c, tx, ws, revision, selected.as_ref().is_some_and(|p| p.can_control()))?;
        Ok((start, revision))
    })?;
    if start {
        started(c, ws);
    }
    Ok(revision)
}

pub(crate) fn started(c: &Ctx, ws: &str) {
    if let Some(n) = c.k.ext::<Starts>() {
        n.0.fetch_add(1, Ordering::Relaxed);
    }
    c.k.signal(Some(ws), &format!("computer:{ws}"), "control", json!({"state":"agent"}));
}

/// Recheck after waiting for accessibility or the approval prompt. A Stop,
/// owner takeover, changed workspace grant or expired session wins.
pub(crate) fn still(c: &Ctx, ws: &str, key: &str, revision: i64) -> Result<()> {
    c.read(|db| {
        automatic(c, db, ws)?;
        available(c, db, ws)?;
        crate::task::selected(c, db, ws)?;
        let held: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM computer_control
             WHERE workspace_id=?1 AND state='agent' AND (?2 IS NULL OR agent_id=?2)
             AND updated_at>?3 AND app_key=?4 AND revision=?5)",
            params![ws, c.actor.agent_id(), c.k.now() - MINUTE, key, revision],
            |r| r.get(0),
        )?;
        if !held || !allowed(db, ws, key)? {
            return Err(Error::new(
                Code::NotAllowedNow,
                "Computer access changed. Check Computer control in Settings.",
            ));
        }
        Ok(())
    })
}

pub(crate) fn clear(tx: &Tx, id: &str) -> Result<()> {
    tx.execute(
        "UPDATE computer_control SET app=NULL,app_key=NULL,agent_id=NULL,reason=NULL WHERE id=?",
        [id],
    )?;
    Ok(())
}

/// Restart never gives a computer held by its owner back to an agent.
/// A previous screen must review the handover again before resuming.
pub(crate) fn restart(k: &Kernel) -> Result<()> {
    k.db().write(|tx| {
        crate::handoff::end(k, tx, None)?;
        crate::view::stop(k, tx, None, "restart")?;
        let rows = tx
            .prepare("SELECT id,workspace_id FROM computer_control WHERE state='agent'")?
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for (id, ws) in rows {
            tx.advance::<ControlMachine>(&id, ControlEvent::Release, Some("restart"))?;
            clear(tx, &id)?;
            crate::ops::record(tx, &ws, "system:restart", None, &json!({"do":"restart"}), "done")?;
        }
        tx.execute("UPDATE computer_control SET revision=revision+1 WHERE state='person'", [])?;
        Ok(())
    })
}

fn stop_all(c: &Ctx) -> Result<()> {
    let stopped = c.write(|tx| {
        crate::handoff::end(&c.k, tx, None)?;
        crate::view::stop(&c.k, tx, None, "stopped")?;
        let ids = tx
            .prepare("SELECT id FROM workspaces")?
            .query_map([], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut stopped = vec![];
        for ws in ids {
            crate::task::revoke(&c.k, &ws, None);
            let id = control_id(&ws);
            tx.execute(
                "INSERT OR IGNORE INTO computer_control(id,workspace_id,state,updated_at)
                 VALUES(?,?,'idle',?)",
                params![id, ws, tx.now],
            )?;
            let state: String =
                tx.query_row("SELECT state FROM computer_control WHERE id=?", [&id], |r| r.get(0))?;
            if state != "stopped" {
                tx.advance::<ControlMachine>(&id, ControlEvent::Stop, Some("emergency stop"))?;
                clear(tx, &id)?;
                stopped.push(ws);
            }
        }
        Ok(stopped)
    })?;
    if let Some(n) = c.k.ext::<Native>() {
        n.0.put_back();
    }
    for ws in stopped {
        c.k.signal(Some(&ws), &format!("computer:{ws}"), "control", json!({"state":"stopped"}));
        history(c, &ws, None, &json!({"do":"stop"}), "done");
    }
    Ok(())
}

pub(crate) fn emergency(k: &Kernel) -> Result<()> {
    stop_all(&k.ctx(Actor::Owner, None))
}

/// Never time out a human handover. The check and transition are in one
/// transaction, so an intervening real action always extends the session.
fn expire(k: &Kernel) -> Result<()> {
    crate::view::expire(k)?;
    crate::handoff::expire(k)?;
    let now = k.now();
    let due: bool = k.db().read(|db| {
        Ok(db.query_row(
            "SELECT EXISTS(SELECT 1 FROM computer_control WHERE state='agent' AND updated_at<=?)",
            [now - MINUTE],
            |r| r.get(0),
        )?)
    })?;
    if !due {
        return Ok(());
    }
    let ended = k.db().write(|tx| {
        let stale = tx
            .prepare("SELECT workspace_id FROM computer_control WHERE state='agent' AND updated_at<=?")?
            .query_map([tx.now - MINUTE], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for ws in &stale {
            let id = control_id(ws);
            tx.advance::<ControlMachine>(&id, ControlEvent::Release, Some("idle"))?;
            clear(tx, &id)?;
            crate::ops::record(tx, ws, "system:idle", None, &json!({"do":"idle"}), "done")?;
        }
        Ok(stale)
    })?;
    if !ended.is_empty()
        && let Some(n) = k.ext::<Native>()
    {
        n.0.put_back();
    }
    for ws in ended {
        k.signal(Some(&ws), &format!("computer:{ws}"), "control", json!({"state":"idle"}));
    }
    Ok(())
}

pub(crate) fn watch(k: Kernel) {
    let stop = k.stopping();
    tokio::spawn(async move {
        loop {
            tokio::select! {
              _=stop.cancelled()=>return,
              _=tokio::time::sleep(std::time::Duration::from_secs(1))=> {
                if let Err(e)=crate::task::window::watch(&k).await {tracing::warn!(%e,"checking window access");}
                if let Err(e)=expire(&k) {tracing::warn!(%e,"checking for idle computer control");}
              }
            }
        }
    });
}

const TRAY_NAMES: &str = "experiments.computer.tray_names";

#[derive(serde::Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ComputerTrayNames {
    enabled: bool,
}

fn local_owner(c: &Ctx) -> bool {
    c.is_host_owner() && !c.is_local_script() && c.model_request().is_none() && c.approval().is_none()
}

pub(crate) fn register(s: &mut Setup) {
    s.ops.add(
        Op::new(
            chausar_kernel::Effect::Admin,
            "computer.set_tray_names",
            "Show active agent names in the computer menu",
        )
        .owner_only()
        .ui_only()
        .discover_when(local_owner),
        |c: Ctx, i: ComputerTrayNames| async move {
            if !local_owner(&c) {
                return Err(Error::new(Code::Denied, "Only the owner on this computer can change the menu."));
            }
            c.write(|tx| {
                chausar_kernel::base::set_setting(tx, TRAY_NAMES, &json!(i.enabled))?;
                Ok(DONE)
            })
        },
    );

    s.provide(Arc::new(Starts::default()));
    s.ops.add(
        Op::read("computer.sessions", "Show active computer tasks across workspaces").ui_only(),
        |c: Ctx, _: Empty| async move {
            let (mut active, tray_names) = c.read(|db| {
                let names = if local_owner(&c) {
                    Some(chausar_kernel::base::setting(db, TRAY_NAMES)? == Some(json!(true)))
                } else {
                    None
                };
                let resolver = if names == Some(true) {
                    c.k.ext::<chausar_kernel::kernel::ComputerAgentName>()
                } else {
                    None
                };
                let mut q = db.prepare(
                    "SELECT w.id,w.name,c.state,c.app,c.revision,c.agent_id FROM computer_control c
                     JOIN workspaces w ON w.id=c.workspace_id
                     WHERE c.state IN ('agent','person') ORDER BY c.updated_at DESC,w.id",
                )?;
                let active = q
                    .query_map([], |r| {
                        Ok(ComputerUse {
                            tray_agent: match (resolver.as_ref(), r.get::<_, Option<String>>(5)?) {
                                (Some(resolve), Some(id)) if r.get::<_, String>(2)? == "agent" => {
                                    (resolve.0)(db, &r.get::<_, String>(0)?, &id).ok().flatten()
                                }
                                _ => None,
                            },
                            reading_window: crate::task::window::reading(
                                &c.k,
                                &r.get::<_, String>(0)?,
                                r.get(4)?,
                            ),
                            workspace_id: r.get(0)?,
                            revision: r.get(4)?,
                            workspace: r.get(1)?,
                            state: chausar_kernel::enum_col(r, "state")?,
                            app: r
                                .get::<_, Option<String>>(3)?
                                .as_deref()
                                .and_then(crate::activity::name)
                                .map(str::to_owned),
                        })
                    })?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                Ok((active, names))
            })?;
            let access = crate::desktop::Access::start(&c).map(|_| ());
            let starts = c.k.ext::<Starts>().map_or(0, |s| s.0.load(Ordering::Relaxed));
            let (view_role, mut view, view_starts) = crate::view::status(&c)?;
            let live_view_available = crate::view::live_available(&c);
            let last_view_end = crate::view::last(&c)?;
            let (window_problem, private) =
                if c.workspace_opt().is_some() && !matches!(view_role, crate::view::ViewRole::Unavailable) {
                    let n = c.k.ext::<Native>().ok_or_else(|| Error::internal("missing computer"))?;
                    let p = crate::ops::blocking(move || Ok(n.0.permissions())).await?;
                    let access = access.and_then(|_| crate::desktop::Access::start(&c).map(|_| ()));
                    (crate::capability::issue(&c, &p, &access)?, access.is_err())
                } else {
                    (None, access.is_err())
                };
            if private {
                for task in &mut active {
                    task.app = None;
                    task.tray_agent = None;
                }
                view = None;
            }
            Ok(ComputerSessions {
                tray_names,
                active,
                handoff: crate::handoff::status(&c)?,
                starts,
                view_role,
                view,
                view_starts,
                live_view_available,
                window_problem,
                last_view_end,
                team_view_available: c.k.ops().get("agents.get").is_some(),
            })
        },
    );
    s.ops.add(
        Op::write("computer.stop_all", "Stop computer control in every workspace").ui_only(),
        |c: Ctx, _: Empty| async move {
            stop_all(&c)?;
            Ok(DONE)
        },
    );
}
