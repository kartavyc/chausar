//! The selected program is host-wide. Each ACP turn starts a new process.
//! Do not carry a system login or workspace grants into a different home.
use super::{Desk, Look, store};
use crate::codex::managed::opencode::{OpenCodeAction as Action, OpenCodeProgram, busy, explain, stale};
use chausar_kernel::{Code, Ctx, Effect, Empty, Error, Kernel, Op, Result, Setup};
use std::time::Duration;

const ID: &str = "opencode";

fn denied() -> Error {
    Error::new(Code::Denied, "Only the owner on this Mac can manage OpenCode copies.")
}
fn local(c: &Ctx) -> Result<()> {
    if c.model_request().is_some()
        || !c.is_host_owner()
        || c.is_local_script()
        || c.approval().is_some()
        || c.is_optional_fetch()
    {
        return Err(denied());
    }
    Ok(())
}
fn in_use(desk: &Desk) -> bool {
    desk.hub
        .entry(ID)
        .is_none_or(|e| e.in_use() || e.looking.try_lock().is_err() || e.trying.try_lock().is_err())
}

pub(super) fn register(s: &mut Setup, desk: Desk) {
    let reader = desk.clone();
    s.ops.add(
        Op::read("providers.opencode_status", "Show OpenCode copies on this Mac").ui_only(),
        move |c: Ctx, _: Empty| {
            let d = reader.clone();
            async move {
                local(&c)?;
                let backend = d.backend(ID)?;
                backend
                    .opencode()
                    .and_then(|a| a.copies.as_ref())
                    .map(|m| m.opencode_status(c.k.now(), in_use(&d)))
                    .transpose()
            }
        },
    );
    s.ops.add(
        Op::new(Effect::Admin, "providers.opencode_program", "Manage OpenCode copies on this Mac")
            .ui_only()
            .timeout(1100),
        move |c: Ctx, i: Action| {
            let d = desk.clone();
            async move { run(d, c, i).await.map_err(explain) }
        },
    );
}

async fn run(desk: Desk, c: Ctx, input: Action) -> Result<OpenCodeProgram> {
    local(&c)?;
    let b = desk.backend(ID)?;
    let manager = b.opencode().and_then(|a| a.copies.as_ref()).ok_or_else(denied)?;
    let (revision, digest, connection) = match input {
        Action::Use { revision, digest, reviewed_connection } => {
            (revision, Some(digest), reviewed_connection)
        }
        Action::UseSystem { revision } => (revision, None, None),
        other => {
            manager.change_opencode(c.k.clock(), other).await?;
            return manager.opencode_status(c.k.now(), in_use(&desk));
        }
    };
    let e = desk.hub.entry(ID).ok_or_else(denied)?;
    {
        let _looking = e.looking.try_lock().map_err(|_| busy())?;
        let _trying = e.trying.try_lock().map_err(|_| busy())?;
        manager
            .switch_opencode(&revision, digest, |changing_home, save| {
                c.write(|tx| {
                    if e.in_use() {
                        return Err(busy());
                    }
                    let p = store::get(tx, ID)?;
                    if changing_home && p.connected {
                        return Err(Error::conflict(
                            "Disconnect OpenCode before switching between the system and Chausar copies.",
                        ));
                    }
                    if p.connected && connection.is_none() {
                        return Err(stale());
                    }
                    desk.reviewed_connection(tx, ID, connection.as_deref(), &c)?;
                    save()
                })
            })
            .await?;
    }
    desk.look(&c.k, ID, Look::Glance).await?;
    manager.opencode_status(c.k.now(), in_use(&desk))
}

pub(super) async fn watch(desk: Desk, k: Kernel) {
    let Ok(b) = desk.backend(ID) else { return };
    let Some(manager) = b.opencode().and_then(|a| a.copies.as_ref()) else { return };
    let stop = k.stopping();
    loop {
        if let Err(error) = manager.check_due(k.clock(), &stop, || Ok(!in_use(&desk))).await {
            tracing::debug!(?error, "could not check the OpenCode release");
        }
        tokio::select! {
            _=stop.cancelled()=>return,
            _=tokio::time::sleep(Duration::from_secs(60))=>{}
        }
    }
}
