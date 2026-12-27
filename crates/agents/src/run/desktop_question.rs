//! A desktop-page question keeps its grant for as long as the run can work.
use super::{OPEN, Run, flow, get};
use chausar_kernel::{Kernel, Result, Tx};
use chausar_server::desktop_questions as grant;

fn allowed(k: &Kernel, db: &rusqlite::Connection, ws: &str, key: &str) -> bool {
    k.ext::<grant::Check>().is_some_and(|check| check.0(k, db, ws, key).is_ok())
}

/// Returns true when the run lost its grant. Old launcher keys cannot prove which
/// page and account approved the question, so outstanding legacy work is stopped.
pub(super) fn stop_if_revoked(k: &Kernel, tx: &Tx, run: &Run) -> Result<bool> {
    let Some(key) = &run.desktop_question else { return Ok(false) };
    if !run.state.is_open() || allowed(k, tx, &run.workspace_id, key) {
        return Ok(false);
    }
    flow::stop(tx, &run.id, &grant::unavailable().message, false)?;
    Ok(true)
}

pub(super) fn recheck(k: &Kernel, run: &Run) -> Result<bool> {
    let Some(key) = &run.desktop_question else { return Ok(false) };
    if !run.state.is_open() || k.db().read(|db| Ok(allowed(k, db, &run.workspace_id, key)))? {
        return Ok(false);
    }
    k.db().write(|tx| stop_if_revoked(k, tx, &get(tx, &run.id)?))
}

/// The filesystem has no engine event. Check even questions waiting indefinitely on
/// a provider and write only if something has lost access.
pub(super) fn cancel_revoked(k: &Kernel) -> Result<()> {
    let revoked = k.db().read(|db| {
        let mut q = db.prepare_cached(&format!(
            "SELECT r.id, r.workspace_id, r.key FROM workspaces w CROSS JOIN runs r
             WHERE r.workspace_id=w.id AND r.key>=?1 AND r.key<?2 AND r.kind='ask' AND r.state IN {OPEN}",
        ))?;
        let mut rows = q.query([grant::KEY_START, grant::KEY_END])?;
        let mut revoked = Vec::new();
        while let Some(row) = rows.next()? {
            let ws: String = row.get(1)?;
            let key: String = row.get(2)?;
            if !allowed(k, db, &ws, &key) {
                revoked.push(row.get::<_, String>(0)?);
            }
        }
        Ok(revoked)
    })?;
    for id in revoked {
        k.db().write(|tx| stop_if_revoked(k, tx, &get(tx, &id)?))?;
    }
    Ok(())
}
