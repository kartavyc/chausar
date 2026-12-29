//! A live offer borrows a held queue row. Only its receipt can publish it. The
//! run input is a turn-bound reference with no words until that transaction.
//! Rejected offers never become model history, even during restart or fallback.
use super::*;

pub(super) const PENDING: &str = "steer_pending";
pub(super) const MISSED: &str = "steer_missed";
pub(super) const UNCONFIRMED: &str = "steer_unconfirmed";

/// Resolve by input id, never by words, even for two identical corrections.
pub(crate) fn accept(tx: &Tx, run: &Run, input: i64, next: bool) -> Result<()> {
    let offer = tx
        .query_row(
            "SELECT q.*, coalesce(o.devices,'null') AS owner_devices FROM run_inputs i
         JOIN queued_messages q ON q.id=i.ref
         LEFT JOIN channel_owner_origins o ON o.queue_id=q.id
         WHERE i.id=?1 AND i.run_id=?2 AND i.turn=?3 AND i.kind IN ('steer_offer','steer_fresh')
           AND (NOT ?4 OR i.kind='steer_fresh') AND q.workspace_id=?5 AND q.conversation_id=?6
           AND q.state='after_stop' AND q.reason='steer_pending'",
            params![input, run.id, run.turn, next, run.workspace_id, run.conversation_id],
            load,
        )
        .optional()?;
    let Some(m) = offer else { return Ok(()) };
    if !run::holds(tx, &run.id, run.turn)? {
        return Ok(());
    }
    tx.advance::<QueueMachine>(&m.id, QueueEvent::Continue, None)?;
    tx.advance::<QueueMachine>(&m.id, QueueEvent::Deliver, None)?;
    tx.execute("UPDATE queued_messages SET reason='' WHERE id=?", [&m.id])?;
    route::publish(tx, &m, run)?;
    tx.execute(
        "UPDATE run_inputs SET kind='message',text=?,turn=? WHERE id=?",
        params![m.text, (!next).then_some(run.turn), input],
    )?;
    tx.emit(NewEvent::new(
        &run.workspace_id,
        "queued_messages",
        if next { "steer_next" } else { "steer_accepted" },
        &run.conversation_id,
        json!({"conversation_id": run.conversation_id, "message_id": m.id}),
    ))?;
    Ok(())
}

pub(super) fn missed(tx: &Tx, run: &str, turn: u32, input: i64) -> Result<()> {
    let r = match run::get(tx, run) {
        Ok(r) => r,
        Err(e) if e.code == Code::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    if r.turn == turn {
        release(tx, &r, Some(input), MISSED)?;
    }
    Ok(())
}

/// A stop, a lost connection or a power cut gives no proof of rejection. A
/// message selected for this turn alone also stays held if it arrived late.
pub(crate) fn abandon(tx: &Tx, run: &Run) -> Result<bool> {
    release(tx, run, None, UNCONFIRMED)
}

fn release(tx: &Tx, run: &Run, input: Option<i64>, reason: &str) -> Result<bool> {
    let mut query = tx.prepare_cached(
        "DELETE FROM run_inputs WHERE run_id=? AND turn=? AND kind IN ('steer_offer','steer_fresh')
         AND (?3 IS NULL OR id=?3) RETURNING ref",
    )?;
    let ids = query
        .query_map(params![run.id, run.turn, input], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    if ids.is_empty() {
        return Ok(false);
    }
    for id in ids {
        tx.execute(
            "UPDATE queued_messages SET reason=?,updated_at=? WHERE id=? AND workspace_id=?
             AND conversation_id=? AND state='after_stop' AND reason='steer_pending'",
            params![reason, tx.now, id, run.workspace_id, run.conversation_id],
        )?;
    }
    changed(tx, &run.workspace_id, &run.conversation_id)?;
    Ok(true)
}

/// Only a successful turn can hand back provably unread fresh messages. They
/// stay on its budget. A selected queue item never opts into a second turn.
pub(crate) fn finish(tx: &Tx, run: &Run, delivered: &[i64], unread: &[i64]) -> Result<bool> {
    for &id in delivered {
        accept(tx, run, id, false)?;
    }
    for &id in unread {
        accept(tx, run, id, true)?;
        release(tx, run, Some(id), MISSED)?;
    }
    abandon(tx, run)
}
