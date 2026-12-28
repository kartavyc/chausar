//! A version change owns the installation until its final transaction. An operation with no
//! durable result is evidence for the owner, never a request to call that operation again.

use super::witness::Witness;
use super::{Do, Head, ItemKind, PartChange, Placed, Snapshot, lease, plan};
use crate::install::{InstallEvent, InstallMachine};
use chausar_kernel::{Code, Ctx, Error, NewEvent, Result, Secret, Tx, Vault, new_id};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[path = "action.rs"]
mod action;
#[path = "resolution.rs"]
mod resolution;
use resolution::{Resolution, Retry, WriteEvidence, correctable};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(super) enum Direction {
    Update,
    Rollback,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct Change {
    pub(super) direction: Direction,
    pub(super) target: Snapshot,
    pub(super) next: Vec<plan::Item>,
    pub(super) decisions: BTreeMap<String, Do>,
    pub(super) retirement: Option<PartChange>,
    pub(super) parts: Vec<PartChange>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub(super) struct Action {
    key: String,
    title: String,
    kind: ItemKind,
    id: Option<String>,
    operation: String,
    status: ActionStatus,
    error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    request: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    write: Option<WriteEvidence>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    resolved_by: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum ActionStatus {
    Unconfirmed,
    Recorded,
    Failed,
    ChangedSince,
    NotStarted,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct Journal {
    id: String,
    installation: String,
    from_state: String,
    head: String,
    pub(super) change: Change,
    pub(super) items: Vec<Placed>,
    watched: Vec<Witness>,
    actions: Vec<Action>,
    progress: Progress,
    finish_error: Option<String>,
    /// Length of the action log at the last fully completed part. Older journals lack this proof.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    checkpoint_actions: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    retry: Option<Retry>,
    /// Set only within the delegated write transaction. An unresolved intent always stays blocked.
    #[serde(default, skip_serializing_if = "is_false")]
    pending_write: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
enum Progress {
    BetweenParts,
    ApplyingPart,
    NeedsOwner {
        error: String,
        #[serde(default, skip_serializing_if = "is_false")]
        correctable: bool,
    },
}

fn is_false(value: &bool) -> bool {
    !value
}

#[derive(Debug, Serialize, JsonSchema)]
pub(super) struct Review {
    pub(super) fingerprint: String,
    direction: Direction,
    from_version: String,
    to_version: String,
    status: RecoveryStatus,
    pub(super) can_discard: bool,
    resolution: Option<Resolution>,
    actions: Vec<Action>,
    parts: Vec<PartChange>,
    error: Option<String>,
}

#[derive(Debug, PartialEq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum RecoveryStatus {
    CanContinue,
    NeedsOwner,
}

impl Review {
    pub(super) fn can_continue(&self) -> bool {
        self.status == RecoveryStatus::CanContinue
    }
}

impl Journal {
    pub(super) fn watch(c: &Ctx, old: &[Placed], next: &[plan::Item]) -> Result<Vec<Witness>> {
        let ws = c.workspace()?;
        c.read(|db| Witness::plan(db, ws, old, next))
    }

    pub(super) fn begin(c: &Ctx, head: &Head, change: Change, watched: Vec<Witness>) -> Result<Self> {
        let ws = c.workspace()?;
        let installation = &head.inst.id;
        c.write(|tx| {
            head.check(tx, ws)?;
            check_parts(tx, ws, &watched)?;
            advance(tx, ws, installation, InstallEvent::ChangeVersion, head.inst.updated_at)?;
            let locked = Head::read(tx, ws, installation)?;
            let journal = Self {
                id: new_id("change"),
                installation: installation.clone(),
                from_state: head.inst.state.clone(),
                head: locked.fingerprint(())?,
                change,
                items: vec![],
                watched,
                actions: vec![],
                progress: Progress::BetweenParts,
                finish_error: None,
                checkpoint_actions: Some(0),
                retry: None,
                pending_write: false,
            };
            tx.execute(
                "INSERT INTO market_install_changes(installation,workspace_id,id,body) VALUES (?1,?2,?3,?4)",
                params![installation, ws, journal.id, serde_json::to_string(&journal)?],
            )?;
            // The evidence travels with the workspace. Authority to continue the saved plan stays here.
            c.k.vault().put(tx, &journal.local_key(), &Secret::new(journal.binding(ws)?))?;
            tx.emit(NewEvent::new(ws, "playbooks", "changing", installation, json!({})))?;
            Ok(journal)
        })
    }

    pub(super) fn read(db: &Connection, ws: &str, installation: &str) -> Result<Option<Self>> {
        let stored: Option<(String, String)> = db
            .query_row(
                "SELECT id, body FROM market_install_changes WHERE installation=?1 AND workspace_id=?2",
                params![installation, ws],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let Some((id, body)) = stored else { return Ok(None) };
        let journal: Self = serde_json::from_str(&body)?;
        if journal.installation != installation || journal.id != id {
            return Err(lease::stale());
        }
        Ok(Some(journal))
    }

    pub(super) fn was_active(&self) -> bool {
        self.from_state == "active"
    }

    fn local_key(&self) -> String {
        format!("market:playbook-change:{}", self.id)
    }

    fn binding(&self, ws: &str) -> Result<String> {
        // The marker is written with the delegated operation. A crashed call retains its original
        // local binding for inspection, but the marker alone never authorizes re-dispatch.
        if self.pending_write {
            let mut intent = self.clone();
            intent.pending_write = false;
            return intent.binding(ws);
        }
        let value = serde_json::to_string(&(ws, self))?;
        Ok(crate::catalog::package::sha256(&value))
    }

    fn check_head(&self, db: &Connection, ws: &str) -> Result<Head> {
        let head = Head::read(db, ws, &self.installation)?;
        if head.inst.state != "changing" || head.fingerprint(())? != self.head {
            return Err(lease::stale());
        }
        Ok(head)
    }

    fn persist(&self, c: &Ctx, tx: &Tx, ws: &str) -> Result<()> {
        let n = tx.execute(
            "UPDATE market_install_changes SET body=?1 WHERE workspace_id=?2 AND installation=?3 AND id=?4",
            params![serde_json::to_string(self)?, ws, self.installation, self.id],
        )?;
        if n != 1 {
            return Err(lease::stale());
        }
        c.k.vault().put(tx, &self.local_key(), &Secret::new(self.binding(ws)?))
    }

    fn is_local(&self, c: &Ctx, db: &Connection, ws: &str) -> Result<bool> {
        let binding = self.binding(ws)?;
        Ok(c.k.vault().versioned_in(db, &self.local_key())?.is_some_and(|(s, _)| s.expose() == binding))
    }

    fn stored_body(&self, db: &Connection, ws: &str) -> Result<String> {
        db.query_row(
            "SELECT body FROM market_install_changes WHERE workspace_id=?1 AND installation=?2 AND id=?3",
            params![ws, self.installation, self.id],
            |r| r.get(0),
        )
        .optional()?
        .ok_or_else(lease::stale)
    }

    fn check_current(&self, c: &Ctx, db: &Connection, ws: &str) -> Result<Head> {
        if self.stored_body(db, ws)? != serde_json::to_string(self)? || !self.is_local(c, db, ws)? {
            return Err(lease::stale());
        }
        self.check_head(db, ws)
    }

    pub(super) fn checkpoint(&mut self, c: &Ctx, placed: Placed) -> Result<()> {
        let ws = c.workspace()?;
        *self = c.write(|tx| {
            self.check_current(c, tx, ws)?;
            check_parts(tx, ws, &self.watched)?;
            if self.retry.is_some() || self.ambiguous() {
                return Err(lease::stale());
            }
            let mut checkpoint = self.clone();
            checkpoint.items.push(placed);
            checkpoint.progress = Progress::BetweenParts;
            checkpoint.checkpoint_actions = Some(checkpoint.actions.len());
            checkpoint.persist(c, tx, ws)?;
            Ok(checkpoint)
        })?;
        Ok(())
    }

    pub(super) fn failed(&self, c: &Ctx, error: &Error) -> Result<bool> {
        let ws = c.workspace()?;
        // A failed validation with no committed owner transaction leaves nothing to undo.
        // An operation that wrote, timed out, or lost its result always needs a review.
        c.write(|tx| {
            let mut stopped = self.clone();
            if matches!(self.progress, Progress::ApplyingPart)
                && self.actions.last().is_some_and(|a| a.status == ActionStatus::Unconfirmed)
                && self.stored_body(tx, ws)? != serde_json::to_string(self)?
            {
                // Saving the result can fail after the delegated transaction has committed.
                // Preserve its exact marker and leave the incomplete result unconfirmed.
                stopped.pending_write = true;
            }
            let head = stopped.check_current(c, tx, ws)?;
            if matches!(error.code, Code::InvalidInput)
                && stopped.discardable(tx, ws)?
                && check_parts(tx, ws, &self.watched).is_ok()
            {
                tx.execute(
                    "UPDATE market_installations SET error=?1 WHERE id=?2 AND workspace_id=?3",
                    params![error.message, self.installation, ws],
                )?;
                self.close(tx, ws, head.inst.updated_at)?;
                return Ok(true);
            }
            stopped.progress =
                Progress::NeedsOwner { error: error.message.clone(), correctable: correctable(error.code) };
            stopped.persist(c, tx, ws)?;
            tx.emit(NewEvent::new(ws, "playbooks", "change_needs_review", &self.installation, json!({})))?;
            Ok(false)
        })
    }

    fn wrote(&self, db: &Connection, ws: &str) -> Result<bool> {
        Ok(db.query_row(
            "SELECT wrote FROM market_install_changes WHERE installation=?1 AND workspace_id=?2 AND id=?3",
            params![self.installation, ws, self.id],
            |r| r.get(0),
        )?)
    }

    fn ambiguous(&self) -> bool {
        self.pending_write || self.actions.iter().any(|a| a.status == ActionStatus::Unconfirmed)
    }

    fn discardable(&self, db: &Connection, ws: &str) -> Result<bool> {
        Ok(!self.ambiguous()
            && self.actions.iter().all(|a| a.write == Some(WriteEvidence::Unwritten))
            && !self.wrote(db, ws)?)
    }

    pub(super) fn review(&self, c: &Ctx, db: &Connection, ws: &str) -> Result<Review> {
        let head = Head::read(db, ws, &self.installation)?;
        let mut actions = self.actions.clone();
        if self.pending_write
            && let Some(action) = actions.last_mut()
        {
            action.write = Some(WriteEvidence::Committed);
        }
        let mut seen = vec![];
        let mut changed = false;
        for w in &self.watched {
            if !w.same(db, ws)? {
                changed = true;
                if !seen.contains(&w.part.key) {
                    seen.push(w.part.key.clone());
                    actions.push(Action {
                        key: w.part.key.clone(),
                        title: w.part.title.clone(),
                        kind: w.part.kind,
                        id: Some(w.part.id.clone()),
                        operation: String::new(),
                        status: ActionStatus::ChangedSince,
                        error: None,
                        request: None,
                        write: None,
                        resolved_by: None,
                    });
                }
            }
        }
        let completed = |key: &str| self.items.iter().any(|p| p.item.key == key);
        let old = super::run::items_of(&head.inst);
        let drops = old.iter().map(|p| &p.item).filter(|p| !self.change.next.iter().any(|n| n.key == p.key));
        for item in self.change.next.iter().chain(drops) {
            if !completed(&item.key) && !self.actions.iter().any(|a| a.key == item.key) {
                actions.push(Action {
                    key: item.key.clone(),
                    title: item.title.clone(),
                    kind: item.kind,
                    id: None,
                    operation: String::new(),
                    status: ActionStatus::NotStarted,
                    error: None,
                    request: None,
                    write: None,
                    resolved_by: None,
                });
            }
        }
        let local = self.is_local(c, db, ws)?;
        let same_head = self.check_head(db, ws).is_ok();
        let wrote = self.wrote(db, ws)?;
        let verified = local && same_head && !changed && !self.ambiguous();
        let resolution = if verified { self.resolution(&old) } else { None };
        let can_continue = verified
            && self.retry.is_none()
            && resolution.is_none()
            && self.finish_error.is_none()
            && matches!(self.progress, Progress::BetweenParts);
        let error = match (&self.progress, local) {
            (_, false) => {
                Some("The original review is available only on the engine where this change started.".into())
            }
            (Progress::NeedsOwner { error, .. }, _) => Some(error.clone()),
            _ => self.finish_error.clone(),
        };
        Ok(Review {
            fingerprint: head.fingerprint((self, local, wrote, &actions, &resolution))?,
            direction: self.change.direction,
            from_version: head.inst.version,
            to_version: self.change.target.version.clone(),
            status: if can_continue { RecoveryStatus::CanContinue } else { RecoveryStatus::NeedsOwner },
            can_discard: local && same_head && self.discardable(db, ws)?,
            resolution,
            actions,
            error,
            parts: self.change.parts.clone(),
        })
    }

    pub(super) fn finish(
        &self,
        c: &Ctx,
        tx: &Tx,
        ws: &str,
        apply: impl FnOnce(&Tx, &Head) -> Result<()>,
    ) -> Result<()> {
        let head = self.check_current(c, tx, ws)?;
        check_parts(tx, ws, &self.watched)?;
        let old = super::run::items_of(&head.inst);
        let expected = self.change.next.len()
            + old.iter().filter(|p| !self.change.next.iter().any(|i| i.key == p.item.key)).count();
        if !matches!(self.progress, Progress::BetweenParts)
            || self.retry.is_some()
            || self.ambiguous()
            || self.items.len() != expected
        {
            return Err(lease::stale());
        }
        apply(tx, &head)?;
        self.close(tx, ws, head.inst.updated_at)
    }

    pub(super) fn finish_failed(&mut self, c: &Ctx, error: &Error) -> Result<()> {
        let ws = c.workspace()?;
        *self = c.write(|tx| {
            self.check_current(c, tx, ws)?;
            let mut stopped = self.clone();
            stopped.finish_error = Some(error.message.clone());
            stopped.persist(c, tx, ws)?;
            tx.emit(NewEvent::new(ws, "playbooks", "change_needs_review", &self.installation, json!({})))?;
            Ok(stopped)
        })?;
        Ok(())
    }

    fn close(&self, tx: &Tx, ws: &str, revision: i64) -> Result<()> {
        let event = match &*self.from_state {
            "installed" => InstallEvent::FinishInstalled,
            "active" => InstallEvent::FinishActive,
            "paused" => InstallEvent::FinishPaused,
            _ => return Err(lease::stale()),
        };
        advance(tx, ws, &self.installation, event, revision)?;
        let n = tx.execute(
            "DELETE FROM market_install_changes WHERE installation=?1 AND workspace_id=?2 AND id=?3",
            params![self.installation, ws, self.id],
        )?;
        if n != 1 {
            return Err(lease::stale());
        }
        Vault::remove_named(tx, &self.local_key())?;
        tx.emit(NewEvent::new(ws, "playbooks", "change_finished", &self.installation, json!({})))?;
        Ok(())
    }
}

fn check_parts(db: &Connection, ws: &str, watched: &[Witness]) -> Result<()> {
    for w in watched {
        if !w.same(db, ws)? {
            return Err(lease::stale());
        }
    }
    Ok(())
}

fn advance(tx: &Tx, ws: &str, id: &str, event: InstallEvent, revision: i64) -> Result<()> {
    tx.advance::<InstallMachine>(id, event, None)?;
    tx.execute(
        "UPDATE market_installations SET updated_at=max(updated_at,?1) WHERE id=?2 AND workspace_id=?3",
        params![revision.saturating_add(1), id, ws],
    )?;
    Ok(())
}

#[cfg(test)]
#[path = "journal_tests.rs"]
mod tests;
