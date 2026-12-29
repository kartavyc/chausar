//! Removing, restoring, moving and copying. Removing never loses bytes: the last version is in the
//! blob store before the file leaves the disk, and the trash can put it back until it is emptied.

use crate::model::{File, FileEvent, FileMachine, FileState, load_file};
use crate::ops::{MoveFolder, MoveReview};
use crate::paths::{Located, RelPath, key_of};
use crate::store::{Store, WriteOpts, get_row, make_dirs, trash_row};
use chausar_kernel::{Code, Error, NewEvent, Result};
use rusqlite::params;
use serde_json::json;

impl Store {
    /// Put a file, or every file in a folder, in the trash. Returns how many files went.
    pub fn remove(&self, actor: &str, ws: &str, path: &str) -> Result<u32> {
        self.remove_held(actor, ws, path, &|_, _| Ok(()))
    }
    /// `remove`, with `hold` called in the transaction that moves them, on the files as they are
    /// there (`crate::yes`).
    pub fn remove_held(&self, actor: &str, ws: &str, path: &str, hold: &Hold) -> Result<u32> {
        let loc = self.locate(ws, path)?;
        let in_linked =
            loc.rel.components().next().is_some_and(|c| key_of(c) == key_of(crate::paths::LINKED));
        if loc.rel.is_root() || (in_linked && loc.rel.components().count() <= 2) {
            return Err(Error::invalid("That folder cannot be removed from here.")
                .recovery("To stop sharing a linked folder, unlink it in Settings."));
        }
        if loc.disk.is_dir() {
            if contains_unversioned(&loc.disk) {
                return Err(Error::new(
                    Code::Denied,
                    format!(
                        "{} holds a git repository or shortcuts that Chausar does not keep versions of.",
                        loc.rel
                    ),
                )
                .recovery("Remove it yourself in Finder or Explorer if you are sure."));
            }
            self.reconcile(ws, &loc.rel)?;
            let rows = self.k.db().write_as(actor, |tx| {
                let rows = live_under_in(tx, ws, &loc.rel)?;
                hold(tx, &rows)?;
                for f in &rows {
                    trash_row(tx, ws, &f.id, "removed")?;
                }
                std::fs::remove_dir_all(&loc.disk)?;
                tx.emit(NewEvent::new(ws, "files", "folder_removed", ws, json!({})))?;
                Ok(rows)
            })?;
            return Ok(rows.len() as u32);
        }
        let f = self
            .sync(ws, &loc, "outside")?
            .ok_or_else(|| Error::new(Code::NotFound, format!("There is no file at {}.", loc.rel)))?;
        self.k.db().write_as(actor, |tx| {
            let current = get_row(tx, ws, &f.id)?;
            if current.state != FileState::Live || current.path != f.path || current.version != f.version {
                return Err(Error::not_found("file", &f.id));
            }
            hold(tx, std::slice::from_ref(&current))?;
            trash_row(tx, ws, &f.id, "removed")?;
            std::fs::remove_file(&loc.disk)?;
            Ok(())
        })?;
        Ok(1)
    }

    pub fn live_under(&self, ws: &str, rel: &RelPath) -> Result<Vec<File>> {
        self.k.db().read(|c| live_under_in(c, ws, rel))
    }

    pub fn trashed(&self, ws: &str) -> Result<Vec<File>> {
        self.k.db().read(|c| {
            let mut q = c.prepare_cached("SELECT * FROM files WHERE workspace_id=? AND state='trashed' ORDER BY trashed_at DESC LIMIT 1000")?;
            Ok(q.query_map([ws], load_file)?.collect::<rusqlite::Result<_>>()?)
        })
    }

    /// Bring a file back from the trash, or make an earlier version the current one.
    pub fn restore(&self, actor: &str, ws: &str, id: &str, version: Option<u32>) -> Result<File> {
        let f = self.get(ws, id)?;
        match f.state {
            FileState::Purged => {
                Err(Error::new(Code::NotAllowedNow, format!("{} was deleted for good.", f.name)))
            }
            FileState::Live => {
                let v = version.ok_or_else(|| {
                    Error::invalid(format!(
                        "{} is not in the trash. Say which version to go back to.",
                        f.name
                    ))
                })?;
                if v == f.version {
                    return Ok(f);
                }
                let src = self.content_path(ws, &f, Some(v))?;
                let tmp =
                    std::env::temp_dir().join(format!(".chausar-restore-{}", uuid::Uuid::new_v4().simple()));
                std::fs::copy(&src, &tmp)?;
                self.adopt_held(
                    actor,
                    ws,
                    &f.path,
                    &tmp,
                    WriteOpts {
                        note: Some(format!("restored version {v}")),
                        expect_version: Some(f.version),
                    },
                    &|db| {
                        let current = get_row(db, ws, id)?;
                        if current.state != FileState::Live
                            || current.path != f.path
                            || current.version != f.version
                        {
                            return Err(Error::not_found("file", id));
                        }
                        Ok(())
                    },
                )
            }
            FileState::Trashed => {
                let blob = self.content_path(ws, &f, version)?;
                let mut target = RelPath::parse(&f.path)?;
                if self.by_path(ws, &target)?.is_some() || self.locate(ws, target.as_str())?.disk.exists() {
                    target = restored_name(&target)?;
                }
                let loc = self.locate(ws, target.as_str())?;
                if let Some(dir) = loc.disk.parent() {
                    make_dirs(&loc.base, dir)?;
                }
                self.k.db().write_as(actor, |tx| {
                    let current = get_row(tx, ws, id)?;
                    if current.state != FileState::Trashed || current.version != f.version {
                        return Err(Error::not_found("file", id));
                    }
                    let mut out = std::fs::OpenOptions::new().create_new(true).write(true).open(&loc.disk)?;
                    if let Err(e) =
                        std::fs::File::open(&blob).and_then(|mut input| std::io::copy(&mut input, &mut out))
                    {
                        drop(out);
                        let _ = std::fs::remove_file(&loc.disk);
                        return Err(e.into());
                    }
                    let mtime = crate::store::mtime_of(&loc.disk);
                    tx.advance::<FileMachine>(id, FileEvent::Restore, None)?;
                    tx.execute(
                        "UPDATE files SET trashed_at=NULL, path=?, key=?, name=?, mtime=? WHERE id=?",
                        params![loc.rel.as_str(), loc.rel.key(), loc.rel.name(), mtime, id],
                    )?;
                    tx.emit(NewEvent::new(ws, "files", "restored", id, json!({"path": loc.rel.as_str()})))?;
                    Ok(())
                })?;
                if version.is_some_and(|v| v != f.version) {
                    // The bytes on disk are the older version: record them as the newest.
                    return self
                        .sync(ws, &loc, actor)?
                        .ok_or_else(|| Error::internal("restored file vanished"));
                }
                let f = self.get(ws, id)?;
                self.k.db().write(|tx| crate::index::put(tx, &f, ""))?;
                Ok(f)
            }
        }
    }

    /// Delete a trashed file and every version of it for good.
    pub fn purge(&self, actor: &str, ws: &str, id: &str) -> Result<()> {
        self.purge_held(actor, ws, id, &|_, _| Ok(()))
    }
    /// `purge`, with `hold` called on the file as it is in the transaction that deletes it.
    pub fn purge_held(&self, actor: &str, ws: &str, id: &str, hold: &Hold) -> Result<()> {
        self.k.db().write_as(actor, |tx| {
            let f = get_row(tx, ws, id)?;
            if f.state != FileState::Trashed {
                return Err(Error::new(Code::NotAllowedNow, format!("Put {} in the trash first.", f.name)));
            }
            hold(tx, std::slice::from_ref(&f))?;
            self.queue_unused(tx, purge_row(tx, ws, &f)?)
        })
    }
    /// Everything in the trash, for good, in one transaction: `hold` sees exactly what goes, and
    /// what arrives there later is not in it.
    pub fn empty_trash(&self, actor: &str, ws: &str, hold: &Hold) -> Result<u32> {
        self.k.db().write_as(actor, |tx| {
            let all = trashed_in(tx, ws)?;
            hold(tx, &all)?;
            let mut shas = vec![];
            for f in &all {
                shas.extend(purge_row(tx, ws, f)?);
            }
            self.queue_unused(tx, shas)?;
            Ok(all.len() as u32)
        })
    }

    /// Move or rename a file or folder.
    pub fn rename(&self, actor: &str, ws: &str, from: &str, to: &str) -> Result<Vec<File>> {
        self.rename_reviewed(actor, ws, from, to, None)
    }

    pub(crate) fn rename_reviewed(
        &self,
        actor: &str,
        ws: &str,
        from: &str,
        to: &str,
        review: Option<&MoveReview>,
    ) -> Result<Vec<File>> {
        let src = self.locate(ws, from)?;
        let dst = self.locate(ws, to)?;
        if src.rel.is_root() || dst.rel.is_root() {
            return Err(Error::invalid("Choose a file or folder to move, and where to."));
        }
        if !src.disk.exists() {
            return Err(Error::new(Code::NotFound, format!("There is nothing at {}.", src.rel)));
        }
        let same_thing = src.rel.key() == dst.rel.key();
        if dst.disk.exists() && !same_thing {
            return Err(Error::conflict(format!("Something called {} is already there.", dst.rel))
                .recovery("Choose another name."));
        }
        if dst.rel.within(&src.rel) && !same_thing {
            return Err(Error::invalid("A folder cannot move into itself."));
        }
        let was_dir = src.disk.is_dir();
        if was_dir {
            self.reconcile(ws, &src.rel)?;
        } else {
            self.sync(ws, &src, "outside")?;
        }
        let rows = if was_dir {
            self.live_under(ws, &src.rel)?
        } else {
            self.by_path(ws, &src.rel)?.into_iter().collect()
        };
        // A reviewed move must never silently recreate a vanished destination.
        let parent = if review.is_some() {
            Some(self.locate(ws, dst.rel.parent().as_str())?)
        } else {
            if let Some(dir) = dst.disk.parent() {
                make_dirs(&dst.base, dir)?;
            }
            None
        };
        self.k.db().write_as(actor, |tx| {
            for f in &rows {
                let current = get_row(tx, ws, &f.id)?;
                if current.state != FileState::Live || current.path != f.path || current.version != f.version
                {
                    return Err(Error::not_found("file", &f.id));
                }
            }
            crate::kept::refuse_any(tx, &rows)?;
            if !same_thing && dst.disk.exists() {
                return Err(Error::conflict(format!("Something called {} is already there.", dst.rel))
                    .recovery("Choose another name."));
            }
            if let (Some(check), Some(parent)) = (review, &parent) {
                let source_matches = match (&check.file_id, check.version, &check.folder) {
                    (Some(id), Some(version), None) => {
                        !was_dir
                            && src.disk.is_file()
                            && matches!(rows.as_slice(), [f] if &f.id == id && f.version == version)
                    }
                    (None, None, Some(folder)) => was_dir && folder.matches(ws, &src),
                    _ => false,
                };
                let destination_matches = match &check.destination {
                    Some(folder) => folder.matches(ws, parent),
                    None => (parent.rel.is_root() || parent.rel == src.rel.parent()) && parent.disk.is_dir(),
                };
                if !source_matches || !destination_matches {
                    return Err(Error::conflict(
                        "The file or folder changed. Open the folder and try again.",
                    ));
                }
            }
            move_disk(&src, &dst)?;
            if was_dir {
                tx.emit(NewEvent::new(ws, "files", "folder_moved", ws, json!({})))?;
            }
            for f in &rows {
                let p = RelPath::parse(&f.path)?.rebase(&src.rel, &dst.rel)?;
                tx.execute(
                    "UPDATE files SET path=?, key=?, name=?, updated_at=? WHERE id=?",
                    params![p.as_str(), p.key(), p.name(), tx.now, f.id],
                )?;
                tx.execute("UPDATE files_fts SET path=? WHERE file_id=?", params![p.as_str(), f.id])?;
                tx.emit(NewEvent::new(
                    ws,
                    "files",
                    "moved",
                    &f.id,
                    json!({"from": f.path, "path": p.as_str()}),
                ))?;
            }
            rows.iter().map(|f| get_row(tx, ws, &f.id)).collect()
        })
    }

    /// Copy a file or a folder's files. The copies start their own history.
    pub fn copy(&self, actor: &str, ws: &str, from: &str, to: &str) -> Result<Vec<File>> {
        let src = self.locate(ws, from)?;
        let dst = self.locate(ws, to)?;
        if dst.disk.exists() {
            return Err(Error::conflict(format!("Something called {} is already there.", dst.rel)));
        }
        if dst.rel.within(&src.rel) {
            return Err(Error::invalid("A folder cannot be copied into itself."));
        }
        let rows = if src.disk.is_dir() {
            self.reconcile(ws, &src.rel)?;
            self.live_under(ws, &src.rel)?
        } else {
            self.sync(ws, &src, "outside")?.into_iter().collect()
        };
        let mut out = Vec::new();
        for f in rows {
            let p = RelPath::parse(&f.path)?.rebase(&src.rel, &dst.rel)?;
            let tmp = std::env::temp_dir().join(format!(".chausar-copy-{}", uuid::Uuid::new_v4().simple()));
            std::fs::copy(self.content_path(ws, &f, None)?, &tmp)?;
            out.push(self.adopt(
                actor,
                ws,
                p.as_str(),
                &tmp,
                WriteOpts { note: Some(format!("copied from {}", f.path)), ..Default::default() },
            )?);
        }
        Ok(out)
    }
}

impl MoveFolder {
    fn matches(&self, ws: &str, loc: &Located) -> bool {
        if !loc.disk.is_dir() {
            return false;
        }
        match (&self.folder_ids, crate::store::folder_ids(ws, loc)) {
            (Some(expected), Some(current)) => *expected == current,
            (None, None) => self.modified == crate::store::mtime_of(&loc.disk),
            _ => false,
        }
    }
}

fn move_disk(src: &Located, dst: &Located) -> Result<()> {
    match std::fs::rename(&src.disk, &dst.disk) {
        Ok(()) => Ok(()),
        // Linked folders can be on another disk: copy, then remove.
        Err(_) if src.disk.is_file() => {
            std::fs::copy(&src.disk, &dst.disk)?;
            std::fs::remove_file(&src.disk)?;
            Ok(())
        }
        Err(e) => Err(Error::new(Code::Unavailable, "That folder could not be moved there.").detail(e)),
    }
}

fn restored_name(p: &RelPath) -> Result<RelPath> {
    let name = p.name();
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s, format!(".{e}")),
        _ => (name, String::new()),
    };
    p.parent().join(&format!("{stem} (restored {}){ext}", &uuid::Uuid::new_v4().simple().to_string()[..6]))
}

fn contains_unversioned(dir: &std::path::Path) -> bool {
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { return true };
        for e in rd.flatten() {
            let Ok(ft) = e.file_type() else { continue };
            if ft.is_symlink() || e.file_name() == ".git" {
                return true;
            }
            if ft.is_dir() {
                stack.push(e.path());
            }
        }
    }
    false
}

/// Called in the transaction that takes files away, with exactly those files.
pub type Hold = dyn Fn(&rusqlite::Connection, &[File]) -> Result<()> + Send + Sync;

pub(crate) fn live_under_in(c: &rusqlite::Connection, ws: &str, rel: &RelPath) -> Result<Vec<File>> {
    let mut q =
        c.prepare_cached("SELECT * FROM files WHERE workspace_id=? AND state='live' ORDER BY path")?;
    let rows = q.query_map([ws], load_file)?.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows.into_iter().filter(|f| RelPath::parse(&f.path).is_ok_and(|p| p.within(rel))).collect())
}
/// Every file in the trash, newest first, with no limit: emptying it takes all of them.
pub(crate) fn trashed_in(c: &rusqlite::Connection, ws: &str) -> Result<Vec<File>> {
    let mut q = c.prepare_cached(
        "SELECT * FROM files WHERE workspace_id=? AND state='trashed' ORDER BY trashed_at DESC, id",
    )?;
    Ok(q.query_map([ws], load_file)?.collect::<rusqlite::Result<_>>()?)
}
pub(crate) fn purge_row(tx: &chausar_kernel::Tx, ws: &str, f: &File) -> Result<Vec<String>> {
    let shas = {
        let mut q = tx.prepare("SELECT sha256 FROM file_versions WHERE file_id=?")?;
        q.query_map([&f.id], |r| r.get(0))?.collect::<rusqlite::Result<Vec<String>>>()?
    };
    tx.advance::<FileMachine>(&f.id, FileEvent::Purge, None)?;
    tx.execute("DELETE FROM file_versions WHERE file_id=?", [&f.id])?;
    crate::snapshot::drop_studio_checkpoints(tx, ws, &f.id)?;
    tx.emit(NewEvent::new(ws, "files", "purged", &f.id, json!({"path": f.path})))?;
    Ok(shas)
}
