//! Retire work pinned to the fee workflows that predate the reviewed bind.

use super::{ItemKind, PartChange, Placed};
use crate::{format::Playbook, store::Installation};
use chausar_kernel::approval::{ApprovalEvent, ApprovalMachine};
use chausar_kernel::{Result, Tx};
use chausar_outreach::sequence::{self, Ended};
use chausar_workflows::def::Definition;
use chausar_workflows::engine::{jobs, store};
use rusqlite::params;

const PLAYBOOK: &str = "job-search-service";
const REASON: &str = "The playbook update stopped this old fee workflow.";
const REVIEW: &str = "Open runs of the old fee letter and candidate reply workflows will stop. Their pending questions and fee drafts that have yet to start sending will be cancelled. Review any waiting replies in your desk mailbox. For a new agreement, send the fee again with the updated workflow.";

#[derive(Clone, Copy)]
enum Workflow {
    FeeLetter,
    CandidateReplies,
}

impl Workflow {
    fn legacy(self, definition: &Definition) -> bool {
        definition.nodes.iter().any(|node| {
            let config = &node.config;
            let input = config.get("input");
            match (self, config.get("tool").and_then(|v| v.as_str())) {
                (Self::FeeLetter, Some("careers.terms_say")) => input.is_some_and(|v| v["term"] == "price"),
                (Self::CandidateReplies, Some("objects.update")) => {
                    input.is_some_and(|v| v["fields"].get("fee_agreed_on").is_some())
                }
                _ => false,
            }
        })
    }
}

pub(super) struct Retirement<'a>(Vec<(Workflow, &'a str)>);

pub(super) fn on_update<'a>(inst: &Installation, pb: &Playbook, old: &'a [Placed]) -> Retirement<'a> {
    if inst.kind != "playbook"
        || inst.ref_id != PLAYBOOK
        || inst.version != "1.0.0"
        || pb.manifest.id != PLAYBOOK
        || !crate::catalog::package::newer(&pb.manifest.version, "1.0.0")
    {
        return Retirement(vec![]);
    }
    Retirement(
        old.iter()
            .filter_map(|p| {
                let workflow = match p.item.key.as_str() {
                    "workflow:say-the-fee" => Workflow::FeeLetter,
                    "workflow:client-replies" => Workflow::CandidateReplies,
                    _ => return None,
                };
                Some((workflow, p.id.as_deref()?))
            })
            .collect(),
    )
}

impl Retirement<'_> {
    pub(super) fn review(&self) -> Option<PartChange> {
        (!self.0.is_empty()).then(|| PartChange {
            key: "legacy-fee-runs".into(),
            kind: ItemKind::Workflow,
            title: "Open work from the old fee workflows".into(),
            what: "stops".into(),
            says: REVIEW.into(),
        })
    }

    pub(super) fn apply(&self, tx: &Tx, ws: &str) -> Result<()> {
        for &(workflow, id) in &self.0 {
            let mut q = tx.prepare_cached(
                "SELECT id, hash FROM workflow_runs
                 WHERE workspace_id=?1 AND workflow_id=?2 AND state NOT IN ('done','cancelled')",
            )?;
            let runs = q
                .query_map(params![ws, id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            for (run, hash) in runs {
                if workflow.legacy(&store::definition(tx, &hash)?) {
                    jobs::touch_in(tx, &run, |f| f.cancel(REASON))?;
                    withdraw(tx, ws, &run)?;
                }
            }
            if matches!(workflow, Workflow::FeeLetter) {
                stop_unsent_letters(tx, ws, id)?;
            }
        }
        Ok(())
    }
}

/// A request may already exist before the step records its wait.
fn withdraw(tx: &Tx, ws: &str, run: &str) -> Result<()> {
    let mut q = tx.prepare_cached(
        "SELECT id FROM approvals WHERE workspace_id=?1 AND state='pending'
           AND actor->>'$.kind'='workflow' AND actor->>'$.run_id'=?2",
    )?;
    let pending =
        q.query_map(params![ws, run], |r| r.get::<_, String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
    for id in pending {
        tx.advance::<ApprovalMachine>(&id, ApprovalEvent::Withdraw, Some(REASON))?;
        tx.wake_jobs(&format!("approval:{id}"))?;
    }
    Ok(())
}

/// Even a finished run can have a fee draft waiting in Outreach. Use its saved step result
/// to find the draft. Once sending began, keep tracking the outcome in Outreach.
fn stop_unsent_letters(tx: &Tx, ws: &str, workflow: &str) -> Result<()> {
    let mut q = tx.prepare_cached(
        "SELECT DISTINCT o.id, r.hash FROM workflow_runs r
         JOIN workflow_steps s ON s.run_id=r.id AND s.node_id='fee_send'
         JOIN outreach_sequences o ON o.id=s.output->>'$.id' AND o.workspace_id=r.workspace_id
         JOIN outreach_steps letter ON letter.sequence_id=o.id AND letter.n=1
         WHERE r.workspace_id=?1 AND r.workflow_id=?2 AND o.created_by='workflow:'||?2
           AND o.about_type='js_client' AND letter.state IN ('draft','approved')
           AND letter.sending_at IS NULL",
    )?;
    let letters = q
        .query_map(params![ws, workflow], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (letter, hash) in letters {
        if Workflow::FeeLetter.legacy(&store::definition(tx, &hash)?) {
            sequence::end(tx, &letter, Ended::ByHand, REASON)?;
        }
    }
    Ok(())
}
