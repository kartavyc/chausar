//! Authorize one fresh review of a stopped change. The frozen plan and its witnesses stay intact.

use super::super::RecoverInput;
use super::{Action, ActionStatus, Head, Journal, Placed, Progress, lease, plan};
use chausar_kernel::{Code, Ctx, Error, NewEvent, Result, Tx};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(super) enum WriteEvidence {
    Committed,
    Unwritten,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct Retry {
    key: String,
    operation: String,
    request: String,
}

impl Retry {
    pub(super) fn matches(&self, item: &plan::Item, op: &str, request: &str) -> bool {
        self.key == item.key && self.operation == op && self.request == request
    }
}

#[derive(Debug, Clone, Copy, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Kind {
    VerifiedPrefix,
    UnwrittenStep,
}

#[derive(Debug, Serialize, JsonSchema)]
pub(super) struct Resolution {
    kind: Kind,
    part: Option<String>,
    operation: Option<String>,
    /// Identifies the failed attempt for the journal and the audit event.
    #[serde(skip)]
    attempt: Option<usize>,
}

impl Journal {
    pub(super) fn resolution(&self, old: &[Placed]) -> Option<Resolution> {
        // Older journals can attest to completed parts and their returned results. They cannot
        // attest to a failed attempt after a prior write, so every old action must be checkpointed.
        let legacy = self.checkpoint_actions.is_none();
        let boundary = self.checkpoint_actions.unwrap_or(self.actions.len());
        let (prefix, suffix) = self.actions.split_at_checked(boundary)?;
        let retired = |a: &Action| a.write == Some(WriteEvidence::Unwritten) && a.resolved_by.is_some();
        if !prefix.iter().all(|a| {
            self.items.iter().any(|p| p.item.key == a.key && p.item.kind == a.kind)
                && ((a.status == ActionStatus::Recorded
                    && (legacy || a.write == Some(WriteEvidence::Committed)))
                    || retired(a))
        }) {
            return None;
        }
        let mut planned =
            self.change.next.iter().chain(
                old.iter().map(|p| &p.item).filter(|p| !self.change.next.iter().any(|n| n.key == p.key)),
            );
        for p in &self.items {
            let i = planned.next()?;
            if (i.key.as_str(), i.kind) != (p.item.key.as_str(), p.item.kind) {
                return None;
            }
        }
        let next = planned.next();
        if let Some((offset, a)) = suffix.iter().enumerate().find(|(_, a)| !retired(a)) {
            return (offset + 1 == suffix.len()
                && next.is_some_and(|p| p.key == a.key && p.kind == a.kind)
                && a.status == ActionStatus::Failed
                && a.write == Some(WriteEvidence::Unwritten)
                && a.request.is_some()
                && can_prove_unwritten(&a.operation))
            .then(|| Resolution {
                kind: Kind::UnwrittenStep,
                part: Some(a.key.clone()),
                operation: Some(a.operation.clone()),
                attempt: Some(boundary + offset),
            });
        }
        if let Some(retry) = &self.retry {
            // The owner accepted a retry, but the engine stopped before starting that intent.
            let offset = suffix.len().checked_sub(1)?;
            let a = &suffix[offset];
            if next.is_some_and(|p| p.key == a.key && p.kind == a.kind)
                && a.request.as_ref() == Some(&retry.request)
                && a.key == retry.key
                && a.operation == retry.operation
            {
                return Some(Resolution {
                    kind: Kind::UnwrittenStep,
                    part: Some(a.key.clone()),
                    operation: Some(a.operation.clone()),
                    attempt: Some(boundary + offset),
                });
            }
            return None;
        }
        let stopped = matches!(self.progress, Progress::NeedsOwner { correctable: true, .. })
            || (legacy && !self.items.is_empty() && matches!(self.progress, Progress::NeedsOwner { .. }));
        (stopped || (next.is_none() && self.finish_error.is_some())).then(|| Resolution {
            kind: Kind::VerifiedPrefix,
            part: next.map(|p| p.key.clone()),
            operation: None,
            attempt: None,
        })
    }

    pub(in super::super) fn recover(c: &Ctx, ws: &str, input: &RecoverInput) -> Result<(Head, Self)> {
        c.write(|tx| {
            let mut journal = Self::read(tx, ws, &input.installation)?.ok_or_else(lease::stale)?;
            let review = journal.review(c, tx, ws)?;
            if review.fingerprint != input.fingerprint {
                return Err(lease::stale());
            }
            let head = journal.check_current(c, tx, ws)?;
            match (input.discard, input.resolve, review.resolution.as_ref()) {
                (true, false, _) if review.can_discard => journal.close(tx, ws, head.inst.updated_at)?,
                (false, true, Some(resolution)) => journal.accept(c, tx, ws, &review.fingerprint, resolution)?,
                (false, false, _) if review.can_continue() => {}
                _ => {
                    return Err(Error::conflict("This version change needs you to check its parts.").recovery(
                        "Open the recovery review and check the listed operations before changing those parts.",
                    ));
                }
            }
            Ok((head, journal))
        })
    }

    fn accept(
        &mut self,
        c: &Ctx,
        tx: &Tx,
        ws: &str,
        fingerprint: &str,
        resolution: &Resolution,
    ) -> Result<()> {
        let request = if let Some(index) = resolution.attempt {
            let a = &mut self.actions[index];
            let request = a.request.clone().ok_or_else(lease::stale)?;
            a.resolved_by = Some(fingerprint.into());
            self.retry =
                Some(Retry { key: a.key.clone(), operation: a.operation.clone(), request: request.clone() });
            Some(request)
        } else {
            None
        };
        self.progress = Progress::BetweenParts;
        self.finish_error = None;
        self.persist(c, tx, ws)?;
        // The event outlives the journal without copying package text, answers or operation inputs.
        tx.emit(NewEvent::new(
            ws,
            "playbooks",
            "change_resolution_accepted",
            &self.installation,
            json!({
                "change": self.id,
                "direction": self.change.direction,
                "version": self.change.target.version,
                "fingerprint": fingerprint,
                "resolution": resolution,
                "completed_parts": self.items.len(),
                "checkpoint_actions": self.checkpoint_actions,
                "attempt": resolution.attempt,
                "request_digest": request,
            }),
        ))?;
        Ok(())
    }
}

pub(super) fn correctable(code: Code) -> bool {
    matches!(
        code,
        Code::InvalidInput
            | Code::NotFound
            | Code::Conflict
            | Code::NotAllowedNow
            | Code::Denied
            | Code::AuthRequired
            | Code::Missing
            | Code::Unavailable
    )
}

/// These implementations keep their effects in the guarded database writes. In particular, an
/// agent settings edit can interact with an open program, so absence of a write is insufficient.
pub(super) fn can_prove_unwritten(op: &str) -> bool {
    matches!(
        op,
        "objects.type_save"
            | "skills.save"
            | "skills.accept"
            | "skills.remove"
            | "agents.create"
            | "agents.pause"
            | "agents.archive"
            | "workflows.save"
            | "workflows.publish"
            | "workflows.pause"
            | "workflows.archive"
            | "routines.save"
            | "routines.resume"
            | "routines.pause"
            | "routines.remove"
            | "dashboards.save"
            | "dashboards.archive"
            | "permissions.save"
            | "permissions.remove"
    )
}
