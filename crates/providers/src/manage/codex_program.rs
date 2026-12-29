//! Installing programs is a host action. A remote or paired owner can manage other
//! settings but cannot install, start, select or remove a copy through this API.
use super::{Desk, Look};
use crate::codex::{
    ID,
    managed::{CodexAction, CodexProgram, busy, denied},
};
use chausar_kernel::{Ctx, Effect, Empty, Kernel, Op, Result, Setup};

fn local(c: &Ctx) -> Result<()> {
    if !c.is_host_owner() {
        return Err(denied());
    }
    Ok(())
}

pub(super) fn register(s: &mut Setup, desk: Desk) {
    let status = desk.clone();
    s.ops.add(
        Op::read("providers.codex_status", "Show Codex copies on this Mac").ui_only(),
        move |c: Ctx, _: Empty| {
            let d = status.clone();
            async move {
                local(&c)?;
                let b = d.backend(ID)?;
                let Some(codex) = b.codex() else { return Ok(None) };
                let Some(manager) = &codex.copies else { return Ok(None) };
                let mut status = manager.status(c.k.now())?;
                status.switch_busy = Some(d.hub.all().iter().any(|(_, e)| {
                    e.backend.as_ref().and_then(|b| b.codex()).is_some_and(|x| x.switch_busy() || e.in_use())
                }));
                Ok::<_, chausar_kernel::Error>(Some(status))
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

pub(super) async fn check_due(desk: &Desk, k: &Kernel) -> Result<()> {
    if let Ok(b) = desk.backend(ID)
        && let Some(manager) = b.codex().and_then(|x| x.copies.as_ref())
    {
        manager.check_due(k.clock(), &k.stopping()).await?;
    }
    Ok(())
}

async fn run(desk: Desk, c: Ctx, i: CodexAction) -> Result<CodexProgram> {
    local(&c)?;
    let b = desk.backend(ID)?;
    let codex = b.codex().ok_or_else(denied)?;
    let manager = codex.copies.as_ref().ok_or_else(denied)?;
    let switching = matches!(i, CodexAction::Use { .. } | CodexAction::UseSystem { .. });
    let entries = desk.hub.all();
    let mut idle = vec![];
    if switching {
        for (id, entry) in &entries {
            if id != ID
                && let Some(other) = entry.backend.as_ref().and_then(|b| b.codex())
            {
                idle.push(other.pause_for_switch()?);
            }
        }
    }
    let out = manager
        .apply(codex, c.k.clock(), i, |reviewed| {
            if desk.hub.all().iter().any(|(id, e)| {
                e.backend.as_ref().is_some_and(|b| b.codex().is_some())
                    && (e.in_use() || !entries.iter().any(|(saved, _)| saved == id))
            }) {
                return Err(busy());
            }
            c.read(|db| desk.reviewed_connection(db, ID, reviewed, &c))
        })
        .await?;
    if switching {
        for retire in idle {
            retire();
        }
        // Refresh the program label without signing in, querying an account,
        // picking a model or sending a paid test.
        for (id, entry) in &entries {
            if entry.backend.as_ref().is_some_and(|b| b.codex().is_some()) {
                desk.look(&c.k, id, Look::Glance).await?;
            }
        }
    }
    Ok(out)
}
