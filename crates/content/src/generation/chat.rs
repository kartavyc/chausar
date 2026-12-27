//! What a chat is told about paid orders its agents placed: which are still open when the work is
//! stopped, and, once, how each of those ended. Every line is written in the transaction that
//! changes the order, so a crash can neither lose it nor write it again.
use super::{Generation, GenerationState as State, get, provider};
use chausar_kernel::paid_media::{ChatMedia, PaidMedia, PaidMediaStage as Stage, PendingMedia};
use chausar_kernel::rusqlite::{Connection, params};
use chausar_kernel::{Actor, Code, Ctx, Error, Kernel, Result, Setup, Tx, enum_str};

fn short(text: &str, max: usize) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= max {
        return line;
    }
    line.chars().take(max - 1).collect::<String>() + "…"
}

fn stage(state: State) -> Stage {
    match state {
        State::Queued | State::Dispatching | State::Stopping | State::Submitted => Stage::Pending,
        State::Paused => Stage::Unchecked,
        State::Done => Stage::Delivered,
        State::Failed => Stage::Failed,
        State::Uncertain => Stage::Uncertain,
        State::Cancelled => Stage::Withdrawn,
    }
}

fn account(db: &Connection, g: Generation) -> Result<PaidMedia> {
    let name: Option<String> = db.query_row(
        "SELECT json_extract(input,'$.name') FROM content_generations WHERE id=?",
        [&g.id],
        |r| r.get(0),
    )?;
    let name = name.filter(|n| !n.trim().is_empty()).unwrap_or(g.prompt);
    let stage = stage(g.state);
    Ok(PaidMedia {
        kind: enum_str(&g.kind)?,
        name: short(&name, 80),
        provider: provider(&g.provider).map_or(g.provider, |p| p.title.into()),
        estimate: g.quote.amount,
        charge: g.charge.map(|c| c.amount),
        why: g
            .error
            .filter(|_| matches!(stage, Stage::Failed | Stage::Unchecked | Stage::Uncertain))
            .map(|e| short(&e, 300)),
        generation_id: g.id,
        stage,
    })
}

/// Every paid order of these runs that is still open, and the promise to tell this chat its end.
fn pending(tx: &Tx, ws: &str, chat: &str, runs: &[String]) -> Result<Vec<PaidMedia>> {
    let ids: Vec<String> = tx
        .prepare_cached(
            "SELECT id FROM content_generations
             WHERE workspace_id=?1 AND paid_run IN (SELECT value FROM json_each(?2))
               AND state IN ('queued','dispatching','stopping','submitted','paused')
               AND json_extract(quote,'$.paid') AND coalesce(chat_id,?3)=?3
             ORDER BY created_at,id",
        )?
        .query_map(params![ws, serde_json::to_string(runs)?, chat], |r| r.get(0))?
        .collect::<chausar_kernel::rusqlite::Result<_>>()?;
    ids.into_iter()
        .map(|id| {
            tx.execute(
                "UPDATE content_generations SET chat_id=?,
                   chat_told=CASE WHEN state='paused' THEN state ELSE chat_told END WHERE id=? AND workspace_id=?",
                [chat, &id, ws],
            )?;
            account(tx, get(tx, ws, &id)?)
        })
        .collect()
}

/// After every change of an order's state, in the same transaction. Only an order that was named in a
/// stop notice has a chat. Its end is told once; that nobody is checking it any more, once before that.
pub(super) fn settled(tx: &Tx, k: &Kernel, ws: &str, id: &str) -> Result<()> {
    let told = tx.execute(
        "UPDATE content_generations SET chat_told=state WHERE id=? AND workspace_id=? AND chat_id IS NOT NULL
           AND (state IN ('done','failed','uncertain','cancelled') AND coalesce(chat_told,'paused')='paused'
             OR state='paused' AND chat_told IS NULL)",
        [id, ws],
    )?;
    let Some(chats) = k.ext::<ChatMedia>().filter(|_| told > 0) else { return Ok(()) };
    let chat: String = tx.query_row(
        "SELECT chat_id FROM content_generations WHERE id=? AND workspace_id=?",
        [id, ws],
        |r| r.get(0),
    )?;
    let g = get(tx, ws, id)?;
    let assets = g.asset_ids.clone();
    (chats.tell)(tx, ws, &chat, account(tx, g)?, &assets)
}

/// A call that was on its way when its run was stopped must not become an order nobody was told of.
pub(super) fn may_order(c: &Ctx, db: &Connection) -> Result<()> {
    if let Actor::Agent { run_id, .. } = &c.actor
        && let Some(chats) = c.k.ext::<ChatMedia>()
        && (chats.stopped)(db, c.workspace()?, run_id)?
    {
        return Err(Error::new(Code::Cancelled, "This work was stopped, so nothing was ordered."));
    }
    Ok(())
}

pub(super) fn register(s: &mut Setup) {
    s.provide(std::sync::Arc::new(PendingMedia(pending)));
}
