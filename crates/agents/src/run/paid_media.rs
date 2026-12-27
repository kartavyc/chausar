//! Stopping an agent does not stop a provider it ordered from. A stop says in the chat which paid
//! orders are still open and what they may cost, and how each one ends is written there once.
use super::Run;
use crate::message;
use crate::types::{CardKind, Part};
use chausar_kernel::paid_media::{ChatMedia, PaidMedia, PaidMediaStage};
use chausar_kernel::{Result, Setup, Tx};
use rusqlite::{Connection, OptionalExtension, params};

const STILL_OPEN: &str = "The work stopped, but these paid orders did not. The provider may still finish them and charge you. Nothing will be ordered again, and how each one ends will be shown here.";

/// The chat a person sees this work in. Work passed on in a background thread belongs to the chat
/// that asked for it; without one, to its own thread.
fn chat_of(c: &Connection, run: &Run) -> Result<String> {
    let mut at = (run.conversation_id.clone(), run.parent_run_id.clone());
    while let (chat, Some(parent)) = &at {
        let work: bool = c.query_row(
            "SELECT EXISTS(SELECT 1 FROM conversations WHERE id=? AND kind='work')",
            [chat],
            |r| r.get(0),
        )?;
        if !work {
            break;
        }
        let next = c
            .query_row(
                "SELECT conversation_id, parent_run_id FROM runs WHERE id=? AND workspace_id=?",
                params![parent, run.workspace_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let Some(next) = next else { break };
        at = next;
    }
    Ok(at.0)
}

/// After a stop, and in its transaction: one notice in each chat that still has paid orders open,
/// whichever of its runs placed them. `asked` are the runs that were asked to stop, not the ones
/// that stopped with them.
pub(super) fn stopped(tx: &Tx, asked: &[Run]) -> Result<()> {
    let Some(pending) = tx.media else { return Ok(()) };
    let mut chats: Vec<(String, String)> = vec![];
    for r in asked {
        let chat = (r.workspace_id.clone(), chat_of(tx, r)?);
        if !chats.contains(&chat) {
            chats.push(chat);
        }
    }
    for (ws, chat) in chats {
        let runs: Vec<String> = tx
            .prepare_cached(
                "WITH RECURSIVE f(id) AS (
                   SELECT id FROM runs WHERE workspace_id=?1 AND conversation_id=?2
                   UNION SELECT r.id FROM runs r JOIN f ON r.parent_run_id=f.id WHERE r.workspace_id=?1
                 ) SELECT id FROM f",
            )?
            .query_map([&ws, &chat], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        let open = (pending.0)(tx, &ws, &chat, &runs)?;
        if open.is_empty() {
            continue;
        }
        let mut parts = vec![Part::note(STILL_OPEN)];
        parts.extend(open.into_iter().map(|media| Part::PaidMedia { media }));
        message::note(tx, &ws, &chat, parts)?;
    }
    Ok(())
}

fn tell(tx: &Tx, ws: &str, chat: &str, media: PaidMedia, assets: &[String]) -> Result<()> {
    let there: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM conversations WHERE id=? AND workspace_id=?)",
        [chat, ws],
        |r| r.get(0),
    )?;
    if !there {
        return Ok(());
    }
    let delivered = media.stage == PaidMediaStage::Delivered;
    let mut parts = vec![Part::PaidMedia { media }];
    if delivered {
        parts.extend(assets.iter().map(|id| Part::Card { kind: CardKind::Asset, id: id.clone() }));
    }
    message::note(tx, ws, chat, parts)?;
    Ok(())
}

fn was_stopped(c: &Connection, ws: &str, run: &str) -> Result<bool> {
    Ok(c.query_row(
        "SELECT EXISTS(SELECT 1 FROM runs WHERE id=? AND workspace_id=? AND state='stopped')",
        [run, ws],
        |r| r.get(0),
    )?)
}

pub(super) fn register(s: &mut Setup) {
    s.provide(std::sync::Arc::new(ChatMedia { tell, stopped: was_stopped }));
}
