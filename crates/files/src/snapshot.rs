//! Snapshots: the state of a folder at one moment, by content hash, so a whole folder can go back.

use crate::model::{Snapshot, SnapshotEntry};
use crate::paths::RelPath;
use crate::store::{Store, WriteOpts};
use chausar_kernel::{Error, NewEvent, Result, Tx, new_id};
use rusqlite::{OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

fn load(r: &rusqlite::Row) -> rusqlite::Result<Snapshot> {
    Ok(Snapshot {
        id: r.get("id")?,
        label: r.get("label")?,
        path: r.get("path")?,
        files: r.get("files")?,
        bytes: r.get::<_, i64>("bytes")? as u64,
        by: r.get("by")?,
        created_at: r.get("created_at")?,
    })
}

/// App Studio's automatic checkpoints follow the files they version when purged.
pub(crate) fn drop_studio_checkpoints(tx: &Tx, ws: &str, file: &str) -> Result<()> {
    tx.execute(
        "DELETE FROM file_snapshots
         WHERE workspace_id=? AND id GLOB 'studio_snap_*'
         AND EXISTS (SELECT 1 FROM json_each(entries) WHERE value->>'file_id'=?)",
        params![ws, file],
    )?;
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SnapshotRestored {
    pub snapshot: Snapshot,
    /// Files written back to how they were.
    pub restored: u32,
    /// Files added since, now in the trash.
    pub trashed: u32,
    pub unchanged: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SnapshotChangeKind {
    /// In the folder now, not in the snapshot: putting the snapshot back moves it to the trash.
    Added,
    /// Different now: putting the snapshot back writes the old content as a new version.
    Changed,
    /// In the snapshot, gone now: putting the snapshot back brings it back.
    Removed,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SnapshotChange {
    pub path: String,
    pub change: SnapshotChangeKind,
    pub size_then: Option<u64>,
    pub size_now: Option<u64>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SnapshotCompared {
    pub snapshot: Snapshot,
    pub changes: Vec<SnapshotChange>,
    pub unchanged: u32,
}

impl Store {
    pub fn snapshot(&self, actor: &str, ws: &str, path: &str, label: Option<&str>) -> Result<Snapshot> {
        let rel = RelPath::parse(path)?;
        self.reconcile(ws, &rel)?;
        let id = new_id("snap");
        let label = label.map(str::trim).filter(|l| !l.is_empty()).map_or_else(
            || format!("Snapshot of {}", if rel.is_root() { "all files" } else { rel.as_str() }),
            str::to_string,
        );
        self.k.db().write_as(actor, |tx| {
            let entries: Vec<SnapshotEntry> = crate::trash::live_under_in(tx, ws, &rel)?
                .into_iter()
                .map(|f| SnapshotEntry { path: f.path, file_id: f.id, sha256: f.sha256, size: f.size })
                .collect();
            let bytes: u64 = entries.iter().map(|e| e.size).sum();
            tx.execute(
                "INSERT INTO file_snapshots(id,workspace_id,label,path,entries,files,bytes,by,created_at) VALUES(?,?,?,?,?,?,?,?,?)",
                params![id, ws, label, rel.as_str(), serde_json::to_string(&entries)?, entries.len() as i64, bytes as i64, actor, tx.now],
            )?;
            tx.emit(NewEvent::new(ws, "file_snapshots", "created", &id, json!({"path": rel.as_str(), "files": entries.len()})))?;
            Ok(tx.query_row("SELECT * FROM file_snapshots WHERE id=?", [&id], load)?)
        })
    }
    pub fn snapshots(&self, ws: &str) -> Result<Vec<Snapshot>> {
        self.k.db().read(|c| {
            let mut q = c.prepare_cached(
                "SELECT * FROM file_snapshots WHERE workspace_id=? AND id NOT GLOB 'studio_snap_*'
                 ORDER BY created_at DESC, id DESC",
            )?;
            Ok(q.query_map([ws], load)?.collect::<rusqlite::Result<_>>()?)
        })
    }
    fn snapshot_with_entries(&self, ws: &str, id: &str) -> Result<(Snapshot, Vec<SnapshotEntry>)> {
        let (snapshot, raw): (Snapshot, String) = self
            .k
            .db()
            .read(|c| {
                Ok(c.query_row(
                    "SELECT * FROM file_snapshots WHERE id=? AND workspace_id=? AND id NOT GLOB 'studio_snap_*'",
                    params![id, ws],
                    |r| Ok((load(r)?, r.get::<_, String>("entries")?)),
                )
                .optional()?)
            })?
            .ok_or_else(|| Error::not_found("snapshot", id))?;
        Ok((snapshot, serde_json::from_str(&raw)?))
    }
    /// What differs between a snapshot and the folder now, so the person can see what putting it
    /// back would do. Changes nothing.
    pub fn compare_snapshot(&self, ws: &str, id: &str) -> Result<SnapshotCompared> {
        let (snapshot, entries) = self.snapshot_with_entries(ws, id)?;
        let rel = RelPath::parse(&snapshot.path)?;
        self.reconcile(ws, &rel)?;
        let mut now: std::collections::HashMap<String, crate::model::File> = self
            .live_under(ws, &rel)?
            .into_iter()
            .map(|f| Ok((RelPath::parse(&f.path)?.key(), f)))
            .collect::<Result<_>>()?;
        let mut out = SnapshotCompared { snapshot, changes: vec![], unchanged: 0 };
        for e in entries {
            match now.remove(&RelPath::parse(&e.path)?.key()) {
                None => out.changes.push(SnapshotChange {
                    path: e.path,
                    change: SnapshotChangeKind::Removed,
                    size_then: Some(e.size),
                    size_now: None,
                }),
                Some(f) if f.sha256 != e.sha256 => out.changes.push(SnapshotChange {
                    path: e.path,
                    change: SnapshotChangeKind::Changed,
                    size_then: Some(e.size),
                    size_now: Some(f.size),
                }),
                Some(_) => out.unchanged += 1,
            }
        }
        for f in now.into_values() {
            out.changes.push(SnapshotChange {
                path: f.path,
                change: SnapshotChangeKind::Added,
                size_then: None,
                size_now: Some(f.size),
            });
        }
        out.changes.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(out)
    }
    /// Put a folder back the way it was. Nothing is lost: current versions stay in each file's
    /// history and files added since go to the trash.
    pub fn restore_snapshot(&self, actor: &str, ws: &str, id: &str) -> Result<SnapshotRestored> {
        let (snapshot, entries) = self.snapshot_with_entries(ws, id)?;
        let rel = RelPath::parse(&snapshot.path)?;
        self.reconcile(ws, &rel)?;
        let wanted: std::collections::HashSet<String> =
            entries.iter().map(|e| RelPath::parse(&e.path).map(|p| p.key())).collect::<Result<_>>()?;
        let mut out = SnapshotRestored { snapshot: snapshot.clone(), restored: 0, trashed: 0, unchanged: 0 };
        for f in self.live_under(ws, &rel)? {
            if !wanted.contains(&RelPath::parse(&f.path)?.key()) {
                self.remove(actor, ws, &f.path)?;
                out.trashed += 1;
            }
        }
        for e in entries {
            let now = self.by_path(ws, &RelPath::parse(&e.path)?)?;
            if now.as_ref().is_some_and(|f| f.sha256 == e.sha256) {
                out.unchanged += 1;
                continue;
            }
            let tmp = std::env::temp_dir().join(format!(".chausar-snap-{}", uuid::Uuid::new_v4().simple()));
            std::fs::copy(self.blob_path(&e.sha256)?, &tmp)?;
            let check = |db: &rusqlite::Connection| {
                let exists: bool = db.query_row(
                    "SELECT EXISTS (SELECT 1 FROM file_snapshots s, json_each(s.entries) e
                       WHERE s.workspace_id=?1 AND s.id=?2 AND json_extract(e.value,'$.file_id')=?3
                       AND json_extract(e.value,'$.path')=?4 AND json_extract(e.value,'$.sha256')=?5)",
                    params![ws, id, e.file_id, e.path, e.sha256],
                    |r| r.get(0),
                )?;
                if !exists {
                    return Err(Error::not_found("file", &e.file_id));
                }
                Ok(())
            };
            self.adopt_held(
                actor,
                ws,
                &e.path,
                &tmp,
                WriteOpts {
                    note: Some(format!("restored from \"{}\"", snapshot.label)),
                    ..Default::default()
                },
                &check,
            )?;
            out.restored += 1;
        }
        Ok(out)
    }
}
