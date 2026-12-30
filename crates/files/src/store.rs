//! The file store: real folders on disk, a row per file, and every version's bytes kept once by
//! content hash under `<home>/blobs`.
//!
//! The disk is the truth for what a file holds now. Anything that changed it behind our back (an
//! editor, a sync client, a script) is noticed by `sync` and recorded as a version `by: "outside"`.
//! Every method here is blocking; operations call them through `blocking`.

pub mod reply;

use crate::mime;
use crate::model::{
    Entry, EntryKind, File, FileEvent, FileMachine, FileState, LinkedFolder, Usage, Version, load_file,
};
use crate::paths::{LINKED, Located, RelPath, Roots, TEMP_PREFIX, key_of};
use chausar_kernel::{Code, Ctx, Error, Kernel, Ms, NewEvent, Result, Tx, new_id};
use rusqlite::{OptionalExtension, params};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

/// Default space for one workspace's files and their history.
pub const DEFAULT_QUOTA: u64 = 20 * 1024 * 1024 * 1024;
/// Text up to this size is indexed for search directly.
const INDEX_TEXT_MAX: u64 = 2 * 1024 * 1024;
/// Names never listed or versioned.
pub fn ignored(name: &str) -> bool {
    name.starts_with(TEMP_PREFIX) || matches!(name, ".DS_Store" | ".git" | "Thumbs.db" | "desktop.ini")
}

#[derive(Clone)]
pub struct Store {
    pub(crate) k: Kernel,
}

/// How a write should treat what is already there.
#[derive(Debug, Clone, Default)]
pub struct WriteOpts {
    /// Refuse unless the current version is this one (`0` means the file must not exist yet).
    pub expect_version: Option<u32>,
    pub note: Option<String>,
}

type WriteCheck<'a> = dyn Fn(&rusqlite::Connection) -> Result<()> + 'a;

struct WriteGuard<'a> {
    authority: Option<&'a Ctx>,
    draft_missing: Option<&'a [String]>,
    check: &'a WriteCheck<'a>,
}

struct Placement<'a> {
    authority: Option<&'a Ctx>,
    check: &'a dyn Fn(&Tx, Option<&File>) -> Result<()>,
    publish: &'a dyn Fn() -> Result<()>,
    draft: Option<&'a [String]>,
}

impl Store {
    pub fn new(k: Kernel) -> Self {
        Store { k }
    }

    // ---- places -------------------------------------------------------------------------

    pub fn ws_dir(&self, ws: &str) -> Result<PathBuf> {
        if ws.is_empty() || !ws.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return Err(Error::invalid("That workspace id is not valid."));
        }
        let p = self.k.home().dir("files")?.join(ws);
        if !p.exists() {
            // Only a workspace that exists gets a folder: a mistyped id must not make one.
            self.k.db().read(|c| chausar_kernel::base::workspace(c, ws).map(|_| ()))?;
            std::fs::create_dir_all(&p)?;
        }
        Ok(p)
    }
    pub fn links(&self, ws: &str) -> Result<Vec<LinkedFolder>> {
        self.k.db().read(|c| {
            let mut q = c.prepare_cached(
                "SELECT name, disk_path, created_at FROM file_links WHERE workspace_id=? ORDER BY name",
            )?;
            let rows = q.query_map([ws], |r| {
                let name: String = r.get(0)?;
                Ok(LinkedFolder {
                    path: format!("{LINKED}/{name}"),
                    name,
                    disk_path: r.get(1)?,
                    created_at: r.get(2)?,
                })
            })?;
            Ok(rows.collect::<rusqlite::Result<_>>()?)
        })
    }
    pub fn roots(&self, ws: &str) -> Result<Roots> {
        Ok(Roots {
            files: self.ws_dir(ws)?,
            linked: self.links(ws)?.into_iter().map(|l| (l.name, PathBuf::from(l.disk_path))).collect(),
        })
    }
    pub fn locate(&self, ws: &str, path: &str) -> Result<Located> {
        self.roots(ws)?.resolve(&RelPath::parse(path)?)
    }
    fn blob_dir(&self) -> Result<PathBuf> {
        self.k.home().dir("blobs")
    }
    pub fn blob_path(&self, sha: &str) -> Result<PathBuf> {
        if sha.len() != 64 || !sha.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(Error::internal(format!("bad content hash {sha}")));
        }
        Ok(self.blob_dir()?.join(&sha[..2]).join(sha))
    }

    /// Copy outside the write lock, then let the caller check access before putting the bytes
    /// into history. A denied upload leaves no unreferenced copy behind.
    fn with_blob<T>(
        &self,
        src: &Path,
        sha: &str,
        place: impl FnOnce(&dyn Fn() -> Result<()>) -> Result<T>,
    ) -> Result<T> {
        let dst = self.blob_path(sha)?;
        if dst.exists() {
            return place(&|| {
                // Erasure may have removed the last old reference while this writer waited.
                if !dst.exists() {
                    std::fs::copy(src, &dst)?;
                }
                Ok(())
            });
        }
        let dir = dst.parent().ok_or_else(|| Error::internal("blob without folder"))?;
        std::fs::create_dir_all(dir)?;
        let tmp = dir.join(format!("{TEMP_PREFIX}{}", uuid::Uuid::new_v4().simple()));
        let result = std::fs::copy(src, &tmp)
            .map_err(Error::from)
            .and_then(|_| place(&|| Ok(std::fs::rename(&tmp, &dst)?)));
        if result.is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
        result
    }

    // ---- reading rows -------------------------------------------------------------------

    pub fn get(&self, ws: &str, id: &str) -> Result<File> {
        self.k.db().read(|c| get_row(c, ws, id))
    }
    pub fn by_path(&self, ws: &str, rel: &RelPath) -> Result<Option<File>> {
        self.k.db().read(|c| {
            Ok(c.query_row(
                "SELECT * FROM files WHERE workspace_id=? AND key=? AND state='live'",
                params![ws, rel.key()],
                load_file,
            )
            .optional()?)
        })
    }
    /// A live file by id or path, brought up to date with the disk.
    /// Say that a file is a draft (and what it lacks) or withheld; with none of the three, clear it.
    pub fn mark(
        &self,
        ws: &str,
        id: &str,
        draft: bool,
        missing: &[String],
        withheld: Option<&str>,
    ) -> Result<File> {
        let missing = if missing.is_empty() { None } else { Some(serde_json::to_string(missing)?) };
        self.k.db().write(|tx| {
            let n = tx.execute(
                "UPDATE files SET draft=?, missing=?, withheld=? WHERE id=? AND workspace_id=?",
                params![draft, missing, withheld, id, ws],
            )?;
            if n == 0 {
                return Err(Error::not_found("file", id));
            }
            get_row(tx, ws, id)
        })
    }
    pub fn find(&self, ws: &str, id: Option<&str>, path: Option<&str>) -> Result<File> {
        let f = match (id, path) {
            (Some(id), _) => self.get(ws, id)?,
            (None, Some(p)) => {
                let loc = self.locate(ws, p)?;
                return self.sync(ws, &loc, "outside")?.ok_or_else(|| {
                    Error::new(Code::NotFound, format!("There is no file at {}.", loc.rel))
                        .recovery("Check the path with files.list.")
                });
            }
            (None, None) => return Err(Error::invalid("Say which file: give its id or path.")),
        };
        if f.state != FileState::Live {
            return Ok(f);
        }
        let loc = self.locate(ws, &f.path)?;
        Ok(self.sync(ws, &loc, "outside")?.unwrap_or(f))
    }
    pub fn versions(&self, ws: &str, id: &str) -> Result<Vec<Version>> {
        self.k.db().read(|c| {
            get_row(c, ws, id)?;
            let mut q =
                c.prepare_cached("SELECT * FROM file_versions WHERE file_id=? ORDER BY version DESC")?;
            let rows = q.query_map([id], |r| {
                let by: String = r.get("by")?;
                let note = crate::forget::drafts::display_note(&by, r.get("note")?);
                Ok(Version {
                    version: r.get("version")?,
                    sha256: r.get("sha256")?,
                    size: r.get::<_, i64>("size")? as u64,
                    path: r.get("path")?,
                    by,
                    note,
                    at: r.get("at")?,
                })
            })?;
            Ok(rows.collect::<rusqlite::Result<_>>()?)
        })
    }
    /// A model may open a file long after we hand it a path. A live path can be
    /// overwritten in that gap. Use only the immutable copy of a still-available file.
    pub fn attachment_path(&self, ws: &str, f: &File) -> Result<PathBuf> {
        let changed = || Error::conflict("An attachment changed. Check the file and attach it again.");
        if f.workspace_id != ws || f.state != FileState::Live || f.draft || f.withheld.is_some() {
            return Err(changed());
        }
        let blob = self.content_path(ws, f, Some(f.version))?;
        if hash_file(&blob)? != (f.sha256.clone(), f.size) {
            return Err(changed());
        }
        // Reading a missing live path can have just moved its old row to the trash.
        let current = self.get(ws, &f.id)?;
        if current.state != FileState::Live
            || current.draft
            || current.withheld.is_some()
            || current.version != f.version
            || current.sha256 != f.sha256
        {
            return Err(changed());
        }
        Ok(blob)
    }
    /// Where the bytes of `version` (or the current one) are, for reading or streaming.
    pub fn content_path(&self, ws: &str, f: &File, version: Option<u32>) -> Result<PathBuf> {
        if ws != f.workspace_id {
            return Err(Error::not_found("file", &f.id));
        }
        let want = version.unwrap_or(f.version);
        // Even the current version may have changed by the time a reader opens
        // this path. An explicit revision must never resolve to the live file.
        if version.is_none() && f.state == FileState::Live {
            let loc = self.locate(ws, &f.path)?;
            if loc.disk.is_file() {
                return Ok(loc.disk);
            }
        }
        let (sha, size): (String, u64) = self
            .k
            .db()
            .read(|c| {
                Ok(c.query_row(
                    "SELECT v.sha256, v.size FROM file_versions v JOIN files f ON f.id=v.file_id
                     WHERE v.file_id=? AND v.version=? AND f.workspace_id=?",
                    params![f.id, want, ws],
                    |r| Ok((r.get(0)?, r.get::<_, i64>(1)? as u64)),
                )
                .optional()?)
            })?
            .ok_or_else(|| Error::new(Code::NotFound, format!("{} has no version {want}.", f.name)))?;
        self.version_blob(&f.id, &sha, size)
    }

    fn version_blob(&self, id: &str, sha: &str, size: u64) -> Result<PathBuf> {
        let path = self.blob_path(sha)?;
        let bucket = path.parent().ok_or_else(|| Error::internal("blob without folder"))?;
        let meta = std::fs::symlink_metadata(&path)?;
        if !meta.is_file()
            || meta.len() != size
            || !std::fs::symlink_metadata(bucket)?.is_dir()
            || !std::fs::symlink_metadata(self.blob_dir()?)?.is_dir()
        {
            return Err(Error::not_found("file", id));
        }
        Ok(path)
    }

    /// Recheck a chat forward inside the caller's snapshot, without syncing or granting access.
    pub fn forwardable_revision(
        &self,
        db: &rusqlite::Connection,
        ws: &str,
        id: &str,
        version: u32,
        sha: &str,
    ) -> Result<Option<File>> {
        let Some(f) = workspace_revision(db, ws, id, version, sha)? else { return Ok(None) };
        let recorded: Option<Ms> = db
            .query_row(
                "SELECT f.mtime FROM files f JOIN file_versions v ON v.file_id=f.id
             WHERE f.id=?1 AND v.version=?2 AND v.sha256=?3 AND v.size=f.size",
                params![id, version, sha],
                |r| r.get(0),
            )
            .optional()?;
        let home = self.k.home().root();
        let files = home.join("files");
        let base = files.join(ws);
        if !std::fs::symlink_metadata(&files).is_ok_and(|m| m.is_dir())
            || !std::fs::symlink_metadata(&base).is_ok_and(|m| m.is_dir())
        {
            return Ok(None);
        }
        let path = Roots { files: base, linked: vec![] }.resolve(&RelPath::parse(&f.path)?)?.disk;
        if recorded != Some(mtime_of(&path))
            || !std::fs::symlink_metadata(&path).is_ok_and(|m| m.is_file() && m.len() == f.size)
            || self.version_blob(id, sha, f.size).is_err()
        {
            return Ok(None);
        }
        Ok(Some(f))
    }

    pub fn read_bytes(&self, ws: &str, f: &File, version: Option<u32>, max: u64) -> Result<Vec<u8>> {
        let p = self.content_path(ws, f, version)?;
        let len = std::fs::metadata(&p)?.len();
        if len > max {
            return Err(Error::invalid(format!(
                "{} is {} and too large to read in one go.",
                f.name,
                human(len)
            ))
            .recovery("Download it, or ask for a preview or its text instead."));
        }
        Ok(std::fs::read(p)?)
    }

    // ---- writing ------------------------------------------------------------------------

    /// Write `bytes` at `path`, creating folders, keeping the old version.
    pub fn write(&self, actor: &str, ws: &str, path: &str, bytes: &[u8], o: WriteOpts) -> Result<File> {
        self.write_inner(actor, ws, path, bytes, o, None)
    }

    pub(crate) fn write_authorized(
        &self,
        c: &Ctx,
        path: &str,
        bytes: &[u8],
        o: WriteOpts,
        expected_id: Option<&str>,
    ) -> Result<File> {
        let ws = c.workspace()?;
        let rel = RelPath::parse(path)?;
        let check = |db: &rusqlite::Connection| {
            if let Some(id) = expected_id {
                let current = get_row(db, ws, id)?;
                if current.state != FileState::Live || key_of(&current.path) != rel.key() {
                    return Err(version_changed(&rel, current.version));
                }
            }
            Ok(())
        };
        self.write_inner(
            &c.actor.to_string(),
            ws,
            path,
            bytes,
            o,
            Some(&WriteGuard { authority: Some(c), draft_missing: None, check: &check }),
        )
    }

    /// Publish Money's preview and its draft marker together, after rechecking the rendered record.
    pub fn write_money_draft(
        &self,
        c: &chausar_kernel::Ctx,
        path: &str,
        bytes: &[u8],
        draft: &crate::forget::drafts::Origin<'_>,
        missing: &[String],
        check: &WriteCheck<'_>,
    ) -> Result<File> {
        let ws = c.workspace()?;
        if !matches!(&c.actor, chausar_kernel::Actor::System { name } if name == "money") {
            return Err(Error::internal("draft preview requires Money"));
        }
        crate::terminals::busy::check(c, &json!({"path": path}))?;
        let note = draft.note();
        let loc = self.locate(ws, path)?;
        let existing = self.sync(ws, &loc, "outside")?;
        if let Some(f) = &existing
            && !self.k.db().read(|db| crate::forget::drafts::owns_preview(db, &f.id, &note))?
        {
            return Err(version_changed(&loc.rel, f.version));
        }
        self.write_inner(
            "system:money",
            ws,
            path,
            bytes,
            WriteOpts { expect_version: Some(existing.as_ref().map_or(0, |f| f.version)), note: Some(note) },
            Some(&WriteGuard { authority: None, draft_missing: Some(missing), check }),
        )
    }

    fn write_inner(
        &self,
        actor: &str,
        ws: &str,
        path: &str,
        bytes: &[u8],
        o: WriteOpts,
        guard: Option<&WriteGuard<'_>>,
    ) -> Result<File> {
        let loc = self.locate(ws, path)?;
        let tmp = self.temp_beside(&loc)?;
        let r = (|| {
            let mut f = std::fs::File::create(&tmp)?;
            f.write_all(bytes)?;
            f.sync_all()?;
            self.place(actor, ws, &loc, &tmp, o, None, guard)
        })();
        let _ = std::fs::remove_file(&tmp);
        r
    }
    /// Move a finished temporary file (an upload, a download, a render) into place at `path`.
    pub fn adopt(&self, actor: &str, ws: &str, path: &str, src: &Path, o: WriteOpts) -> Result<File> {
        self.adopt_checked(actor, ws, path, src, o, None)
    }
    pub(crate) fn adopt_checked(
        &self,
        actor: &str,
        ws: &str,
        path: &str,
        src: &Path,
        o: WriteOpts,
        access: Option<crate::http::UploadAccess>,
    ) -> Result<File> {
        self.adopt_inner(actor, ws, path, src, o, access, None)
    }

    pub(crate) fn adopt_held(
        &self,
        actor: &str,
        ws: &str,
        path: &str,
        src: &Path,
        o: WriteOpts,
        check: &WriteCheck<'_>,
    ) -> Result<File> {
        let out = self.adopt_inner(
            actor,
            ws,
            path,
            src,
            o,
            None,
            Some(&WriteGuard { authority: None, draft_missing: None, check }),
        );
        let _ = std::fs::remove_file(src);
        out
    }

    #[allow(clippy::too_many_arguments)]
    fn adopt_inner(
        &self,
        actor: &str,
        ws: &str,
        path: &str,
        src: &Path,
        o: WriteOpts,
        access: Option<crate::http::UploadAccess>,
        guard: Option<&WriteGuard<'_>>,
    ) -> Result<File> {
        let loc = self.locate(ws, path)?;
        let tmp = self.temp_beside(&loc)?;
        if std::fs::rename(src, &tmp).is_err()
            && let Err(error) = std::fs::copy(src, &tmp)
        {
            let _ = std::fs::remove_file(&tmp);
            return Err(error.into());
        }
        let r = self.place(actor, ws, &loc, &tmp, o, access, guard);
        let _ = std::fs::remove_file(&tmp);
        r
    }
    fn temp_beside(&self, loc: &Located) -> Result<PathBuf> {
        if loc.rel.is_root() || loc.rel.components().count() < 2 && key_of(loc.rel.as_str()) == key_of(LINKED)
        {
            return Err(Error::invalid("Give the file a name inside a folder."));
        }
        let dir = loc.disk.parent().ok_or_else(|| Error::invalid("Give the file a name."))?;
        make_dirs(&loc.base, dir)?;
        if loc.disk.is_dir() {
            return Err(Error::conflict(format!("{} is a folder.", loc.rel)));
        }
        Ok(dir.join(format!("{TEMP_PREFIX}{}", uuid::Uuid::new_v4().simple())))
    }
    /// Keep `tmp`'s bytes, check quota and versions, then rename it over `loc` and record it.
    #[allow(clippy::too_many_arguments)]
    fn place(
        &self,
        actor: &str,
        ws: &str,
        loc: &Located,
        tmp: &Path,
        o: WriteOpts,
        access: Option<crate::http::UploadAccess>,
        guard: Option<&WriteGuard<'_>>,
    ) -> Result<File> {
        let draft = guard.and_then(|g| g.draft_missing);
        // A write that says which version it expects checks, renames and records as one step: two of them
        // at the same moment for one new name cannot both find it free.
        static EXPECTING: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _one_at_a_time = o.expect_version.map(|_| EXPECTING.lock().unwrap_or_else(|e| e.into_inner()));
        self.k.db().read(|c| crate::kept::refuse_key(c, ws, &loc.rel.key(), loc.rel.as_str()))?;
        let (sha, size) = hash_file(tmp)?;
        if let Some((digest, count)) = access.as_ref().and_then(|a| a.received.as_ref())
            && (digest != &sha || *count != size)
        {
            return Err(Error::invalid("The upload was cut short."));
        }
        // Only a create-only upload can have a receipt. Concurrent retries are serialized
        // by EXPECTING. Never disclose a receipt to a different device or a former reader.
        let upload_key = access.as_ref().and_then(|a| a.upload_key.clone());
        if let (Some(key), Some(access)) = (&upload_key, &access) {
            let mismatch = || {
                Error::new(
                    Code::NotAllowedNow,
                    "This upload no longer matches the saved file. Check Files and attach it again.",
                )
            };
            let receipt = || {
                self.k.db().write_as(actor, |tx| {
                    access.check(tx, ws)?;
                    let saved = tx
                        .query_row(
                            "SELECT * FROM files WHERE workspace_id=? AND upload_key=?",
                            params![ws, key],
                            load_file,
                        )
                        .optional()?;
                    if let Some(f) = &saved
                        && (f.state != FileState::Live
                            || f.version != 1
                            || f.draft
                            || !f.missing.is_empty()
                            || f.withheld.is_some()
                            || f.by != actor
                            || f.path != loc.rel.as_str()
                            || f.sha256 != sha
                            || f.size != size)
                    {
                        return Err(mismatch());
                    }
                    Ok(saved)
                })
            };
            if let Some(f) = receipt()? {
                if !std::fs::symlink_metadata(&loc.disk).is_ok_and(|m| m.is_file())
                    || !hash_file(&loc.disk).is_ok_and(|(hash, bytes)| hash == sha && bytes == size)
                    || self.attachment_path(ws, &f).is_err()
                {
                    return Err(mismatch());
                }
                // Reading a large file can take time. Neither the file nor the workspace
                // grants were locked while hashing. Never return the earlier snapshot.
                return receipt()?.filter(|live| live.id == f.id).ok_or_else(mismatch);
            }
        }
        if access.is_some() {
            // Reusing a content-addressed copy must not bless a damaged history.
            let blob = self.blob_path(&sha)?;
            if crate::cleanup::blob_exists(&blob)? && hash_file(&blob)? != (sha.clone(), size) {
                return Err(Error::new(
                    Code::NotAllowedNow,
                    "This upload no longer matches the saved file. Check Files and attach it again.",
                ));
            }
        }
        let seen = if let Some(want) = o.expect_version {
            let found = self.sync_checked(ws, loc, "outside", access.as_ref())?;
            let now = found.as_ref().map_or(0, |f| f.version);
            if now != want {
                return Err(version_changed(&loc.rel, now));
            }
            found
        } else {
            None
        };
        let mime = mime::sniff(loc.rel.name(), &head_of(tmp)?);
        let mtime = mtime_of(tmp);
        self.with_blob(tmp, &sha, |commit| {
            let check = |tx: &Tx, old: Option<&File>| {
                if let Some(access) = &access {
                    access.check(tx, ws)?;
                }
                Self::check_quota(tx, ws, &sha, size)?;
                crate::kept::refuse_key(tx, ws, &loc.rel.key(), loc.rel.as_str())?;
                if let Some(want) = o.expect_version
                    && (old.map_or(0, |f| f.version) != want
                        || old.map(|f| &f.id) != seen.as_ref().map(|f| &f.id))
                {
                    return Err(version_changed(&loc.rel, old.map_or(0, |f| f.version)));
                }
                if let Some(guard) = guard {
                    (guard.check)(tx)?;
                }
                if draft.is_some()
                    && let Some(f) = old
                    && (!crate::forget::drafts::owns_preview(
                        tx,
                        &f.id,
                        o.note.as_deref().unwrap_or_default(),
                    )? || hash_file(&loc.disk)? != (f.sha256.clone(), f.size))
                {
                    return Err(version_changed(&loc.rel, f.version));
                }
                Ok(())
            };
            let publish = || {
                // A create-only upload or draft must never take over a name created
                // outside Files while its bytes were being checked.
                if (draft.is_some() || access.is_some()) && o.expect_version == Some(0) {
                    std::fs::hard_link(tmp, &loc.disk).map_err(|e| {
                        if e.kind() == std::io::ErrorKind::AlreadyExists {
                            version_changed(&loc.rel, 1)
                        } else {
                            e.into()
                        }
                    })?;
                    if let Err(e) = commit() {
                        let _ = std::fs::remove_file(&loc.disk);
                        return Err(e);
                    }
                } else {
                    commit()?;
                    std::fs::rename(tmp, &loc.disk)?;
                }
                Ok(())
            };
            #[cfg(test)]
            write_revocation_tests::before_placement(&self.k);
            self.record(
                actor,
                ws,
                &loc.rel,
                &sha,
                size,
                &mime,
                mtime,
                o.note.as_deref(),
                upload_key.as_deref(),
                Some(&Placement {
                    authority: guard.and_then(|g| g.authority),
                    check: &check,
                    publish: &publish,
                    draft,
                }),
            )
        })
    }

    /// Make the row for `rel` say it holds `sha`, adding a version if that is new.
    #[allow(clippy::too_many_arguments)]
    fn record(
        &self,
        actor: &str,
        ws: &str,
        rel: &RelPath,
        sha: &str,
        size: u64,
        mime: &str,
        mtime: Ms,
        note: Option<&str>,
        upload_key: Option<&str>,
        placement: Option<&Placement<'_>>,
    ) -> Result<File> {
        let index_now = mime::is_text(mime) && size <= INDEX_TEXT_MAX;
        let record = |tx: &Tx| {
            let old = tx
                .query_row(
                    "SELECT * FROM files WHERE workspace_id=? AND key=? AND state='live'",
                    params![ws, rel.key()],
                    load_file,
                )
                .optional()?;
            if let Some(p) = placement {
                (p.check)(tx, old.as_ref())?;
            }
            let (id, version, kind) = match old {
                Some(o) if o.sha256 == sha => {
                    tx.execute(
                        "UPDATE files SET mtime=?, path=?, name=? WHERE id=?",
                        params![mtime, rel.as_str(), rel.name(), o.id],
                    )?;
                    if let Some(p) = placement {
                        if let Some(draft) = p.draft {
                            mark_draft(tx, &o.id, draft)?;
                        }
                        (p.publish)()?;
                    }
                    let f = get_row(tx, ws, &o.id)?;
                    return Ok((f, crate::kept::is_paper(tx, &o)?));
                }
                Some(o) => (o.id, o.version + 1, "updated"),
                None => (new_id("file"), 1, "created"),
            };
            if version == 1 {
                tx.execute(
                    "INSERT INTO files(id,workspace_id,path,key,name,mime,size,sha256,version,state,by,mtime,created_at,updated_at,upload_key) VALUES(?,?,?,?,?,?,?,?,1,'live',?,?,?,?,?)",
                    params![id, ws, rel.as_str(), rel.key(), rel.name(), mime, size as i64, sha, actor, mtime, tx.now, tx.now, upload_key],
                )?;
            } else {
                tx.execute(
                    "UPDATE files SET path=?, name=?, mime=?, size=?, sha256=?, version=?, by=?, mtime=?, updated_at=? WHERE id=?",
                    params![rel.as_str(), rel.name(), mime, size as i64, sha, version, actor, mtime, tx.now, id],
                )?;
            }
            tx.execute(
                "INSERT INTO file_versions(file_id,version,sha256,size,path,by,note,at) VALUES(?,?,?,?,?,?,?,?)",
                params![id, version, sha, size as i64, rel.as_str(), actor, note, tx.now],
            )?;
            tx.emit(NewEvent::new(
                ws,
                "files",
                kind,
                &id,
                json!({"path": rel.as_str(), "version": version, "by": actor}),
            ))?;
            if let Some(draft) = placement.and_then(|p| p.draft) {
                mark_draft(tx, &id, draft)?;
            }
            let f = get_row(tx, ws, &id)?;
            let paper = crate::kept::is_paper(tx, &f)?;
            if paper {
                tx.execute("DELETE FROM files_fts WHERE workspace_id=? AND file_id=?", params![ws, id])?;
            } else if !index_now && crate::documents::text::extractable(mime) {
                tx.enqueue(
                    chausar_kernel::NewJob::new(
                        ws,
                        crate::index::JOB,
                        json!({"file_id": id, "version": version}),
                    )
                    .dedupe(format!("files.index:{id}:{version}")),
                )?;
            }
            if let Some(p) = placement {
                (p.publish)()?;
            }
            Ok((f, paper))
        };
        // Check the operation's live authority in the writer that records and renames the file.
        let (f, paper) = match placement.and_then(|p| p.authority) {
            Some(c) => c.write(record),
            None => self.k.db().write_as(actor, record),
        }?;
        if paper {
            return Ok(f);
        }
        let body = if index_now {
            std::fs::read(self.blob_path(sha)?)
                .map(|b| String::from_utf8_lossy(&b).into_owned())
                .unwrap_or_default()
        } else {
            String::new()
        };
        self.k.db().write(|tx| {
            let current = get_row(tx, ws, &f.id).ok();
            if current.is_some_and(|now| now.state == FileState::Live && now.version == f.version) {
                crate::index::put(tx, &f, &body)?;
            }
            Ok(())
        })?;
        Ok(f)
    }

    /// Bring the row for one location in line with the disk. Returns the live file, if any.
    pub fn sync(&self, ws: &str, loc: &Located, actor: &str) -> Result<Option<File>> {
        self.sync_checked(ws, loc, actor, None)
    }

    fn sync_checked(
        &self,
        ws: &str,
        loc: &Located,
        actor: &str,
        access: Option<&crate::http::UploadAccess>,
    ) -> Result<Option<File>> {
        let row = self.by_path(ws, &loc.rel)?;
        let meta = match std::fs::symlink_metadata(&loc.disk) {
            Ok(m) if m.is_file() => m,
            Ok(_) => return Ok(None),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                if let Some(f) = row {
                    // Removed outside Chausar: the last version is safe in the store, so it goes to the trash.
                    return self.k.db().write_as(actor, |tx| {
                        if let Some(access) = access {
                            access.check(tx, ws)?;
                        }
                        if get_row(tx, ws, &f.id).is_ok_and(|now| {
                            now.state == FileState::Live && now.version == f.version && now.path == f.path
                        }) {
                            // The reply may have committed while its live copy was
                            // being installed. Do not treat that gap as a deletion.
                            reply::retry(tx, self.k.home().root(), &f.id)?;
                            match std::fs::symlink_metadata(&loc.disk) {
                                Ok(meta) if meta.is_file() => return Ok(Some(f)),
                                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                                    trash_row(tx, ws, &f.id, "removed outside Chausar")?
                                }
                                _ => {}
                            }
                        }
                        Ok(None)
                    });
                }
                return Ok(None);
            }
            Err(e) => return Err(e.into()),
        };
        if ignored(loc.rel.name()) {
            return Ok(None);
        }
        let mtime = mtime_of(&loc.disk);
        if let Some(f) = &row
            && f.size == meta.len()
            && self.row_mtime(&f.id)? == mtime
        {
            return Ok(row);
        }
        let (sha, size) = hash_file(&loc.disk)?;
        let mime = if let Some(f) = &row
            && f.sha256 == sha
        {
            f.mime.clone()
        } else {
            mime::sniff(loc.rel.name(), &head_of(&loc.disk)?)
        };
        let saved = self.with_blob(&loc.disk, &sha, |commit| {
            let check = |tx: &Tx, old: Option<&File>| {
                if let Some(access) = access {
                    access.check(tx, ws)?;
                }
                if old.map(|f| (&f.id, f.version)) != row.as_ref().map(|f| (&f.id, f.version))
                    || !std::fs::symlink_metadata(&loc.disk).is_ok_and(|m| m.is_file() && m.len() == size)
                    || mtime_of(&loc.disk) != mtime
                {
                    return Err(version_changed(&loc.rel, old.map_or(0, |f| f.version)));
                }
                Ok(())
            };
            self.record(
                actor,
                ws,
                &loc.rel,
                &sha,
                size,
                &mime,
                mtime,
                Some("changed outside Chausar"),
                None,
                Some(&Placement { authority: None, check: &check, publish: commit, draft: None }),
            )
        });
        match saved {
            Ok(f) => Ok(Some(f)),
            Err(e) if e.code == Code::Conflict => self.by_path(ws, &loc.rel),
            Err(e) => Err(e),
        }
    }
    fn row_mtime(&self, id: &str) -> Result<Ms> {
        self.k.db().read(|c| Ok(c.query_row("SELECT mtime FROM files WHERE id=?", [id], |r| r.get(0))?))
    }

    /// Walk a folder and record every outside change under it. Returns how many files it saw.
    pub fn reconcile(&self, ws: &str, rel: &RelPath) -> Result<u32> {
        let roots = self.roots(ws)?;
        let top = roots.resolve(rel)?;
        let mut seen = 0;
        let mut stack = vec![(top.rel.clone(), top.disk.clone())];
        while let Some((r, d)) = stack.pop() {
            let Ok(rd) = std::fs::read_dir(&d) else { continue };
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().to_string();
                let Ok(ft) = e.file_type() else { continue };
                if ignored(&name)
                    || ft.is_symlink()
                    || (r.is_root() && top.rel.is_root() && key_of(&name) == key_of(LINKED))
                {
                    continue;
                }
                let Ok(child) = r.join(&name) else { continue };
                if ft.is_dir() {
                    stack.push((child, e.path()));
                } else if ft.is_file() {
                    let loc = Located { rel: child, disk: e.path(), base: top.base.clone() };
                    if let Err(err) = self.sync(ws, &loc, "outside") {
                        tracing::warn!(path = %loc.rel, error = ?err, "could not record a file");
                    }
                    seen += 1;
                }
            }
        }
        // Rows whose files disappeared while we were not looking.
        let gone: Vec<File> = self.k.db().read(|c| {
            let mut q = c.prepare_cached("SELECT * FROM files WHERE workspace_id=? AND state='live'")?;
            let rows = q.query_map([ws], load_file)?.collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(rows.into_iter().filter(|f| RelPath::parse(&f.path).is_ok_and(|p| p.within(rel))).collect())
        })?;
        for f in gone {
            if let Ok(loc) = roots.resolve(&RelPath::parse(&f.path)?)
                && !loc.disk.exists()
            {
                self.sync(ws, &loc, "outside")?;
            }
        }
        Ok(seen)
    }

    /// One folder's contents, folders first.
    pub fn list(&self, ws: &str, rel: &RelPath) -> Result<Vec<Entry>> {
        let roots = self.roots(ws)?;
        let mut out = Vec::new();
        if key_of(rel.as_str()) == key_of(LINKED) {
            for (name, disk) in &roots.linked {
                out.push(Entry {
                    kind: EntryKind::Folder,
                    path: format!("{LINKED}/{name}"),
                    name: name.clone(),
                    size: 0,
                    modified: mtime_of(disk),
                    file: None,
                    folder_ids: None,
                    linked: true,
                    repository: disk.join(".git").exists(),
                });
            }
            return Ok(out);
        }
        let loc = roots.resolve(rel)?;
        if !loc.disk.is_dir() {
            if loc.disk.exists() {
                return Err(Error::invalid(format!("{} is a file, not a folder.", loc.rel)));
            }
            if rel.is_root() {
                return Ok(out);
            }
            return Err(Error::new(Code::NotFound, format!("There is no folder at {}.", rel)));
        }
        let parents = folder_ids(ws, &loc);
        for e in std::fs::read_dir(&loc.disk)?.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            let Ok(ft) = e.file_type() else { continue };
            if ignored(&name) || ft.is_symlink() || (rel.is_root() && key_of(&name) == key_of(LINKED)) {
                continue;
            }
            let Ok(child) = loc.rel.join(&name) else { continue };
            if ft.is_dir() {
                out.push(Entry {
                    kind: EntryKind::Folder,
                    modified: mtime_of(&e.path()),
                    repository: e.path().join(".git").exists(),
                    path: child.to_string(),
                    name,
                    size: 0,
                    file: None,
                    folder_ids: parents.as_ref().and_then(|ids| {
                        let mut trail = ids.clone();
                        trail.push(directory_id(ws, &e.path())?);
                        Some(trail)
                    }),
                    linked: false,
                });
            } else if ft.is_file() {
                let l = Located { rel: child.clone(), disk: e.path(), base: loc.base.clone() };
                let f = self.sync(ws, &l, "outside")?;
                out.push(Entry {
                    kind: EntryKind::File,
                    size: f.as_ref().map_or(0, |f| f.size),
                    modified: mtime_of(&e.path()),
                    path: child.to_string(),
                    name,
                    folder_ids: None,
                    file: f,
                    linked: false,
                    repository: false,
                });
            }
        }
        if rel.is_root() && !roots.linked.is_empty() {
            out.push(Entry {
                kind: EntryKind::Folder,
                path: LINKED.into(),
                name: LINKED.into(),
                size: 0,
                modified: 0,
                file: None,
                folder_ids: None,
                linked: true,
                repository: false,
            });
        }
        out.sort_by(|a, b| {
            (a.kind == EntryKind::File)
                .cmp(&(b.kind == EntryKind::File))
                .then_with(|| key_of(&a.name).cmp(&key_of(&b.name)))
        });
        Ok(out)
    }

    pub fn mkdir(&self, actor: &str, ws: &str, path: &str) -> Result<Entry> {
        let loc = self.locate(ws, path)?;
        if loc.rel.is_root() {
            return Err(Error::invalid("Name the new folder."));
        }
        if loc.disk.is_file() {
            return Err(Error::conflict(format!("A file called {} is already there.", loc.rel)));
        }
        if !loc.disk.is_dir() {
            self.k.db().write_as(actor, |tx| {
                make_dirs(&loc.base, &loc.disk)?;
                tx.emit(NewEvent::new(ws, "files", "folder_created", ws, json!({})))?;
                Ok(())
            })?;
        }
        Ok(Entry {
            folder_ids: folder_ids(ws, &loc),
            kind: EntryKind::Folder,
            name: loc.rel.name().into(),
            path: loc.rel.to_string(),
            size: 0,
            modified: mtime_of(&loc.disk),
            file: None,
            linked: false,
            repository: false,
        })
    }

    // ---- space --------------------------------------------------------------------------

    pub fn quota(&self, ws: &str) -> Result<u64> {
        self.k.db().read(|c| {
            Ok(c.query_row("SELECT bytes FROM file_quotas WHERE workspace_id=?", [ws], |r| {
                r.get::<_, i64>(0)
            })
            .optional()?
            .map_or(DEFAULT_QUOTA, |b| b as u64))
        })
    }
    pub fn usage(&self, ws: &str) -> Result<Usage> {
        let quota_bytes = self.quota(ws)?;
        self.k.db().read(|c| {
            let (files, live): (i64, i64) = c.query_row(
                "SELECT count(*), coalesce(sum(size),0) FROM (
                   SELECT size FROM files WHERE workspace_id=?1 AND state='live'
                   UNION ALL SELECT length(body) FROM file_shared_versions AS f WHERE workspace_id=?1
                   AND version=(SELECT max(version) FROM file_shared_versions WHERE workspace_id=f.workspace_id AND id=f.id))",
                [ws],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?;
            let trashed: i64 = c.query_row(
                "SELECT count(*) FROM files WHERE workspace_id=? AND state='trashed'",
                [ws],
                |r| r.get(0),
            )?;
            let stored = Self::stored_bytes(c, ws)?;
            Ok(Usage {
                live_bytes: live as u64,
                stored_bytes: stored,
                quota_bytes,
                files: files as u64,
                trashed: trashed as u64,
            })
        })
    }
    fn stored_bytes(db: &rusqlite::Connection, ws: &str) -> Result<u64> {
        // Regular blobs are deduplicated. Shared versions each keep their own bytes.
        let used: i64 = db.query_row(
            "SELECT coalesce(sum(size),0) +
                (SELECT coalesce(sum(length(body)),0) FROM file_shared_versions WHERE workspace_id=?1)
             FROM (SELECT DISTINCT v.sha256, v.size FROM file_versions v
                   JOIN files f ON f.id=v.file_id WHERE f.workspace_id=?1)",
            [ws],
            |r| r.get(0),
        )?;
        Ok(used.max(0) as u64)
    }
    // Check inside the transaction that adds the revision. Concurrent uploads
    // without a version precondition must not both spend the last available bytes.
    fn check_quota(tx: &Tx, ws: &str, sha: &str, size: u64) -> Result<()> {
        if tx.prepare_cached(
            "SELECT 1 FROM file_versions v JOIN files f ON f.id=v.file_id WHERE f.workspace_id=? AND v.sha256=? LIMIT 1",
        )?.exists(params![ws, sha])? {
            return Ok(());
        }
        Self::check_space(tx, ws, size)
    }
    pub(crate) fn check_space(tx: &Tx, ws: &str, size: u64) -> Result<()> {
        let quota = tx
            .query_row("SELECT bytes FROM file_quotas WHERE workspace_id=?", [ws], |r| r.get::<_, i64>(0))
            .optional()?
            .map_or(DEFAULT_QUOTA, |n| n.max(0) as u64);
        let used = Self::stored_bytes(tx, ws)?;
        if size > quota.saturating_sub(used) || used > quota {
            return Err(Error::new(
                Code::BudgetExceeded,
                format!("This workspace's file space is full ({} of {}).", human(used), human(quota)),
            )
            .recovery("Empty the trash, remove old files, or raise the limit in Settings."));
        }
        Ok(())
    }
}

/// Check an exact revision and its current restrictions under the caller's
/// write lock, e.g. immediately before admitting a copy to the media library.
/// Return its original workspace-relative name, never a path on the host.
pub fn copyable_revision(
    c: &rusqlite::Connection,
    ws: &str,
    id: &str,
    version: u32,
    sha256: &str,
) -> Result<Option<String>> {
    let f = get_row(c, ws, id)?;
    if f.state != FileState::Live || f.draft || !f.missing.is_empty() || f.withheld.is_some() {
        return Ok(None);
    }
    Ok(c.query_row(
        "SELECT path FROM file_versions WHERE file_id=? AND version=? AND sha256=?",
        params![id, version, sha256],
        |r| r.get(0),
    )
    .optional()?)
}

/// Last check under the dispatcher's write lock. This never reads file
/// contents or grants access. The sender must already have read the exact
/// bytes under the acting user's permissions.
pub fn sendable_revision(
    c: &rusqlite::Connection,
    ws: &str,
    id: &str,
    version: u32,
    sha256: &str,
    path: &str,
    name: &str,
) -> Result<bool> {
    let f = get_row(c, ws, id)?;
    Ok(f.state == FileState::Live
        && !f.draft
        && f.missing.is_empty()
        && f.withheld.is_none()
        && f.version == version
        && f.sha256 == sha256
        && f.path == path
        && f.name == name)
}

/// A currently shareable revision in the workspace's own file store. A
/// linked directory or a hidden path is not a workspace transfer source.
pub fn workspace_revision(
    c: &rusqlite::Connection,
    ws: &str,
    id: &str,
    version: u32,
    sha256: &str,
) -> Result<Option<File>> {
    let f = get_row(c, ws, id)?;
    let path = RelPath::parse(&f.path)?;
    Ok((f.state == FileState::Live
        && !f.draft
        && f.missing.is_empty()
        && f.withheld.is_none()
        && f.version == version
        && f.sha256 == sha256
        && !path.components().any(|p| p.starts_with('.'))
        && !path.components().next().is_some_and(|p| p.eq_ignore_ascii_case(LINKED)))
    .then_some(f))
}

fn version_changed(rel: &RelPath, now: u32) -> Error {
    Error::conflict(format!("{rel} changed since you read it (now version {now})."))
        .recovery("Read it again, merge your change, and write with the new version.")
        .data(json!({"version": now}))
}

fn mark_draft(tx: &Tx, id: &str, missing: &[String]) -> Result<()> {
    let missing = if missing.is_empty() { None } else { Some(serde_json::to_string(missing)?) };
    tx.execute("UPDATE files SET draft=1, missing=? WHERE id=?", params![missing, id])?;
    Ok(())
}

pub(crate) fn get_row(c: &rusqlite::Connection, ws: &str, id: &str) -> Result<File> {
    c.query_row("SELECT * FROM files WHERE id=? AND workspace_id=?", params![id, ws], load_file)
        .optional()?
        .ok_or_else(|| Error::not_found("file", id))
}

/// Move a row to the trash. Its bytes stay in the blob store.
pub(crate) fn trash_row(tx: &Tx, ws: &str, id: &str, why: &str) -> Result<()> {
    tx.advance::<FileMachine>(id, FileEvent::Trash, Some(why))?;
    tx.execute("UPDATE files SET trashed_at=? WHERE id=?", params![tx.now, id])?;
    tx.execute("DELETE FROM files_fts WHERE file_id=?", [id])?;
    tx.emit(NewEvent::new(ws, "files", "trashed", id, json!({"why": why})))?;
    Ok(())
}

/// Create `dir` and its parents, refusing to leave `base` or pass through links.
pub(crate) fn make_dirs(base: &Path, dir: &Path) -> Result<()> {
    let rest = dir.strip_prefix(base).map_err(|_| Error::internal("folder outside its base"))?;
    let mut cur = base.to_path_buf();
    std::fs::create_dir_all(&cur)?;
    for c in rest.components() {
        cur.push(c);
        match std::fs::symlink_metadata(&cur) {
            Ok(m) if m.file_type().is_symlink() => {
                return Err(Error::new(
                    Code::Denied,
                    "That path goes through a shortcut (symbolic link), which Chausar does not follow.",
                ));
            }
            Ok(m) if m.is_dir() => {}
            Ok(_) => {
                return Err(Error::conflict(format!(
                    "A file is in the way of the folder {}.",
                    cur.display()
                )));
            }
            Err(_) => match std::fs::create_dir(&cur) {
                Ok(()) => {}
                // Two files at once into a new folder: the other one made it. A shortcut is still
                // not a folder here.
                Err(e)
                    if e.kind() == std::io::ErrorKind::AlreadyExists
                        && std::fs::symlink_metadata(&cur).is_ok_and(|m| m.is_dir()) => {}
                Err(e) => return Err(e.into()),
            },
        }
    }
    Ok(())
}

// No path hashes (guessable names), inode numbers or machine paths on the client.
// Birth time distinguishes a new directory even if its inode has been recycled.
#[cfg(unix)]
fn directory_id(ws: &str, disk: &Path) -> Option<String> {
    use std::os::unix::fs::MetadataExt;
    let meta = std::fs::symlink_metadata(disk).ok()?;
    if !meta.is_dir() || meta.ino() == 0 {
        return None;
    }
    let born = meta.created().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos();
    let digest = Sha256::digest(format!("folder/{ws}/{}/{}/{born}", meta.dev(), meta.ino()));
    Some(hex::encode(&digest[..16]))
}
#[cfg(not(unix))]
fn directory_id(_: &str, _: &Path) -> Option<String> {
    None
}

pub(crate) fn folder_ids(ws: &str, loc: &Located) -> Option<Vec<String>> {
    if loc.rel.components().next().is_some_and(|name| key_of(name) == key_of(LINKED)) {
        return None;
    }
    let mut disk = loc.base.clone();
    let mut ids = Vec::new();
    for part in loc.disk.strip_prefix(&loc.base).ok()?.components() {
        disk.push(part);
        ids.push(directory_id(ws, &disk)?);
    }
    Some(ids)
}

pub fn hash_file(p: &Path) -> Result<(String, u64)> {
    let mut f = std::fs::File::open(p)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 256 * 1024];
    let mut n = 0u64;
    loop {
        let k = f.read(&mut buf)?;
        if k == 0 {
            break;
        }
        h.update(&buf[..k]);
        n += k as u64;
    }
    Ok((hex::encode(h.finalize()), n))
}
pub(crate) fn head_of(p: &Path) -> Result<Vec<u8>> {
    let mut f = std::fs::File::open(p)?;
    let mut buf = vec![0u8; 4096];
    let n = f.read(&mut buf)?;
    buf.truncate(n);
    Ok(buf)
}
pub(crate) fn mtime_of(p: &Path) -> Ms {
    std::fs::metadata(p)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_millis() as Ms)
}
pub fn human(n: u64) -> String {
    const UNITS: [&str; 5] = ["bytes", "KB", "MB", "GB", "TB"];
    let mut v = n as f64;
    let mut i = 0;
    while v >= 1024.0 && i < UNITS.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 { format!("{n} bytes") } else { format!("{v:.1} {}", UNITS[i]) }
}

#[cfg(test)]
mod write_revocation_tests;

#[cfg(test)]
mod tests {
    use super::make_dirs;

    #[tokio::test]
    async fn a_disconnected_upload_worker_does_not_publish_its_complete_body() {
        use chausar_kernel::{Actor, testkit};
        let k = testkit::kernel(vec![
            Box::new(chausar_server::ServerModule::default()),
            Box::new(crate::FilesModule::default()),
        ])
        .await;
        let store = super::Store::new(k.clone());
        let ws = testkit::first_workspace(&k);
        let tmp = k.home().dir("tmp").unwrap().join("finished");
        std::fs::write(&tmp, b"arrived but cancelled").unwrap();
        let access = crate::http::UploadAccess {
            admitted: chausar_server::Admitted { actor: Actor::Owner, device: None },
            owner_draft: false,
            expected_access: None,
            upload_key: None,
            received: None,
            interrupted: Default::default(),
        };
        // No receipt means this upload has only the final check just before publication.
        drop(access.interrupted.clone().drop_guard());
        let result = store.adopt_checked(
            "owner",
            &ws,
            "Attachments/finished.txt",
            &tmp,
            Default::default(),
            Some(access),
        );
        assert_eq!(result.unwrap_err().message, "The upload was cut short.");
        assert!(!tmp.exists());
        let folder = store.ws_dir(&ws).unwrap().join("Attachments");
        assert_eq!(std::fs::read_dir(folder).unwrap().count(), 0);
        k.shutdown().await;
    }

    /// Two files sent at once into a folder that is not there yet: both find it made.
    #[test]
    fn a_new_folder_made_by_two_at_once_is_there_for_both() {
        let home = tempfile::tempdir().unwrap();
        for round in 0..200 {
            let dir = home.path().join(format!("r{round}/Attachments/new"));
            let start = std::sync::Barrier::new(8);
            std::thread::scope(|s| {
                let all: Vec<_> = (0..8)
                    .map(|_| {
                        s.spawn(|| {
                            start.wait();
                            make_dirs(home.path(), &dir).map_err(|e| e.message)
                        })
                    })
                    .collect();
                for t in all {
                    assert_eq!(t.join().unwrap(), Ok(()));
                }
            });
            assert!(dir.is_dir());
        }
    }
}
