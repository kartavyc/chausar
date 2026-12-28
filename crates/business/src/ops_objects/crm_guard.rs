//! CRM relationships can be written as links or as fields on either endpoint.

use super::{Create, LinkOp};
use crate::crm;
use crate::objects::{self, Fields, Object};
use crate::privacy::Erase;
use crate::types::{self, Cardinality, FieldKind, TypeDef};
use chausar_kernel::{Code, Ctx, Error, Result};
use rusqlite::{Connection, params};
use serde_json::Value;
use std::collections::BTreeSet;

pub(super) fn edit(c: &Ctx, db: &Connection, ws: &str, id: &str) -> Result<()> {
    crm::check_general(c, db, ws, &objects::load(db, ws, id)?)
}

fn manual_change(e: Error) -> Error {
    if e.code == Code::Denied { e.recovery("Ask the owner to do it.") } else { e }
}

pub(super) fn archive(c: &Ctx, db: &Connection, ws: &str, id: &str) -> Result<()> {
    edit(c, db, ws, id).map_err(manual_change)
}

fn target(c: &Ctx, db: &Connection, ws: &str, id: &str) -> Result<()> {
    match objects::load(db, ws, id) {
        Ok(o) => crm::check_general(c, db, ws, &o).map_err(manual_change),
        // Unlink and field replacement can clean up a link whose target no longer exists.
        Err(e) if e.code == Code::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

fn ids(v: &Value) -> impl Iterator<Item = &str> {
    v.as_str().into_iter().chain(v.as_array().into_iter().flatten().filter_map(Value::as_str))
}

fn new_edges<'a>(
    c: &Ctx,
    db: &Connection,
    ws: &str,
    type_: &str,
    targets: impl Iterator<Item = &'a str>,
) -> Result<()> {
    if !crm::agent_work(c) {
        return Ok(());
    }
    for id in targets {
        manual_kind(c, type_)?;
        target(c, db, ws, id)?;
    }
    Ok(())
}

pub(super) fn create(c: &Ctx, db: &Connection, ws: &str, t: &TypeDef, i: &Create) -> Result<()> {
    let fields = t.live_fields().filter(|f| f.kind == FieldKind::Relation).filter_map(|f| {
        // Creation applies the default even when the caller explicitly supplies null.
        i.fields.get(&f.key).filter(|v| !v.is_null()).or(f.default.as_ref())
    });
    new_edges(c, db, ws, &t.name, i.links.iter().map(|l| l.to.as_str()).chain(fields.flat_map(ids)))
}

pub(crate) fn imported(c: &Ctx, db: &Connection, ws: &str, t: &TypeDef, fields: &Fields) -> Result<()> {
    let related =
        t.live_fields().filter(|f| f.kind == FieldKind::Relation).filter_map(|f| fields.get(&f.key));
    new_edges(c, db, ws, &t.name, related.flat_map(ids))
}

pub(super) fn manual_kind(c: &Ctx, type_: &str) -> Result<()> {
    crm::check_general_kind(c, type_).map_err(manual_change)
}

pub(super) fn schema(
    c: &Ctx,
    db: &Connection,
    ws: &str,
    old: Option<&TypeDef>,
    next: &TypeDef,
    backfills: &[(String, Value)],
) -> Result<()> {
    if !crm::agent_work(c) {
        return Ok(());
    }
    manual_kind(c, &next.name)?;
    let visible = objects::visible_sql("o");
    // A field becoming or ceasing to be a relation changes what existing values mean.
    if let Some(old) = old {
        for (from, to) in [(old, next), (next, old)] {
            for f in from.live_fields().filter(|f| f.kind == FieldKind::Relation) {
                if to.field(&f.key).is_some_and(|f| f.kind == FieldKind::Relation) {
                    continue;
                }
                let mut q = db.prepare_cached(&format!(
                    "SELECT DISTINCT target.type FROM objects o, json_each(o.fields, ?3) cell
                     JOIN objects target ON target.id=cell.value AND target.workspace_id=o.workspace_id
                     WHERE o.workspace_id=?1 AND o.type=?2 AND {visible}"
                ))?;
                let path = format!("$.{}", f.key);
                let kinds = q.query_map(params![ws, next.name, path], |row| row.get::<_, String>(0))?;
                for kind in kinds {
                    manual_kind(c, &kind?)?;
                }
            }
        }
    }
    for (key, value) in backfills {
        if next.field(key).is_some_and(|f| f.kind == FieldKind::Relation)
            && db
                .prepare_cached(&format!(
                    "SELECT 1 FROM objects o WHERE workspace_id=?1 AND type=?2
                 AND json_extract(o.fields, ?3) IS NULL AND {visible} LIMIT 1"
                ))?
                .exists(params![ws, next.name, format!("$.{key}")])?
        {
            new_edges(c, db, ws, &next.name, ids(value))?;
        }
    }
    Ok(())
}

pub(super) fn update(
    c: &Ctx,
    db: &Connection,
    ws: &str,
    o: &Object,
    t: &TypeDef,
    fields: &Fields,
) -> Result<()> {
    crm::check_general(c, db, ws, o)?;
    relation_changes(c, db, ws, o, t, fields)
}

pub(super) fn relation_changes(
    c: &Ctx,
    db: &Connection,
    ws: &str,
    o: &Object,
    t: &TypeDef,
    fields: &Fields,
) -> Result<()> {
    if !crm::agent_work(c) {
        return Ok(());
    }
    for (key, value) in fields {
        if t.field(key).is_some_and(|f| f.kind == FieldKind::Relation) {
            let before: BTreeSet<_> = o.fields.get(key).into_iter().flat_map(ids).collect();
            let after = ids(value).collect();
            for id in before.symmetric_difference(&after) {
                manual_kind(c, &o.type_)?;
                target(c, db, ws, id)?;
            }
        }
    }
    Ok(())
}

pub(super) fn erase(c: &Ctx, db: &Connection, ws: &str, i: &Erase) -> Result<()> {
    if !crm::agent_work(c) {
        return Ok(());
    }
    let clear = i.fields.iter().map(|key| (key.trim().to_string(), Value::Null)).collect();
    for id in i.ids.iter().map(|id| id.trim()).filter(|id| !id.is_empty()) {
        let o = objects::load_visible(db, ws, id)?;
        manual_kind(c, &o.type_)?;
        relation_changes(c, db, ws, &o, &types::get(db, ws, &o.type_)?, &clear)?;
    }
    Ok(())
}

pub(super) fn link(c: &Ctx, db: &Connection, ws: &str, i: &LinkOp, linking: bool) -> Result<()> {
    let from = objects::load(db, ws, &i.from)?;
    crm::check_general(c, db, ws, &from).map_err(manual_change)?;
    if !crm::agent_work(c) {
        return Ok(());
    }
    target(c, db, ws, &i.to)?;
    // A single relation can silently unlink its old target while linking the new one.
    if linking
        && let Some(previous) = from.fields.get(&i.rel).and_then(Value::as_str)
        && previous != i.to
        && types::get(db, ws, &from.type_)?
            .field(&i.rel)
            .is_some_and(|f| f.kind == FieldKind::Relation && f.cardinality == Cardinality::One)
    {
        target(c, db, ws, previous)?;
    }
    Ok(())
}
