//! Draft papers that Money can prove it made. Copies have their own file identity.

use crate::model::{File, FileState, SnapshotEntry, load_file};
use crate::paths::{LINKED, RelPath, Roots, key_of};
use crate::store::{hash_file, trash_row};
use chausar_kernel::{Error, Kept, Result, Tx};
use rusqlite::{Connection, params};
use std::collections::{BTreeMap, BTreeSet};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

const MONEY: &str = "system:money";
pub(super) const NOTE: &str = "Money draft preview: ";
const LEGACY_NOTE: &str = "Draft, not to be sent";

pub struct Origin<'a> {
    pub document: &'a str,
    pub buyer: Option<&'a str>,
}

impl Origin<'_> {
    pub(crate) fn note(&self) -> String {
        format!("{NOTE}{} {}", self.document, self.buyer.unwrap_or("-"))
    }
}

pub(crate) fn display_note(by: &str, note: Option<String>) -> Option<String> {
    if by == MONEY && note.as_deref().is_some_and(|n| n.starts_with(NOTE)) {
        return Some(LEGACY_NOTE.into());
    }
    note
}

pub(crate) fn owns_preview(db: &Connection, id: &str, note: &str) -> Result<bool> {
    Ok(db.query_row(
        "SELECT EXISTS (SELECT 1 FROM file_versions WHERE file_id=?1 AND version=1 AND by=?2 AND note=?3)
            AND NOT EXISTS (SELECT 1 FROM file_versions WHERE file_id=?1 AND (by<>?2 OR note IS NOT ?3))",
        params![id, MONEY, note],
        |r| r.get(0),
    )?)
}

pub struct LegacyPath {
    pub path: String,
    /// The document's billing relation was stable for all of its recorded history.
    pub certain: bool,
}

pub struct Plan {
    remove: Vec<(File, Option<PathBuf>)>,
    pub stays: Vec<Kept>,
}

impl Plan {
    pub fn files(&self) -> impl Iterator<Item = &File> {
        self.remove.iter().map(|(file, _)| file)
    }
}

fn kept(f: &File) -> Kept {
    Kept {
        what: f.path.clone(),
        why: "This may contain an older draft preview. Chausar could not verify that the whole file was generated for this buyer. Review the file and its earlier versions in Files.".into(),
    }
}

fn home(db: &Connection) -> Result<&Path> {
    db.path()
        .map(Path::new)
        .filter(|p| p.file_name().is_some_and(|name| name == "chausar.sqlite"))
        .and_then(Path::parent)
        .ok_or_else(|| Error::internal("workspace files require an engine home"))
}

fn disk_file(db: &Connection, ws: &str, f: &File) -> Result<Option<PathBuf>> {
    let rel = RelPath::parse(&f.path)?;
    if ws.is_empty() || !ws.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
        return Err(Error::internal("invalid workspace for draft files"));
    }
    if rel.is_root() || rel.components().next().is_some_and(|p| p.eq_ignore_ascii_case(LINKED)) {
        return Err(Error::internal("draft moved outside the workspace files"));
    }
    let files = home(db)?.join("files");
    let base = files.join(ws);
    for p in [&files, &base] {
        match std::fs::symlink_metadata(p) {
            Ok(m) if m.is_dir() => {}
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            _ => return Err(Error::internal("workspace files folder changed")),
        }
    }
    let disk = Roots { files: base, linked: vec![] }.resolve(&rel)?.disk;
    match std::fs::symlink_metadata(&disk) {
        Ok(m) if m.is_file() && m.len() == f.size && hash_file(&disk)? == (f.sha256.clone(), f.size) => {
            Ok(Some(disk))
        }
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        _ => Err(Error::internal("draft bytes changed on disk")),
    }
}

pub fn plan(db: &Connection, ws: &str, buyers: &[&str], legacy: &[LegacyPath]) -> Result<Plan> {
    let mut out = Plan { remove: vec![], stays: vec![] };
    if buyers.is_empty()
        || !db.query_row(
            "SELECT EXISTS (SELECT 1 FROM sqlite_schema WHERE type='table' AND name='files')",
            [],
            |r| r.get::<_, bool>(0),
        )?
    {
        return Ok(out);
    }
    let paths: BTreeMap<_, _> = legacy.iter().map(|p| (key_of(&p.path), p.certain)).collect();
    let mut q = db.prepare(
        "SELECT f.* FROM files f WHERE f.workspace_id=?1 AND f.state<>'purged'
         AND NOT EXISTS (SELECT 1 FROM objects o WHERE o.workspace_id=f.workspace_id
             AND o.type='document_file' AND json_extract(o.fields,'$.file_id')=f.id)
         AND EXISTS (SELECT 1 FROM file_versions v WHERE v.file_id=f.id
             AND (v.by=?2 OR (f.draft AND v.version=1 AND v.by='outside')))
         ORDER BY f.path, f.id",
    )?;
    let mut versions =
        db.prepare("SELECT version, path, by, note FROM file_versions WHERE file_id=? ORDER BY version")?;
    for row in q.query_map(params![ws, MONEY], load_file)? {
        let f = row?;
        let matches = versions
            .query_map([&f.id], |r| {
                Ok((
                    r.get::<_, u32>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, Option<String>>(3)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut owner = None;
        let mut possible = false;
        let mut certain = matches.len() == f.version as usize
            && matches.iter().enumerate().all(|(i, (v, ..))| *v as usize == i + 1);
        for (_, path, by, note) in &matches {
            let marker = note.as_deref();
            let original = paths.get(&key_of(path));
            // Only a trusted author can claim a preview. Older builds used a fixed note and
            // encoded the document ID in the original revision path.
            let evidence = if by == MONEY {
                if let Some((_, buyer)) =
                    marker.and_then(|n| n.strip_prefix(NOTE)).and_then(|n| n.split_once(' '))
                {
                    buyers.contains(&buyer).then_some(marker.unwrap_or_default())
                } else {
                    (marker == Some(LEGACY_NOTE) && original == Some(&true)).then_some(path.as_str())
                }
            } else {
                None
            };
            possible |= evidence.is_some()
                || original.is_some()
                    && (by == MONEY && marker == Some(LEGACY_NOTE) || by == "outside" && f.draft);
            match (owner, evidence) {
                (None, Some(origin)) => owner = Some(origin),
                (Some(first), Some(origin)) if first == origin => {}
                _ => certain = false,
            }
        }
        if !possible {
            continue;
        }
        if certain {
            let disk = if f.state == FileState::Live { disk_file(db, ws, &f) } else { Ok(None) };
            if let Ok(disk) = disk {
                out.remove.push((f, disk));
                continue;
            }
        }
        out.stays.push(kept(&f));
    }
    Ok(out)
}

pub fn erase(tx: &Tx, ws: &str, plan: Plan) -> Result<Vec<Kept>> {
    let mut stays = plan.stays;
    let mut gone = BTreeSet::new();
    let mut shas = BTreeSet::new();
    for (f, disk) in plan.remove {
        if let Some(disk) = disk {
            // Recheck the destination and bytes immediately before unlinking. An outside editor
            // may have put its own file there while the erasure was being prepared.
            if disk_file(tx, ws, &f).ok().flatten().as_ref() != Some(&disk)
                || std::fs::remove_file(&disk).is_err()
            {
                stays.push(kept(&f));
                continue;
            }
        }
        if f.state == FileState::Live {
            trash_row(tx, ws, &f.id, "buyer forgotten")?;
        }
        shas.extend(crate::trash::purge_row(tx, ws, &f)?);
        // An erased preview has no remaining file details to show through its original ID.
        tx.execute("DELETE FROM files WHERE workspace_id=? AND id=?", params![ws, f.id])?;
        tx.execute("DELETE FROM files_fts WHERE workspace_id=? AND file_id=?", params![ws, f.id])?;
        tx.execute(
            "UPDATE events SET data='{\"forgotten\":true}' WHERE workspace_id=? AND topic='files' AND entity_id=?",
            params![ws, f.id],
        )?;
        gone.insert(f.id);
    }
    if !gone.is_empty() {
        remove_snapshot_entries(tx, ws, &gone)?;
        tx.execute("INSERT INTO files_fts(files_fts) VALUES('optimize')", [])?;
        remove_unused_blobs(tx, &shas, &mut stays)?;
    }
    Ok(stays)
}

fn remove_snapshot_entries(tx: &Tx, ws: &str, gone: &BTreeSet<String>) -> Result<()> {
    let mut q = tx.prepare("SELECT id, entries FROM file_snapshots WHERE workspace_id=?")?;
    for row in q.query_map([ws], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
        let (id, raw) = row?;
        let mut entries: Vec<SnapshotEntry> = serde_json::from_str(&raw)?;
        let before = entries.len();
        entries.retain(|e| !gone.contains(&e.file_id));
        if entries.len() != before {
            let count = i64::try_from(entries.len()).map_err(Error::internal)?;
            let bytes = entries.iter().try_fold(0i64, |total, entry| {
                total
                    .checked_add_unsigned(entry.size)
                    .ok_or_else(|| Error::internal("snapshot size overflow"))
            })?;
            tx.execute(
                "UPDATE file_snapshots SET entries=?, files=?, bytes=? WHERE id=?",
                params![serde_json::to_string(&entries)?, count, bytes, id],
            )?;
        }
    }
    Ok(())
}

fn remove_unused_blobs(tx: &Tx, shas: &BTreeSet<String>, kept: &mut Vec<Kept>) -> Result<()> {
    let root = home(tx)?.join("blobs");
    let mut incomplete = false;
    for sha in shas {
        if sha.len() != 64 || !sha.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(Error::internal("invalid draft content hash"));
        }
        let used: bool = tx.query_row(
            "SELECT EXISTS (SELECT 1 FROM file_versions WHERE sha256=?1)
                 OR EXISTS (SELECT 1 FROM file_snapshots WHERE instr(entries, ?1)>0)",
            [sha],
            |r| r.get(0),
        )?;
        if used {
            continue;
        }
        let dir = root.join(&sha[..2]);
        for p in [&root, &dir] {
            match std::fs::symlink_metadata(p) {
                Ok(m) if m.is_dir() => {}
                Err(e) if e.kind() == ErrorKind::NotFound => break,
                _ => {
                    incomplete = true;
                    break;
                }
            }
            if p == &dir
                && let Err(e) = std::fs::remove_file(dir.join(sha))
                && e.kind() != ErrorKind::NotFound
            {
                incomplete = true;
            }
        }
    }
    if incomplete {
        kept.push(Kept {
            what: "Some draft preview bytes on disk".into(),
            why: "Files removed their entries and revisions, but could not delete every unused copy from its storage folder.".into(),
        });
    }
    Ok(())
}
