//! Recompute both sides of the review from one database snapshot.
use super::{Dashboard, FieldReviewer, PageFieldChoice, Saved, active, doc, hash};
use crate::{records, reviewers::edits};
use chausar_business::{query, types};
use chausar_kernel::{Ctx, Result, Theirs, base, mark};
use chausar_server::{desktop_account_scope, teammates};
use rusqlite::{Connection, params};
use serde_json::{Value, json};

// A pairing in the source workspace would already have ordinary record
// permissions. Never add a workspace, change a role or lift an agent limit.
pub(super) fn reviewers(
    c: &Ctx,
    db: &Connection,
    source: &str,
    only: Option<&str>,
) -> Result<Vec<FieldReviewer>> {
    let mut q = db.prepare(
        "SELECT id,name,handoff_revision FROM devices WHERE role='member' AND revoked_at IS NULL
         AND platform IS NOT 'Chrome panel' AND id!='host' AND (?1 IS NULL OR id=?1)
         AND (scim_user IS NULL OR EXISTS (
            SELECT 1 FROM scim_users u JOIN scim_directories s ON s.id=u.directory
            WHERE u.id=devices.scim_user AND u.state='active' AND devices.workspaces=json_array(s.room)))
         ORDER BY id",
    )?;
    let mut rows = q.query([only])?;
    let mut out = vec![];
    let lineage = mark::lineage(db)?.ok_or_else(super::changed)?;
    let owner = desktop_account_scope(db, c.k.now())?;
    while let Some(r) = rows.next()? {
        let id: String = r.get(0)?;
        let Some(Theirs::These(rooms)) = teammates::theirs(db, &id)? else { continue };
        if rooms.contains(source) {
            continue;
        }
        for room in rooms {
            if !active(db, &room)? || c.k.scope_in(db, &id, &room)?.is_some() {
                continue;
            }
            // Include interrupted and restored access, even if it looks identical now.
            let seq: Option<i64> = db.query_row(
                "SELECT max(seq) FROM events INDEXED BY events_entity WHERE entity_id IN (?1,?2,?3) AND
                 ((topic='devices' AND entity_id=?1 AND kind='updated') OR
                  (topic IN ('holds','workspaces') AND entity_id IN (?2,?3)))",
                params![id, room, source],
                |r| r.get(0),
            )?;
            let policies: Option<i64> = db.query_row(
                "SELECT max(seq) FROM events WHERE topic='policies' AND workspace_id IN (?,?)",
                params![source, room],
                |r| r.get(0),
            )?;
            let generation: i64 = r.get(2)?;
            let scope =
                hash(&json!([source, room, id, generation, policies, seq, lineage, owner]).to_string());
            out.push(FieldReviewer {
                device_id: id.clone(),
                name: r.get(1)?,
                workspace: base::workspace(db, &room)?.name,
                destination: room,
                scope,
            });
        }
    }
    Ok(out)
}

pub(super) fn choices(
    db: &Connection,
    ws: &str,
    d: &Dashboard,
    page: &doc::Page,
    now: i64,
    only: Option<&Saved>,
) -> Vec<PageFieldChoice> {
    let mut out = vec![];
    for list in edits::choices(db, ws, d, &page.id) {
        if only.is_some_and(|g| g.widget != list.widget) {
            continue;
        }
        let Some(widget) = page.widgets.iter().find(|w| w.id == list.widget) else { continue };
        let Ok((name, source)) = records::source(widget) else { continue };
        let Ok(kind) = types::get(db, ws, name) else { continue };
        // No indirect controls, module-owned columns, uniqueness oracle, or calculated values.
        if kind.origin.as_deref() != Some("owner")
            || kind.schema_agent_id.is_some()
            || !kind.actions.is_empty()
            || kind.states.is_some()
            || kind.live_fields().any(|f| f.formula.is_some() || f.kind == types::FieldKind::Computed)
            || kind.field(&list.field).is_none_or(|f| f.unique || f.origin.as_deref() != Some("owner"))
            || kind.field(&kind.title_field).is_none_or(|f| f.kind != types::FieldKind::Text)
        {
            continue;
        }
        let Ok(query) = serde_json::from_value::<query::Query>(Value::Object(source.clone())) else {
            continue;
        };
        // A related record or a rolling date could silently change list membership.
        if query.where_.iter().any(|f| f.field.contains('.') || f.op == query::FilterOp::WithinDays) {
            continue;
        }
        let Ok(data) = query::run(db, ws, &query, now) else { continue };
        // The same row can leave a sorted window and reappear unchanged.
        let Ok(list_revision) = db.query_row(
            "SELECT max(seq) FROM events WHERE workspace_id=? AND topic='objects' AND data->>'$.type'=?",
            params![ws, name],
            |r| r.get::<_, Option<i64>>(0),
        ) else {
            continue;
        };
        let page_binding = hash(&json!([list.binding, page, list_revision]).to_string());
        for row in data.rows.unwrap_or_default() {
            if only.is_some_and(|g| g.record != row.id) {
                continue;
            }
            if row.archived || row.merged_into.is_some() || row.workspace_id != ws || row.type_ != name {
                continue;
            }
            let current = row.fields.get(&list.field).cloned().unwrap_or(Value::Null);
            if !current.is_null() && !list.values.contains(&current) {
                continue;
            }
            let values: Vec<_> = list
                .values
                .iter()
                .filter(|v| **v != current && v.as_str().is_none_or(|s| s.len() <= 100))
                .cloned()
                .collect();
            if values.is_empty() {
                continue;
            }
            out.push(PageFieldChoice {
                binding: hash(&json!([page_binding, row]).to_string()),
                widget: list.widget.clone(),
                table: list.table.clone(),
                record_type: list.record_type.clone(),
                record_id: row.id,
                record_version: row.version,
                record: row.title,
                field: list.field.clone(),
                label: list.label.clone(),
                current,
                values,
            });
        }
    }
    out
}
