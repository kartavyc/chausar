//! A tool that asked a question may have finished even when its provider
//! disappeared. Keep the original wait. Never recreate an ended ask or replay
//! the routine's instructions, and never route a reply by routine title.

use crate::run::{Run, RunEvent, RunMachine, flow, routine_report, waits};
use chausar_kernel::check_in::{ResolveCheckIn, RoutineWatch};
use chausar_kernel::{Code, Error, Kernel, Result, Tx};
use rusqlite::{OptionalExtension, params};

pub(crate) fn check(k: &Kernel, tx: &Tx, run: &Run) -> Result<()> {
    if !routine_report::applies(run) {
        return Ok(());
    }
    let closed = || Error::new(Code::NotAllowedNow, "This question is closed.");
    let occurrence = crate::ask::routine_run(&run.actor).ok_or_else(closed)?;
    let ws = &run.workspace_id;
    let watch = k.ext::<RoutineWatch>().ok_or_else(closed)?;
    let resolve = k.ext::<ResolveCheckIn>().ok_or_else(closed)?;
    let key: String = tx.query_row(
        "SELECT r.key FROM runs r JOIN conversations c ON c.id=r.conversation_id AND c.workspace_id=r.workspace_id
         JOIN agents a ON a.id=r.agent_id AND a.workspace_id=r.workspace_id
         WHERE r.id=? AND r.workspace_id=? AND r.key IS NOT NULL AND c.state='open' AND a.state='active'
         AND (c.routine_run_id IS NULL OR c.routine_run_id=?)",
        params![run.id,ws,occurrence], |r| r.get(0),
    ).optional()?.ok_or_else(closed)?;
    if !crate::access::run_is_allowed(tx, run)?
        || !(watch.question)(tx, ws, &run.actor, &run.id, &key)?
        || resolve.0(tx, ws, &run.actor, tx.now).is_err()
    {
        return Err(closed());
    }
    Ok(())
}

/// Called after the native dispatch and budget fences. A private prompt, a
/// second kind of work, an unfinished call or a stale card rules out recovery.
pub(crate) fn park(k: &Kernel, tx: &Tx, run: &Run, observed: Option<u32>) -> Result<bool> {
    if !routine_report::applies(run)
        || run.waiting.is_empty()
        || run.reopen.is_some()
        || !crate::run::holds(tx, &run.id, run.turn)?
        || waits::news(tx, &run.id)?
        || flow::over_limit(tx, run)?.is_some()
        || check(k, tx, run).is_err()
    {
        return Ok(false);
    }
    let n = run.waiting.len();
    if observed.is_some_and(|calls| calls as usize != n)
        || run.waiting.iter().any(|w| {
            w.kind != waits::WaitKind::Owner || !w.key.starts_with("question:qst_") || w.until.is_some()
        })
    {
        return Ok(false);
    }
    let complete: bool = tx.query_row(
        "SELECT count(*)=?3 AND count(*) FILTER (WHERE name='messages.ask' AND state='done'
          AND coalesce(input->>'$.sensitive',0)=0 AND input->>'$.file_name' IS NULL)=?3
         AND NOT EXISTS (SELECT 1 FROM runs WHERE id=?1 AND codex_provider IS NOT NULL)
         AND NOT EXISTS (SELECT 1 FROM messages m JOIN message_parts p ON p.message_id=m.id
           WHERE m.run_id=?1 AND m.turn=?2 AND (p.item='private_input' OR p.body->>'$.type'='tool'))
         FROM run_calls WHERE run_id=?1 AND turn=?2",
        params![run.id, run.turn, n as i64],
        |r| r.get(0),
    )?;
    if !complete {
        return Ok(false);
    }
    for wait in &run.waiting {
        let Some(id) = wait.key.strip_prefix("question:") else { return Ok(false) };
        let Ok(q) = super::open(tx, &run.workspace_id, id) else { return Ok(false) };
        if q.wait != wait.id
            || q.child.id != run.id
            || !tx
                .prepare_cached("SELECT 1 FROM messages WHERE id=? AND run_id=? AND turn=?")?
                .exists(params![q.message, run.id, run.turn])?
        {
            return Ok(false);
        }
    }
    // Keep delivered inputs assigned to their turn. A fresh session receives
    // the saved conversation and the answer through the ordinary news path.
    crate::session::drop_all(tx, &run.conversation_id, Some(&run.agent_id), None)?;
    tx.execute("UPDATE runs SET turn_open=0, updated_at=? WHERE id=?", params![tx.now, run.id])?;
    tx.advance::<RunMachine>(&run.id, RunEvent::Wait, Some(&run.waiting[0].title))?;
    flow::next(tx, &run.conversation_id)?;
    Ok(true)
}
