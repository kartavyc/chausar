//! Retire work pinned to the fee workflows that predate the reviewed bind.

use super::{ItemKind, PartChange, Placed};
use crate::{format::Playbook, job_search_fee, store::Installation};
use chausar_business::objects::{self, Managed, Source};
use chausar_kernel::approval::{ApprovalEvent, ApprovalMachine};
use chausar_kernel::{Result, Tx};
use chausar_outreach::sequence::{self, Ended};
use chausar_workflows::def::Definition;
use chausar_workflows::engine::{jobs, store};
use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};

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
        if matches!(self, Self::FeeLetter) && uses_bound_quote(definition) {
            return false;
        }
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

fn uses_bound_quote(definition: &Definition) -> bool {
    // The reviewed workflow still reads the price to decide whether to continue.
    // The letter itself must use the quote that binds the amount and exact wording.
    let Some(send) = definition.node("fee_send") else { return false };
    if send.config.get("tool").and_then(Value::as_str) != Some("outreach.start") {
        return false;
    }
    let Some(input) = send.config.get("input") else { return false };
    let Some([letter]) = input["steps"].as_array().map(Vec::as_slice) else { return false };
    let Some(guards) = letter["only_while"].as_array() else { return false };
    let Some(quote) = reference(&letter["text"])
        .and_then(|path| path.strip_prefix("nodes.")?.strip_suffix(".output.body"))
        .and_then(|id| definition.node(id))
    else {
        return false;
    };
    let version = format!("nodes.{}.output.version", quote.id);
    quote.kind.is_tool()
        && quote.config.get("tool").and_then(Value::as_str) == Some(job_search_fee::QUOTE)
        && guards.iter().any(|g| g["field"] == "asked" && g["is"] == "fee")
        && guards
            .iter()
            .any(|g| g["field"] == "asked_version" && reference(&g["is"]) == Some(version.as_str()))
}

fn reference(value: &Value) -> Option<&str> {
    Some(value.as_str()?.trim().strip_prefix("{{")?.strip_suffix("}}")?.trim())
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
        "SELECT o.id, o.about_id, r.hash, r.id, s.iter FROM workflow_runs r
         JOIN workflow_steps s ON s.run_id=r.id AND s.workspace_id=r.workspace_id AND s.node_id='fee_send'
         JOIN outreach_sequences o ON o.id=s.output->>'$.id' AND o.workspace_id=r.workspace_id
         JOIN outreach_steps letter ON letter.sequence_id=o.id AND letter.workspace_id=o.workspace_id AND letter.n=1
         WHERE r.workspace_id=?1 AND r.workflow_id=?2 AND o.created_by='workflow:'||?2
           AND s.state='done' AND s.pinned=0 AND s.input->>'$.tool'='outreach.start'
           AND s.input->>'$.input.about.type'='js_client' AND s.input->>'$.input.about.id'=o.about_id
           AND s.output->>'$.existing'=0
           AND o.about_type='js_client' AND o.purpose='service' AND o.approval='each'
           AND o.state IN ('needs_approval','active','paused','attention')
           AND letter.state IN ('draft','approved') AND letter.sending_at IS NULL
           AND letter.sent_at IS NULL AND letter.message_id IS NULL AND letter.receipt_id IS NULL
           AND NOT EXISTS(SELECT 1 FROM outreach_steps other WHERE other.sequence_id=o.id AND other.n<>1)",
    )?;
    let letters = q
        .query_map(params![ws, workflow], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (letter, record, hash, run, iter) in letters {
        if Workflow::FeeLetter.legacy(&store::definition(tx, &hash)?) {
            sequence::end(tx, &letter, Ended::ByHand, REASON)?;
            clear_unsent_question(tx, ws, workflow, &letter, &record, &run, &iter)?;
        }
    }
    Ok(())
}

fn clear_unsent_question(
    tx: &Tx,
    ws: &str,
    workflow: &str,
    letter: &str,
    record: &str,
    run: &str,
    iter: &str,
) -> Result<()> {
    // The old workflow did not store the sequence ID on the file. Its real `asked` write and
    // the record history must identify the same question. A later edit to the question wins,
    // including one that put the same values back.
    let version: Option<u32> = tx
        .query_row(
            "SELECT o.version FROM objects o
         JOIN workflow_steps s ON s.workspace_id=o.workspace_id AND s.run_id=?5 AND s.iter=?6
         JOIN object_changes mark ON mark.workspace_id=o.workspace_id AND mark.object_id=o.id
           AND mark.version=s.output->>'$.version' AND mark.kind='updated' AND mark.actor='workflow:'||?4
           AND mark.at BETWEEN s.started_at AND s.finished_at
         WHERE o.workspace_id=?1 AND o.id=?2 AND o.type='js_client'
           AND o.archived_at IS NULL AND o.merged_into IS NULL
           AND o.fields->>'$.asked'='fee'
           AND (nullif(o.fields->>'$.asked_sequence','') IS NULL OR o.fields->>'$.asked_sequence'=?3)
           AND s.node_id='asked' AND s.state='done' AND s.pinned=0
           AND s.input->>'$.tool'='objects.update' AND s.input->>'$.input.id'=o.id
           AND s.input->>'$.input.fields.asked'='fee' AND s.output->>'$.id'=o.id
           AND mark.changes->>'$.asked.to'='fee'
           AND o.fields->>'$.asked_on'=s.input->>'$.input.fields.asked_on'
           AND o.fields->>'$.asked_on'=s.output->>'$.fields.asked_on'
           AND NOT EXISTS(SELECT 1 FROM object_changes later WHERE later.workspace_id=o.workspace_id
             AND later.object_id=o.id AND (later.kind='forgotten' OR (later.version>mark.version AND (
               later.kind IN ('archived','restored','merged','unmerged') OR EXISTS(
                 SELECT 1 FROM json_each(later.changes) field
                 WHERE field.key IN ('asked','asked_on','asked_about','asked_version','asked_sequence',
                   'asked_message_version','fee_words','fee_agreed_on','customer','candidate','ref','email',
                   'service_email_confirmed'))))))
           AND NOT EXISTS(SELECT 1 FROM workflow_steps other
             WHERE other.workspace_id=s.workspace_id AND other.id<>s.id AND other.node_id='asked'
               AND other.output->>'$.id'=o.id AND other.output->>'$.version'=mark.version)",
            params![ws, record, letter, workflow, run, iter],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(version) = version {
        let current = objects::load(tx, ws, record)?;
        let mut changes = serde_json::Map::from_iter([("asked".into(), json!("nothing"))]);
        for key in ["asked_on", "asked_about", "asked_version", "asked_sequence", "asked_message_version"] {
            if current.fields.contains_key(key) {
                changes.insert(key.into(), Value::Null);
            }
        }
        let source = Source { source: Some(format!("playbook:{PLAYBOOK}")) };
        objects::patch(tx, ws, record, changes, Some(version), &source, Managed::No)?;
    }
    Ok(())
}
