//! Buttons on a page that start one of the owner's routines. A page an agent made in a private chat
//! keeps that run as its origin. The owner approves a routine on one version of the page, and only a
//! routine of the same agent that reports in the same chat fits (`routines.run_from_page`).
use crate::{
    discussion::{outdated, pages_at},
    doc::page_ids,
    says,
    store::{self, Dashboard},
};
use chausar_kernel::check_in::{PageOrigin, PageRoutines, PageSeen, PrivateChat};
use chausar_kernel::{Actor, Code, Ctx, Error, Kernel, Op, Result, Setup, Tx};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// More than this on one page is a list, and Routines already is that list.
const LIMIT: i64 = 6;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct PageRoutine {
    pub routine_id: String,
    /// The version the owner approved it on.
    pub version: u32,
    /// The page, its agent and its chat are still the ones that were approved.
    pub current: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct PageRoutineList {
    pub page: String,
    /// Left out when no private chat made the page, or that chat is closed or shared by now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<PageOrigin>,
    pub routines: Vec<PageRoutine>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PageRoutineRef {
    pub id: String,
    pub page: String,
    pub routine_id: String,
}

/// Keep where new pages came from, in the transaction that saves them. Later edits leave it alone.
pub(crate) fn made(c: &Ctx, tx: &Tx, ws: &str, board: Dashboard) -> Result<Dashboard> {
    let Actor::Agent { agent_id, run_id } = &c.actor else { return Ok(board) };
    let mut before = Vec::new();
    if board.version > 1 {
        // Without the version before, nobody can say which pages are new.
        let Some(pages) = pages_at(tx, ws, &board.id, board.version - 1)? else { return Ok(board) };
        before = pages;
        page_ids(&mut before);
    }
    for page in board.pages.iter().filter(|p| !before.iter().any(|old| old.id == p.id)) {
        // Saving the same thing again keeps the version, and so the first origin.
        tx.execute(
            "INSERT INTO dashboard_page_origins(dashboard_id,workspace_id,page_id,version,agent_id,run_id)
             VALUES(?,?,?,?,?,?) ON CONFLICT(dashboard_id,page_id) DO UPDATE SET
               version=excluded.version, agent_id=excluded.agent_id, run_id=excluded.run_id
             WHERE excluded.version>dashboard_page_origins.version",
            params![board.id, ws, page.id, board.version, agent_id, run_id],
        )?;
    }
    Ok(board)
}

/// The open private chat a page was made in, if it still has one.
pub(crate) fn chat(
    k: &Kernel,
    c: &Connection,
    ws: &str,
    dashboard: &str,
    page: &str,
) -> Result<Option<PageOrigin>> {
    let Some(find) = k.ext::<PrivateChat>() else { return Ok(None) };
    let run: Option<(String, String)> = c
        .query_row(
            "SELECT agent_id,run_id FROM dashboard_page_origins
             WHERE workspace_id=? AND dashboard_id=? AND page_id=?",
            params![ws, dashboard, page],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let Some((agent_id, run)) = run else { return Ok(None) };
    Ok((find.0)(c, ws, &run, &agent_id)?.map(|conversation_id| PageOrigin { agent_id, conversation_id }))
}

fn origin(k: &Kernel, c: &Connection, ws: &str, at: &PageSeen) -> Result<PageOrigin> {
    let board = store::get(c, k.now(), ws, at.dashboard)?;
    if board.version != at.version {
        return Err(outdated(board.version));
    }
    if !board.pages.iter().any(|p| p.id == at.page) {
        return Err(Error::not_found("dashboard page", at.page));
    }
    chat(k, c, ws, at.dashboard, at.page)?.ok_or_else(|| {
        Error::new(Code::NotAllowedNow, "This page has no open private chat with the agent that made it.")
            .recovery("Run the routine from Routines instead.")
    })
}

fn approve(k: &Kernel, tx: &Tx, ws: &str, at: &PageSeen, routine: &str) -> Result<()> {
    let from = origin(k, tx, ws, at)?;
    let others: i64 = tx.query_row(
        "SELECT count(*) FROM dashboard_page_routines WHERE dashboard_id=? AND page_id=? AND routine_id<>?",
        params![at.dashboard, at.page, routine],
        |r| r.get(0),
    )?;
    if others >= LIMIT {
        return Err(Error::invalid("A page can have up to 6 routine buttons."));
    }
    tx.execute(
        "INSERT INTO dashboard_page_routines(dashboard_id,workspace_id,page_id,routine_id,version,agent_id,conversation_id,approved_at)
         VALUES(?,?,?,?,?,?,?,?) ON CONFLICT(dashboard_id,page_id,routine_id) DO UPDATE SET
           version=excluded.version, agent_id=excluded.agent_id,
           conversation_id=excluded.conversation_id, approved_at=excluded.approved_at",
        params![at.dashboard, ws, at.page, routine, at.version, from.agent_id, from.conversation_id, tx.now],
    )?;
    // No event: everyone in the workspace would hear it.
    Ok(())
}

fn approved(k: &Kernel, c: &Connection, ws: &str, at: &PageSeen, routine: &str) -> Result<PageOrigin> {
    let from = origin(k, c, ws, at)?;
    let kept: Option<(u32, PageOrigin)> = c
        .query_row(
            "SELECT version,agent_id,conversation_id FROM dashboard_page_routines
             WHERE workspace_id=? AND dashboard_id=? AND page_id=? AND routine_id=?",
            params![ws, at.dashboard, at.page, routine],
            |r| Ok((r.get(0)?, PageOrigin { agent_id: r.get(1)?, conversation_id: r.get(2)? })),
        )
        .optional()?;
    match kept {
        None => Err(Error::new(Code::NotAllowedNow, "This routine is not on this page.")
            .recovery("Add it to the page first.")),
        Some((version, chat)) if version != at.version || chat != from => {
            Err(Error::conflict("The page changed since you approved this routine on it.")
                .recovery("Look at the page again, then approve the routine for this version."))
        }
        Some(_) => Ok(from),
    }
}

fn list(k: &Kernel, c: &Connection, ws: &str, id: &str) -> Result<Vec<PageRoutineList>> {
    let board = store::get(c, k.now(), ws, id)?;
    let mut q = c.prepare(
        "SELECT routine_id,version,agent_id,conversation_id FROM dashboard_page_routines
         WHERE workspace_id=? AND dashboard_id=? AND page_id=? ORDER BY approved_at,routine_id",
    )?;
    let mut out = Vec::new();
    for page in &board.pages {
        let origin = chat(k, c, ws, id, &page.id)?;
        let routines = q
            .query_map(params![ws, id, page.id], |r| {
                let version: u32 = r.get(1)?;
                let from = PageOrigin { agent_id: r.get(2)?, conversation_id: r.get(3)? };
                let current = version == board.version && origin.as_ref() == Some(&from);
                Ok(PageRoutine { routine_id: r.get(0)?, version, current })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        if origin.is_some() || !routines.is_empty() {
            out.push(PageRoutineList { page: page.id.clone(), origin, routines });
        }
    }
    Ok(out)
}

fn remove(tx: &Tx, ws: &str, i: &PageRoutineRef) -> Result<()> {
    store::get(tx, tx.now, ws, &i.id)?;
    tx.execute(
        "DELETE FROM dashboard_page_routines WHERE workspace_id=? AND dashboard_id=? AND page_id=? AND routine_id=?",
        params![ws, i.id, i.page, i.routine_id],
    )?;
    Ok(())
}

/// The owner's alone (`owner_only`, also for the read) and off the agents' list.
pub(crate) fn register(s: &mut Setup) {
    s.provide(std::sync::Arc::new(PageRoutines { origin, approve, approved }));
    s.ops.add(
        Op::read("dashboards.page_routines", "Routines on a dashboard's pages")
            .ui_only()
            .owner_only()
            .facts_in(says::of("dashboards.page_routines")),
        |c: Ctx, i: crate::Id| async move {
            let ws = c.workspace()?.to_string();
            c.read(|db| list(&c.k, db, &ws, &i.id))
        },
    );
    s.ops.add(
        Op::write("dashboards.page_routine_remove", "Take a routine off a page")
            .ui_only()
            .owner_only()
            .idempotent()
            .facts_in(says::of("dashboards.page_routine_remove")),
        |c: Ctx, i: PageRoutineRef| async move {
            let ws = c.workspace()?.to_string();
            c.write(|tx| remove(tx, &ws, &i))?;
            Ok(chausar_kernel::DONE)
        },
    );
}
