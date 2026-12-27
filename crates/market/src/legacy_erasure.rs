//! Older erasures archived the Desk file when the same person had an issued invoice.

use crate::forget_client;
use chausar_kernel::approval::request_digest;
use chausar_kernel::forget::GONE;
use chausar_kernel::{Actor, Code, Ctx, Effect, Error, Facts, NewEvent, Op, Result, Setup, Tx};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "FinishDepartingClientErasure")]
struct Input {
    /// The archived job search Desk record.
    record: String,
}

#[derive(Serialize, JsonSchema)]
struct Cleanup {
    removed: bool,
}

fn unproven() -> Error {
    Error::conflict("This Desk record could not be matched to a completed erasure and its issued invoice.")
        .recovery("Review the original erasure approval and the issued invoice in this workspace. If the records still disagree, review the remaining data with the workspace owner before removing it.")
}

fn legacy_archive(db: &Connection, ws: &str, id: &str) -> Result<bool> {
    // The old write removed the candidate and billing links, stripped these fields, and replaced
    // the history with a single entry. A later edit or link needs separate review.
    let legacy = db
        .query_row(
            "SELECT o.type='js_client' AND o.state IS 'leaving' AND o.archived_at IS NOT NULL
              AND o.origin IS NULL AND o.lineage='{}' AND o.project_key IS NULL AND o.merged_into IS NULL
              AND json_type(o.fields)='object'
              AND NOT EXISTS (SELECT 1 FROM json_each(o.fields) WHERE key NOT IN ('name','tax_id','region'))
              AND 1=(SELECT count(*) FROM object_changes WHERE workspace_id=?1 AND object_id=?2)
              AND EXISTS (SELECT 1 FROM object_changes h WHERE h.workspace_id=?1 AND h.object_id=?2
                          AND h.version=o.version AND h.at=o.updated_at AND h.kind='forgotten'
                          AND h.source='privacy.forget' AND h.changes='{}')
              AND NOT EXISTS (SELECT 1 FROM object_links WHERE workspace_id=?1 AND (from_id=?2 OR to_id=?2))
         FROM objects o WHERE o.workspace_id=?1 AND o.id=?2",
            params![ws, id],
            |row| row.get::<_, bool>(0),
        )
        .optional()?;
    match legacy {
        None => Ok(false),
        Some(true) => Ok(true),
        Some(false) => Err(unproven()),
    }
}

fn approved(db: &Connection, ws: &str, id: &str) -> Result<bool> {
    // The Desk archive and candidate tombstone were written in the same transaction as the
    // privacy event. The bill still connects an installation to the Desk ID and the actual invoice.
    // Those facts locate possible approvals. Only the exact approval fingerprint proves the pair.
    let mut rows = db.prepare(
        "SELECT DISTINCT a.id, a.actor, a.input, a.digest, c.id, e.actor
         FROM objects desk
         JOIN events e ON e.workspace_id=desk.workspace_id AND e.at=desk.archived_at
              AND e.topic='privacy' AND e.kind='forgotten'
         JOIN careers_candidates c ON c.workspace_id=e.workspace_id AND c.id=e.entity_id
              AND c.state='closed' AND c.name='Erased' AND c.close_reason='erased'
              AND c.phone IS NULL AND c.email IS NULL AND c.record_id IS NULL
         JOIN careers_tombstones t ON t.workspace_id=c.workspace_id AND t.ref=c.ref AND t.deleted_at=e.at
         JOIN market_bills b ON b.workspace_id=desk.workspace_id AND b.record=desk.id AND b.created_at<=e.at
         JOIN market_installations i ON i.workspace_id=b.workspace_id AND i.id=b.installation
              AND i.kind='playbook' AND i.ref_id='job-search-service'
         JOIN objects inv ON inv.workspace_id=b.workspace_id AND inv.id=b.invoice AND inv.type='invoice'
              AND inv.state IN ('issued','part_paid','paid','void') AND inv.fields ->> '$.number' <> ''
         JOIN objects buyer ON buyer.workspace_id=inv.workspace_id AND buyer.type='customer'
              AND buyer.id=inv.fields ->> '$.customer'
         JOIN approvals a ON a.workspace_id=e.workspace_id AND a.tool=?3 AND a.state='done'
              AND a.effect='delete' AND a.created_at<=e.at AND a.updated_at>=e.at
              AND a.input ->> '$.installation'=b.installation
         WHERE desk.workspace_id=?1 AND desk.id=?2",
    )?;
    let mut rows = rows.query(params![ws, id, forget_client::TOOL])?;
    let mut matched = false;
    while let Some(row) = rows.next()? {
        let actor: String = row.get(1)?;
        let candidate: String = row.get(4)?;
        let event_actor: String = row.get(5)?;
        let mut input: Value = serde_json::from_str(&row.get::<_, String>(2)?)?;
        if serde_json::from_str::<Actor>(&actor)?.to_string() != event_actor
            || !input.as_object().is_some_and(|fields| fields.len() == 3)
        {
            continue;
        }
        // Scrubbing preserves the keys and their order. Fill in just the IDs redacted there,
        // using the scoped evidence above, then compare with the originally approved request.
        let mut restore = |key: &str, expected: &str| {
            if matches!(input[key].as_str(), Some(GONE)) || input[key].as_str() == Some(expected) {
                input[key] = json!(expected);
                return true;
            }
            false
        };
        if restore("record", id)
            && restore("candidate", &candidate)
            && request_digest(ws, &actor, forget_client::TOOL, &input) == row.get::<_, String>(3)?
        {
            if matched {
                return Ok(false);
            }
            matched = true;
        }
    }
    Ok(matched)
}

fn remove(tx: &Tx, ws: &str, id: &str) -> Result<()> {
    tx.execute(
        "DELETE FROM objects_fts WHERE rowid=(SELECT seq FROM objects WHERE workspace_id=? AND id=?)",
        params![ws, id],
    )?;
    tx.execute("DELETE FROM object_changes WHERE workspace_id=? AND object_id=?", params![ws, id])?;
    tx.execute("DELETE FROM objects WHERE workspace_id=? AND id=?", params![ws, id])?;
    tx.execute("INSERT INTO objects_fts(objects_fts) VALUES('optimize')", [])?;
    tx.emit(NewEvent::new(ws, "objects", "deleted", id, json!({"type": "js_client"})))?;
    Ok(())
}

fn finish(c: &Ctx, id: &str) -> Result<Cleanup> {
    if !matches!(c.actor, Actor::Owner) {
        return Err(Error::new(
            Code::Denied,
            "Only the workspace owner can finish a past candidate erasure.",
        ));
    }
    let ws = c.workspace()?;
    let removed = c.write(|tx| {
        if !legacy_archive(tx, ws, id)? {
            return Ok(false);
        }
        // Even without a link row, a money record might still store the Desk ID in its fields.
        let used_for_money: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM objects o, json_tree(o.fields) f
              WHERE o.workspace_id=?1 AND o.type IN ('invoice','credit_note','payment','refund')
                AND f.type='text' AND f.value=?2)",
            params![ws, id],
            |row| row.get(0),
        )?;
        if used_for_money || !approved(tx, ws, id)? {
            return Err(unproven());
        }
        tx.execute_batch("PRAGMA secure_delete=ON;")?;
        let deleted = remove(tx, ws, id);
        tx.execute_batch("PRAGMA secure_delete=OFF;")?;
        deleted?;
        Ok(true)
    })?;
    // A retry can finish removing physical copies after a successful commit.
    c.k.db().vacuum()?;
    if !c.k.db().checkpoint()? {
        return Err(Error::conflict("The database journal is still in use.")
            .recovery("Run the cleanup again once other records have finished loading."));
    }
    Ok(Cleanup { removed })
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::new(Effect::Delete, "playbooks.finish_departing_client_erasure", "Finish a past candidate erasure")
            .describe("Remove the archived Desk file left by an older, approved erasure with an issued invoice. The billed customer and contact suppression stay.")
            .ui_only()
            .owner_only()
            .facts_in(|_, input| async move {
                Facts { object_id: input["record"].as_str().map(str::to_owned), ..Default::default() }
            }),
        |c: Ctx, i: Input| async move { finish(&c, &i.record) },
    );
}
