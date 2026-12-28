use crate::money::{document_file::legacy_draft_path, paper::Kind};
use crate::objects;
use chausar_files::forget::drafts::{LegacyPath, Plan};
use chausar_kernel::{Forget, Result};
use rusqlite::{Connection, params};

pub fn plan(db: &Connection, f: &Forget) -> Result<Plan> {
    let ids = f.ids();
    let ws = &f.workspace_id;
    let buyers = serde_json::to_string(&ids)?;
    // An issued invoice may also have an older draft preview. Use the customer
    // relation and its history, independently of the document's current state.
    let mut q = db.prepare(&format!(
        "SELECT {} FROM objects o WHERE o.workspace_id=?1 AND o.type IN ('invoice','credit_note','quote','payment') AND (
           json_extract(o.fields,'$.customer') IN (SELECT value FROM json_each(?2))
           OR EXISTS (
              SELECT 1 FROM object_changes h WHERE h.object_id=o.id AND h.workspace_id=o.workspace_id
              AND (
                (h.kind='created' AND json_extract(h.changes,'$.customer') IN (SELECT value FROM json_each(?2)))
                OR (h.kind='updated' AND (json_extract(h.changes,'$.customer.from') IN (SELECT value FROM json_each(?2))
                                    OR json_extract(h.changes,'$.customer.to') IN (SELECT value FROM json_each(?2))))
              )
           )
         )",
        objects::COLS
    ))?;
    let mut history = db.prepare(
        "SELECT
           EXISTS (SELECT 1 FROM object_changes WHERE workspace_id=?1 AND object_id=?2 AND kind='created' AND json_extract(changes,'$.customer')=?3)
           AND NOT EXISTS (SELECT 1 FROM object_changes WHERE workspace_id=?1 AND object_id=?2 AND kind='updated' AND json_type(changes,'$.customer') IS NOT NULL)",
    )?;
    let mut legacy = Vec::new();
    for row in q.query_map(params![ws, buyers], objects::row)? {
        let doc = row?;
        let Some(kind) = Kind::of(&doc) else { continue };
        let buyer = doc.fields.get("customer").and_then(serde_json::Value::as_str).unwrap_or_default();
        let certain =
            ids.contains(&buyer) && history.query_row(params![ws, doc.id, buyer], |r| r.get::<_, bool>(0))?;
        legacy.extend(
            ["pdf", "html"]
                .map(|format| LegacyPath { path: legacy_draft_path(kind, &doc.id, format), certain }),
        );
    }
    chausar_files::forget::drafts::plan(db, ws, &ids, &legacy)
}
