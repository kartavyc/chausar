//! Exact local row comparisons for the parts that a version change can edit.

use super::{ItemKind, Placed, plan};
use chausar_kernel::Result;
use rusqlite::{Connection, OptionalExtension, params, types::Value};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Part {
    pub(super) key: String,
    pub(super) title: String,
    pub(super) kind: ItemKind,
    pub(super) id: String,
    by_skill_name: bool,
}

impl Part {
    pub(super) fn id(item: &plan::Item, id: &str) -> Self {
        Self {
            key: item.key.clone(),
            title: item.title.clone(),
            kind: item.kind,
            id: id.into(),
            by_skill_name: false,
        }
    }

    pub(super) fn name(item: &plan::Item) -> Option<Self> {
        // These two saves can use an existing row by name even without an id.
        let id = item.input["name"].as_str()?;
        match item.kind {
            ItemKind::ObjectType => Some(Self::id(item, id)),
            ItemKind::Skill => {
                // skills.save normalizes its name before looking for an existing row.
                let clean: String =
                    id.to_lowercase().chars().map(|c| if c.is_alphanumeric() { c } else { '-' }).collect();
                let name: String = clean
                    .split('-')
                    .filter(|word| !word.is_empty())
                    .collect::<Vec<_>>()
                    .join("-")
                    .chars()
                    .take(64)
                    .collect();
                Some(Self { by_skill_name: true, ..Self::id(item, &name) })
            }
            _ => None,
        }
    }

    fn row(&self, db: &Connection, ws: &str, hash: &mut Sha256) -> Result<Option<String>> {
        let (table, key) = match self.kind {
            ItemKind::ObjectType => ("object_types", "name"),
            ItemKind::Skill if self.by_skill_name => ("skills", "name"),
            ItemKind::Skill => ("skills", "id"),
            ItemKind::Agent => ("agents", "id"),
            ItemKind::Workflow => ("workflows", "id"),
            ItemKind::Routine => ("routines", "id"),
            ItemKind::Dashboard => ("dashboards", "id"),
            ItemKind::Permission => ("policies", "id"),
        };
        let exists = db
            .query_row("SELECT 1 FROM sqlite_schema WHERE type='table' AND name=?", [table], |_| Ok(()))
            .optional()?;
        if exists.is_none() {
            return Ok(None);
        }
        let identity = if table == "object_types" { "name" } else { "id" };
        // Timer bookkeeping can advance on its own. All other columns are part of the witness.
        let cols = if table == "routines" {
            "id, title, state, body, anchor, origin, hands, created_at, updated_at"
        } else {
            "*"
        };
        let sql = format!("SELECT {identity}, {cols} FROM {table} WHERE workspace_id=?1 AND {key}=?2");
        let mut q = db.prepare_cached(&sql)?;
        let count = q.column_count();
        Ok(q.query_row(params![ws, self.id], |r| {
            hash_row(hash, r, count)?;
            r.get(0)
        })
        .optional()?)
    }

    fn stamp(&self, db: &Connection, ws: &str) -> Result<String> {
        let mut hash = Sha256::new();
        if let Some(id) = self.row(db, ws, &mut hash)? {
            if matches!(self.kind, ItemKind::Permission | ItemKind::Agent | ItemKind::Routine) {
                // These definitions can be changed and put back within one clock tick. Their
                // durable change events still distinguish that from an untouched part.
                let last: i64 = db.query_row(
                    "SELECT coalesce(max(seq),0) FROM events WHERE workspace_id=?1 AND entity_id=?2
                     AND kind IN ('created','updated','state','removed','deleted')",
                    params![ws, id],
                    |r| r.get(0),
                )?;
                hash.update(last.to_le_bytes());
            }
            let history = match self.kind {
                ItemKind::Skill => Some("SELECT * FROM skill_versions WHERE skill_id=?1 ORDER BY version"),
                ItemKind::Workflow => {
                    Some("SELECT * FROM workflow_versions WHERE workflow_id=?1 ORDER BY version")
                }
                _ => None,
            };
            if let Some(sql) = history {
                let mut q = db.prepare_cached(sql)?;
                let count = q.column_count();
                let mut rows = q.query([&id])?;
                while let Some(row) = rows.next()? {
                    hash_row(&mut hash, row, count)?;
                }
            }
        }
        Ok(hex::encode(hash.finalize()))
    }
}

fn hash_row(hash: &mut Sha256, row: &rusqlite::Row<'_>, count: usize) -> rusqlite::Result<()> {
    for i in 0..count {
        let value = format!("{:?}", row.get::<_, Value>(i)?);
        hash.update(value.len().to_le_bytes());
        hash.update(value);
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct Witness {
    pub(super) part: Part,
    stamp: String,
}

impl Witness {
    pub(super) fn read(db: &Connection, ws: &str, part: Part) -> Result<Self> {
        Ok(Self { stamp: part.stamp(db, ws)?, part })
    }

    pub(super) fn same(&self, db: &Connection, ws: &str) -> Result<bool> {
        Ok(self.stamp == self.part.stamp(db, ws)?)
    }

    pub(super) fn plan(db: &Connection, ws: &str, old: &[Placed], next: &[plan::Item]) -> Result<Vec<Self>> {
        let mut parts = vec![];
        for p in old {
            if let Some(id) = &p.id {
                parts.push(Part::id(&p.item, id));
            }
        }
        for item in next {
            if let Some(part) = Part::name(item).filter(|p| !parts.contains(p)) {
                parts.push(part);
            }
        }
        parts.into_iter().map(|p| Self::read(db, ws, p)).collect()
    }
}
