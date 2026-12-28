//! Reclaim untouched agent tabs only after a successful, draft-free idle shutdown.
use super::*;
use chausar_kernel::kernel::BrowserAgentBusy;

fn idle_error() -> Error {
    Error::new(Code::NotAllowedNow, "Chausar closed this tab after an hour without use.")
}

pub(crate) fn closed_error(tab: &crate::model::Tab) -> Error {
    let idle = idle_error();
    if tab.reason.as_deref() == Some(idle.message.as_str()) {
        idle
    } else {
        Error::new(Code::NotAllowedNow, "That tab is closed.")
    }
    .recovery("Open the page again with browser.open.")
}

pub(super) fn sleeping(k: &Kernel, tab: &LiveTab) {
    let deadline = tab.last_used.load(Ordering::SeqCst).saturating_add(60 * MINUTE);
    if let Err(error) = k.db().write(|tx| {
        tx.execute(
            "UPDATE browser_tabs SET idle_close_at=?1
             WHERE id=?2 AND workspace_id=?3 AND state='agent' AND agent_id IS NOT NULL
               AND keep_open=0 AND opener IS NULL AND url=?4",
            params![deadline, tab.id, tab.workspace_id, tab.address()],
        )?;
        Ok(())
    }) {
        tracing::warn!(?error, "could not schedule unused tab cleanup");
    }
}

impl Hub {
    pub(super) fn expire_sleeping(&self, k: &Kernel, now: i64) -> Result<()> {
        // No answer about running chats means no authority to discard a tab.
        let Some(busy) = k.ext::<BrowserAgentBusy>() else { return Ok(()) };
        let due = k.db().read(|db| {
            let mut q = db
                .prepare("SELECT id,profile_id FROM browser_tabs WHERE idle_close_at<=? AND state='agent'")?;
            Ok(q.query_map([now], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
                .collect::<rusqlite::Result<Vec<_>>>()?)
        })?;
        for (id, profile) in due {
            // Starting or restoring a tab holds the same lock.
            let Ok(_guard) = self.profile_lock(&profile).try_lock_owned() else { continue };
            if self.is_live(&id) {
                continue;
            }
            k.db().write(|tx| {
                let row = tx
                    .query_row(
                        "SELECT workspace_id,agent_id FROM browser_tabs t
                     WHERE id=?1 AND profile_id=?2 AND state='agent' AND idle_close_at<=?3
                     AND agent_id IS NOT NULL AND keep_open=0 AND opener IS NULL
                     AND NOT EXISTS(SELECT 1 FROM browser_tabs WHERE opener=t.id AND state!='closed')
                     AND NOT EXISTS(SELECT 1 FROM browser_downloads WHERE tab_id=t.id AND state='saving')",
                        params![id, profile, now],
                        |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
                    )
                    .optional()?;
                let Some((workspace, agent)) = row else { return Ok(()) };
                if (busy.0)(tx, &workspace, &agent)? {
                    return Ok(());
                }
                let reason = idle_error().message;
                tx.execute(
                    "UPDATE browser_tabs SET reason=?, idle_close_at=NULL WHERE id=?",
                    params![reason, id],
                )?;
                tx.advance::<HandoffMachine>(&id, TabEvent::Close, Some(&reason))?;
                Ok(())
            })?;
        }
        Ok(())
    }
}
