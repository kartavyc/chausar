//! Record and fence one delegated operation in the installation change journal.

use super::super::{run, witness::Part};
use super::resolution::can_prove_unwritten;
use super::{
    Action, ActionStatus, Head, ItemKind, Journal, Progress, Witness, WriteEvidence, check_parts,
    correctable, lease, plan,
};
use chausar_kernel::{Ctx, Error, Result};
use rusqlite::params;
use serde_json::Value;

#[derive(Clone)]
pub(super) struct Receipt {
    intent: String,
    written: String,
}

impl Journal {
    /// Called before each owner operation, including switches and removals. The write check runs
    /// on the delegated transaction's connection, so another editor cannot slip in after the check.
    pub(in super::super) async fn call(
        &mut self,
        c: &Ctx,
        item: &plan::Item,
        op: &str,
        input: Value,
        id: Option<&str>,
    ) -> Result<Value> {
        let ws = c.workspace()?;
        if !can_call(item.kind, op) || c.k.ops().get(op).is_none() {
            return Err(Error::conflict("The saved playbook change names an unexpected operation."));
        }
        let digest = crate::catalog::package::sha256(&serde_json::to_string(&(id, &input))?);
        self.start_action(c, item, op, id, digest)?;

        let (guarded, receipt) = self.guarded(c, ws)?;
        let result = guarded.call(op, input).await;
        *self = c.write(|tx| {
            self.check_head(tx, ws)?;
            let body = self.stored_body(tx, ws)?;
            let wrote = body == receipt.written;
            if (!wrote && body != receipt.intent) || !self.is_local(c, tx, ws)? {
                return Err(lease::stale());
            }
            let mut settled = self.clone();
            let action = settled.actions.last_mut().expect("just recorded");
            if wrote {
                action.write = Some(WriteEvidence::Committed);
            }
            match &result {
                Ok(out) => {
                    action.id = id.map(str::to_owned).or_else(|| run::id_in(out));
                    action.status = ActionStatus::Recorded;
                }
                Err(e) => {
                    if !wrote && correctable(e.code) && can_prove_unwritten(op) {
                        action.status = ActionStatus::Failed;
                        action.write = Some(WriteEvidence::Unwritten);
                    }
                    action.error = Some(e.message.clone());
                }
            }
            let target = action.id.as_deref().map(|id| Part::id(item, id));
            if result.is_ok() {
                for w in settled.watched.iter_mut().filter(|w| w.part.key == item.key) {
                    *w = Witness::read(tx, ws, w.part.clone())?;
                }
                if let Some(p) = target.filter(|p| !settled.watched.iter().any(|w| &w.part == p)) {
                    settled.watched.push(Witness::read(tx, ws, p)?);
                }
            }
            settled.persist(c, tx, ws)?;
            Ok(settled)
        })?;
        result
    }

    pub(super) fn guarded(&self, c: &Ctx, ws: &str) -> Result<(Ctx, Receipt)> {
        let expected = self.watched.clone();
        let head = self.head.clone();
        let (change, installation, ws_check) = (self.id.clone(), self.installation.clone(), ws.to_string());
        let mut marked = self.clone();
        marked.pending_write = true;
        let receipt =
            Receipt { intent: serde_json::to_string(self)?, written: serde_json::to_string(&marked)? };
        let mark = receipt.clone();
        let local_key = self.local_key();
        let binding = self.binding(ws)?;
        let k = c.k.clone();
        let guarded = c.clone().without_optional_fetches().with_write_check(move |db| {
            if Head::read(db, &ws_check, &installation)?.fingerprint(())? != head {
                return Err(lease::stale());
            }
            check_parts(db, &ws_check, &expected)?;
            if !k.vault().versioned_in(db, &local_key)?.is_some_and(|(s, _)| s.expose() == binding) {
                return Err(lease::stale());
            }
            // Match the exact intent as well as the lease. A late write from an earlier attempt
            // cannot commit after its result was recorded or after the owner reviewed a retry.
            let n = db.execute(
                "UPDATE market_install_changes SET wrote=1, body=?4
                 WHERE workspace_id=?1 AND installation=?2 AND id=?3 AND body IN (?4,?5)",
                params![ws_check, installation, change, mark.written, mark.intent],
            )?;
            if n != 1 {
                return Err(lease::stale());
            }
            Ok(())
        });
        Ok((guarded, receipt))
    }

    pub(super) fn start_action(
        &mut self,
        c: &Ctx,
        item: &plan::Item,
        op: &str,
        id: Option<&str>,
        digest: String,
    ) -> Result<()> {
        let ws = c.workspace()?;
        *self = c.write(|tx| {
            self.check_current(c, tx, ws)?;
            check_parts(tx, ws, &self.watched)?;
            let mut intent = self.clone();
            if let Some(retry) = intent.retry.take()
                && !retry.matches(item, op, &digest)
            {
                return Err(lease::stale());
            }
            intent.progress = Progress::ApplyingPart;
            intent.actions.push(Action {
                key: item.key.clone(),
                title: item.title.clone(),
                kind: item.kind,
                id: id.map(str::to_owned).or_else(|| Part::name(item).map(|p| p.id)),
                operation: op.into(),
                status: ActionStatus::Unconfirmed,
                error: None,
                request: Some(digest),
                write: None,
                resolved_by: None,
            });
            intent.persist(c, tx, ws)?;
            Ok(intent)
        })?;
        Ok(())
    }
}

fn can_call(kind: ItemKind, op: &str) -> bool {
    match kind {
        ItemKind::ObjectType => op == "objects.type_save",
        ItemKind::Skill => matches!(op, "skills.save" | "skills.accept" | "skills.remove"),
        ItemKind::Agent => {
            matches!(op, "agents.create" | "agents.update" | "agents.pause" | "agents.archive")
        }
        ItemKind::Workflow => {
            matches!(op, "workflows.save" | "workflows.publish" | "workflows.pause" | "workflows.archive")
        }
        ItemKind::Routine => {
            matches!(op, "routines.save" | "routines.resume" | "routines.pause" | "routines.remove")
        }
        ItemKind::Dashboard => matches!(op, "dashboards.save" | "dashboards.archive"),
        ItemKind::Permission => matches!(op, "permissions.save" | "permissions.remove"),
    }
}
