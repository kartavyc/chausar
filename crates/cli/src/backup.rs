//! Backups, restore and recovery from a damaged database.
//!
//! A backup is a folder `<home>/backups/chausar-<ms>/` holding a consistent copy of the database,
//! a copy of the files it names (`data/`, listed in `files.list`) and `manifest.json` with sizes,
//! SHA-256 digests, the schema and the key check value. Secrets inside stay sealed. Local browser
//! sign-ins and the engine key stay on the engine (see docs/operations.md, "Backup and recovery").
//! The backup is made as `<name>.partial` and renamed when whole.
//!
//! Restore checks every digest and SQLite's own integrity check before touching anything, needs
//! the engine stopped, and moves the current database and files aside to `<home>/replaced/`
//! instead of deleting them.

#[cfg(test)]
mod account_tests;
#[cfg(test)]
mod browser_signin_tests;
mod files;
pub mod inspection;
pub mod objects;
pub mod review;
pub use files::NoRoom;

use anyhow::{Context, anyhow, bail};
use chausar_kernel::rusqlite::{self, Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

pub const DB: &str = "chausar.sqlite";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Manifest {
    pub format: u32,
    pub engine_version: String,
    pub created_at: i64,
    pub bytes: u64,
    pub sha256: String,
    /// `module:version` for every applied migration.
    pub schema: Vec<String>,
    #[serde(default)]
    pub key: Option<serde_json::Value>,
    /// The files copied with the database. `None` in backups made before files were included:
    /// bringing one of those back leaves the files as they are.
    #[serde(default)]
    pub files: Option<files::Summary>,
}

#[derive(Debug, Clone, Serialize)]
pub struct BackupInfo {
    pub dir: PathBuf,
    pub created_at: i64,
    pub bytes: u64,
}

fn now() -> i64 {
    chausar_kernel::Clock::System.now()
}
pub fn sha256_bytes(b: &[u8]) -> String {
    hex::encode(Sha256::digest(b))
}
pub fn sha256_file(path: &Path) -> anyhow::Result<String> {
    let mut f = std::fs::File::open(path)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = std::io::Read::read(&mut f, &mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(hex::encode(h.finalize()))
}
fn schema(c: &Connection) -> anyhow::Result<Vec<String>> {
    let mut q = c.prepare("SELECT module||':'||version FROM schema_migrations ORDER BY module, version")?;
    Ok(q.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)
}
fn open_ro(path: &Path) -> rusqlite::Result<Connection> {
    let c = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    c.busy_timeout(std::time::Duration::from_secs(10))?;
    Ok(c)
}

/// Make a backup. Uses the running kernel's connection pool when given, otherwise opens the file.
pub fn create(home: &Path, k: Option<&chausar_kernel::Kernel>) -> anyhow::Result<BackupInfo> {
    let db = home.join(DB);
    if !db.exists() {
        bail!("there is no data to back up in {}", home.display());
    }
    let size = std::fs::metadata(&db)?.len();
    if let Some(free) = crate::daemon::free_space(home)
        && free < size.saturating_mul(2) + crate::daemon::LOW_DISK / 4
    {
        return Err(anyhow!(NoRoom(format!(
            "There is not enough free space on the disk for a backup: {} MB free, about {} MB needed. Free some space and try again.",
            free / 1_000_000,
            (size * 2) / 1_000_000 + 50
        ))));
    }
    let backups = home.join("backups");
    // What a backup stopped part way left behind (the process was killed) is not a backup.
    for e in std::fs::read_dir(&backups).into_iter().flatten().flatten() {
        if e.file_name().to_string_lossy().ends_with(PARTIAL) {
            let _ = std::fs::remove_dir_all(e.path());
        }
    }
    let previous = list(home).into_iter().find(|(_, m)| m.files.is_some()).map(|(b, _)| b.dir);
    let at = now();
    let done = backups.join(format!("chausar-{at}"));
    let dir = backups.join(format!("chausar-{at}{PARTIAL}"));
    std::fs::create_dir_all(&dir)?;
    let made = make(home, k, &dir, previous.as_deref(), size, at);
    let manifest = match made {
        Ok(m) => m,
        Err(e) => {
            let _ = std::fs::remove_dir_all(&dir);
            return Err(e);
        }
    };
    std::fs::rename(&dir, &done)?;
    Ok(BackupInfo {
        dir: done,
        created_at: at,
        bytes: manifest.bytes + manifest.files.as_ref().map_or(0, |f| f.bytes),
    })
}
const PARTIAL: &str = ".partial";

fn make(
    home: &Path,
    k: Option<&chausar_kernel::Kernel>,
    dir: &Path,
    previous: Option<&Path>,
    size: u64,
    at: i64,
) -> anyhow::Result<Manifest> {
    let target = dir.join(DB);
    let made = match k {
        Some(k) => {
            k.db().backup_to(&target).map_err(|e| anyhow!("{e} {}", e.detail.clone().unwrap_or_default()))
        }
        None => open_ro(&home.join(DB))
            .and_then(|c| chausar_kernel::db::snapshot_to(&c, &target))
            .map_err(anyhow::Error::from),
    };
    made.map_err(|e| {
        let full = e.chain().any(|c| c.to_string().contains("disk is full"));
        if full {
            anyhow!(NoRoom(
                "The disk became full while the backup was being made. Nothing of this backup was kept. Free some space and try again."
                    .into()
            ))
        } else {
            e.context("the backup could not be written")
        }
    })?;
    // The database first, the files after it. A file is written as a temporary file, renamed into
    // place (its bytes kept under `blobs` before that) and only then recorded, so every file the
    // database copy names was already on disk when the copy was taken, and is still there when the
    // files are copied a moment later. The other order could miss a file recorded in between. A
    // file changed in between comes back newer than its record says; the store notices that as an
    // outside change, and the version the record names is in `blobs`, which never changes.
    let files = files::copy(home, dir, previous, size)?;
    let c = open_ro(&target)?;
    let manifest = Manifest {
        format: 2,
        engine_version: crate::VERSION.into(),
        created_at: at,
        bytes: std::fs::metadata(&target)?.len(),
        sha256: sha256_file(&target)?,
        schema: schema(&c)?,
        key: std::fs::read(home.join("key.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()),
        files: Some(files),
    };
    drop(c);
    crate::daemon::write_atomic(&dir.join("manifest.json"), &serde_json::to_vec_pretty(&manifest)?).map_err(|e| {
        match e.downcast_ref::<std::io::Error>() {
            Some(io) if files::is_full(io) => anyhow!(NoRoom(
                "The disk became full while the backup was being made. Nothing of this backup was kept. Free some space and try again."
                    .into()
            )),
            _ => e,
        }
    })?;
    Ok(manifest)
}

pub fn list(home: &Path) -> Vec<(BackupInfo, Manifest)> {
    let mut out: Vec<_> = std::fs::read_dir(home.join("backups"))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| !e.file_name().to_string_lossy().ends_with(PARTIAL))
        .filter_map(|e| {
            let m: Manifest =
                serde_json::from_slice(&std::fs::read(e.path().join("manifest.json")).ok()?).ok()?;
            let bytes = m.bytes.checked_add(m.files.as_ref().map_or(0, |f| f.bytes))?;
            Some((BackupInfo { dir: e.path(), created_at: m.created_at, bytes }, m))
        })
        .collect();
    out.sort_by_key(|(b, _)| std::cmp::Reverse(b.created_at));
    out
}
pub fn latest(home: &Path) -> Option<BackupInfo> {
    list(home).into_iter().next().map(|(b, _)| b)
}
pub fn prune(home: &Path, keep: usize) {
    for (b, _) in list(home).into_iter().skip(keep) {
        let _ = std::fs::remove_dir_all(b.dir);
    }
}

/// Checks a backup without changing anything: digests, SQLite's full integrity check, then every
/// file it lists, there and unchanged.
pub fn verify(dir: &Path) -> anyhow::Result<Manifest> {
    let m: Manifest = serde_json::from_slice(
        &std::fs::read(dir.join("manifest.json")).context("this folder is not a Chausar backup")?,
    )
    .context("the backup's manifest is damaged")?;
    verify_manifest(dir, m)
}

fn verify_manifest(dir: &Path, m: Manifest) -> anyhow::Result<Manifest> {
    let db = dir.join(DB);
    let sum = sha256_file(&db).context("the backup has no database file")?;
    if sum != m.sha256 {
        bail!("the backup has changed since it was made (checksum differs); it cannot be trusted");
    }
    // A finished snapshot is self-contained. SQLite must never create
    // shared memory or replay sidecars while the owner inspects a copy.
    for suffix in ["-wal", "-shm", "-journal"] {
        if !matches!(inspection::size(&dir.join(format!("{DB}{suffix}"))), Ok(None)) {
            bail!("the backup database has unfinished changes");
        }
    }
    let mut uri = reqwest::Url::from_file_path(db.canonicalize()?)
        .map_err(|_| anyhow!("cannot open the backup database"))?;
    uri.set_query(Some("immutable=1"));
    let c = Connection::open_with_flags(
        uri.as_str(),
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI,
    )?;
    c.execute_batch("PRAGMA trusted_schema=OFF; PRAGMA query_only=ON; PRAGMA temp_store=MEMORY;")?;
    let check: String = c.query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
    if check != "ok" {
        bail!("the backup's database is damaged: {check}");
    }
    drop(c);
    if let Some(f) = &m.files {
        files::verify(dir, f)?;
    }
    Ok(m)
}

/// Replace the home's database and files with a verified backup. The engine must be stopped;
/// what was there (the database, its journal files and the file trees) moves to
/// `<home>/replaced/<ms>/`. A backup without files leaves the files as they are.
pub fn restore(home: &Path, dir: &Path) -> anyhow::Result<PathBuf> {
    let _lock = match crate::daemon::lock(home)? {
        crate::daemon::Locked::Mine(l) => l,
        crate::daemon::Locked::Theirs(_) => {
            bail!("the engine is running. Stop it first with `chausar stop`, then restore.")
        }
    };
    recover(home)?;
    restore_locked(home, dir)
}

/// What a restore under way wrote down before it touched the database, so that a restore stopped
/// at any point is finished or undone at the next start, never left half done.
pub const RESTORING: &str = "restoring.json";
/// Where the backup's files wait, checked, before they are renamed into place.
const STAGING: &str = "restoring-files";

pub fn restore_pending(home: &Path) -> bool {
    [RESTORING, crate::restore::REQUEST, "chausar.sqlite.restoring", STAGING]
        .iter()
        .any(|name| !matches!(inspection::size(&home.join(name)), Ok(None)))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Journal {
    from: PathBuf,
    kept: PathBuf,
    /// The trees that come from the backup (empty for a backup without files).
    #[serde(default)]
    trees: Vec<String>,
}
const SUFFIXES: [&str; 3] = ["", "-wal", "-shm"];

/// The same, with the home's lock already held.
pub fn restore_locked(home: &Path, dir: &Path) -> anyhow::Result<PathBuf> {
    restore_until(home, dir, u8::MAX)
}
/// Rename `from` to `to`, making `to`'s folder first.
fn move_to(from: &Path, to: &Path) -> anyhow::Result<()> {
    if let Some(p) = to.parent() {
        std::fs::create_dir_all(p)?;
    }
    std::fs::rename(from, to)
        .with_context(|| format!("could not move {} to {}", from.display(), to.display()))
}
/// The steps of a restore; `until` stops after that step as a crash would (for tests).
fn restore_until(home: &Path, dir: &Path, until: u8) -> anyhow::Result<PathBuf> {
    restore_verified(home, dir, verify(dir)?, until, || Ok(()))
}

// Recovery keeps the exact manifest it verified. The staged database and
// file copies are checked against it again before the first rename.
fn restore_verified(
    home: &Path,
    dir: &Path,
    m: Manifest,
    until: u8,
    unchanged: impl FnOnce() -> anyhow::Result<()>,
) -> anyhow::Result<PathBuf> {
    if let (Some(k), Ok(cur)) = (&m.key, std::fs::read(home.join("key.json")))
        && let Ok(cur) = serde_json::from_slice::<serde_json::Value>(&cur)
        && cur.get("check") != k.get("check")
    {
        tracing::warn!(
            "this backup's saved passwords were locked with a different key; they will need to be entered again"
        );
    }
    if m.files.is_none() {
        tracing::warn!(
            "this backup was made before files were part of backups; the files stay as they are now"
        );
    }
    // 1. The copies go next to the data first, checked, while nothing has changed yet.
    let tmp = home.join(format!("{DB}.restoring"));
    let staging = home.join(STAGING);
    let _ = std::fs::remove_dir_all(&staging);
    let undo = |e: anyhow::Error| {
        let _ = std::fs::remove_file(&tmp);
        let _ = std::fs::remove_dir_all(&staging);
        e
    };
    std::fs::copy(dir.join(DB), &tmp).context("could not copy the backup into place").map_err(undo)?;
    if sha256_file(&tmp)? != m.sha256 {
        return Err(undo(anyhow!(
            "the copy did not match the backup (the disk may be full or failing); nothing was changed"
        )));
    }
    carry_over(home, &tmp).map_err(undo)?;
    clear_restored_credentials(&tmp).map_err(undo)?;
    if let Some(f) = &m.files {
        files::stage(dir, f, &staging).map_err(undo)?;
    }
    if until == 1 {
        return Ok(tmp);
    }
    // 2. Written down. 3. The current database moves aside, 4. then the current files. 5. The
    // backup's files take their place, and 6. its database last: once that is in, it is done.
    unchanged().map_err(undo)?;
    let parent = home.join("replaced");
    std::fs::create_dir_all(&parent)?;
    let kept = parent.join(now().to_string());
    std::fs::create_dir(&kept)?;
    let trees = m.files.as_ref().map(|f| f.trees.clone()).unwrap_or_default();
    let j = Journal { from: dir.to_path_buf(), kept: kept.clone(), trees: trees.clone() };
    crate::daemon::write_atomic(&home.join(RESTORING), &serde_json::to_vec_pretty(&j)?)?;
    if until == 2 {
        return Ok(kept);
    }
    for suffix in SUFFIXES {
        let f = home.join(format!("{DB}{suffix}"));
        if f.exists() {
            std::fs::rename(&f, kept.join(format!("{DB}{suffix}")))?;
        }
    }
    if until == 3 {
        return Ok(kept);
    }
    for t in &trees {
        let here = home.join(t);
        if std::fs::symlink_metadata(&here).is_ok() {
            move_to(&here, &kept.join(t))?;
        }
    }
    if until == 4 {
        return Ok(kept);
    }
    for t in &trees {
        move_to(&staging.join(t), &home.join(t))?;
    }
    if until == 5 {
        return Ok(kept);
    }
    std::fs::rename(&tmp, home.join(DB))?;
    if until == 6 {
        return Ok(kept);
    }
    clear_replaced_local_state(&kept.join(DB))?;
    finish(home);
    std::fs::remove_file(home.join(RESTORING))?;
    Ok(kept)
}

fn clear_restored_credentials(path: &Path) -> anyhow::Result<()> {
    let mut db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    chausar_server::clear_restored_account_credentials(&mut db)
        .context("could not clear account credentials from the restored database")?;
    clear_local_state(&db).context("could not clear device-local state from the restored database")
}

fn clear_local_state(db: &Connection) -> rusqlite::Result<()> {
    if chausar_kernel::db::clear_local_snapshot_state(db)? > 0 {
        // These are offline copies. Rebuild to clear earlier freed pages and fold away the WAL.
        db.execute_batch("PRAGMA journal_mode=DELETE; VACUUM;")?;
    }
    Ok(())
}

fn clear_replaced_local_state(path: &Path) -> anyhow::Result<()> {
    if !path.exists() {
        return Ok(());
    }
    let result = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE)
        .and_then(|db| clear_local_state(&db));
    match result {
        // A restore can replace a damaged file. Keep it available for database recovery.
        Err(rusqlite::Error::SqliteFailure(e, _))
            if matches!(e.code, rusqlite::ErrorCode::DatabaseCorrupt | rusqlite::ErrorCode::NotADatabase) =>
        {
            Ok(())
        }
        result => result.context("could not clear device-local state from the replaced database"),
    }
}

fn finish(home: &Path) {
    let _ = std::fs::remove_dir_all(home.join(STAGING));
    let _ = std::fs::remove_file(home.join(DAMAGED));
}

/// A workspace must never be awake in two places. A backup made while one was leaving cannot come
/// back; and what the data says now about workspaces that moved (their holds, the moves, the
/// engines that took them) goes into the backup's copy, so one that moved away since stays asleep
/// here. Done on the copy before anything is swapped, so it is part of the one step.
fn carry_over(home: &Path, copy: &Path) -> anyhow::Result<()> {
    let c = Connection::open(copy)?;
    let has = |c: &Connection, db: &str, t: &str| -> bool {
        c.query_row(&format!("SELECT 1 FROM {db}.sqlite_master WHERE type='table' AND name=?"), [t], |_| {
            Ok(())
        })
        .is_ok()
    };
    if has(&c, "main", "holds")
        && c.query_row("SELECT 1 FROM holds WHERE why='leaving'", [], |_| Ok(())).is_ok()
    {
        bail!(
            "this backup was made while a workspace was moving to another computer, so it cannot be brought back; choose an older or newer one"
        );
    }
    let cur = home.join(DB);
    if !cur.exists() {
        return Ok(());
    }
    // Escape the path before adding SQLite options. A literal # or ? in
    // the home must not silently attach a different, empty database.
    let mut uri = reqwest::Url::from_file_path(home.canonicalize()?.join(DB))
        .map_err(|_| anyhow!("cannot open the current database for restore"))?;
    uri.set_query(Some("mode=ro"));
    c.execute("ATTACH DATABASE ? AS cur", [uri.as_str()])?;
    let columns = |db: &str, t: &str| -> rusqlite::Result<Vec<String>> {
        let mut q = c.prepare(&format!("SELECT name FROM {db}.pragma_table_info(?)"))?;
        q.query_map([t], |r| r.get(0))?.collect()
    };
    let came = came_since(&c)?;
    if !came.is_empty() {
        bail!(
            "{} came here from another computer after this backup; take a newer backup, or move it away first",
            came.join(", ")
        );
    }
    c.execute_batch("PRAGMA foreign_keys=OFF; BEGIN")?;
    for (t, only) in [
        ("servers", ""),
        ("moves", ""),
        ("workers", ""),
        ("secrets", " WHERE name LIKE 'server:%' OR name LIKE 'worker:%'"),
        ("holds", " WHERE why IN ('left','arrived') AND workspace_id IN (SELECT id FROM main.workspaces)"),
    ] {
        if !has(&c, "main", t) || !has(&c, "cur", t) {
            continue;
        }
        let theirs = columns("cur", t)?;
        let both: Vec<_> = columns("main", t)?.into_iter().filter(|n| theirs.contains(n)).collect();
        let list = both.iter().map(|n| format!("\"{n}\"")).collect::<Vec<_>>().join(",");
        c.execute(&format!("INSERT OR REPLACE INTO main.{t}({list}) SELECT {list} FROM cur.{t}{only}"), [])?;
    }
    if has(&c, "main", "holds") && has(&c, "main", "workspaces") {
        c.execute(
            "UPDATE workspaces SET state='archived' WHERE id IN (SELECT workspace_id FROM holds WHERE why='left')",
            [],
        )?;
    }
    c.execute_batch("COMMIT")?;
    c.execute("DETACH DATABASE cur", [])?;
    Ok(())
}

/// Names of workspaces that exist now only because they moved here (or were taken back) after the
/// backup was made: bringing the backup back would lose them. `main` is the backup, `cur` now.
fn came_since(c: &Connection) -> anyhow::Result<Vec<String>> {
    let has = |t: &str| {
        c.query_row("SELECT 1 FROM cur.sqlite_master WHERE type='table' AND name=?", [t], |_| Ok(())).is_ok()
    };
    if !has("workspaces") {
        return Ok(vec![]);
    }
    let mut by = vec![];
    if has("transfers") {
        by.push("SELECT workspace_id FROM cur.transfers WHERE direction='in' AND source='move'");
    }
    if has("workers") {
        by.push("SELECT workspace_id FROM cur.workers WHERE state='back'");
    }
    if by.is_empty() {
        return Ok(vec![]);
    }
    let mut q = c.prepare(&format!(
        "SELECT name FROM cur.workspaces WHERE id NOT IN (SELECT id FROM main.workspaces) AND id IN ({})",
        by.join(" UNION ")
    ))?;
    Ok(q.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)
}

/// Why a backup cannot come back as things are now.
#[derive(Debug, PartialEq)]
pub enum Refusal {
    /// It was made while a workspace was leaving for another computer.
    Moving,
    /// These workspaces came here from another computer after it was made.
    CameSince(Vec<String>),
}
impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refusal::Moving => write!(
                f,
                "this backup was made while a workspace was moving to another computer, so it cannot be brought back; choose an older or newer one"
            ),
            Refusal::CameSince(names) => write!(
                f,
                "{} came here from another computer after this backup; take a newer backup, or move it away first",
                names.join(", ")
            ),
        }
    }
}

/// Whether a backup can come back without losing or waking a workspace that moved; checked
/// before the engine stops for it. The same rules hold again when it is carried out.
pub fn refusal(home: &Path, dir: &Path) -> anyhow::Result<Option<Refusal>> {
    let c = open_ro(&dir.join(DB))?;
    if c.query_row("SELECT 1 FROM sqlite_master WHERE type='table' AND name='holds'", [], |_| Ok(())).is_ok()
        && c.query_row("SELECT 1 FROM holds WHERE why='leaving'", [], |_| Ok(())).is_ok()
    {
        return Ok(Some(Refusal::Moving));
    }
    let cur = home.join(DB);
    if cur.exists()
        && c.query_row("SELECT 1 FROM sqlite_master WHERE type='table' AND name='workspaces'", [], |_| Ok(()))
            .is_ok()
    {
        c.execute("ATTACH DATABASE ? AS cur", [format!("file:{}?mode=ro", cur.display())])
            .or_else(|_| c.execute("ATTACH DATABASE ? AS cur", [cur.to_string_lossy()]))?;
        let came = came_since(&c)?;
        if !came.is_empty() {
            return Ok(Some(Refusal::CameSince(came)));
        }
    }
    Ok(None)
}
#[cfg(test)]
pub fn can_come_back(home: &Path, dir: &Path) -> anyhow::Result<()> {
    match refusal(home, dir)? {
        Some(r) => bail!("{r}"),
        None => Ok(()),
    }
}

/// At start, before the database is opened: a restore that was stopped part way is finished when
/// the backup's copy is already in place, and otherwise undone. `Some(true)` when one was finished,
/// `Some(false)` when one was undone, `None` when there was none.
pub fn recover(home: &Path) -> anyhow::Result<Option<bool>> {
    let tmp = home.join(format!("{DB}.restoring"));
    let journal = home.join(RESTORING);
    if inspection::size(&journal).map_err(|_| anyhow!("cannot inspect the restore journal"))?.is_none() {
        // Stopped while the copies were made, before anything was written down: only copies to drop.
        let _ = std::fs::remove_file(&tmp);
        let _ = std::fs::remove_dir_all(home.join(STAGING));
        return Ok(None);
    };
    let j: Journal = serde_json::from_slice(&std::fs::read(journal)?)
        .context("the note of a restore under way is damaged")?;
    if j.kept.parent() != Some(home.join("replaced").as_path())
        || !j.kept.file_name().and_then(|s| s.to_str()).is_some_and(|s| s.parse::<u64>().is_ok())
        || !j.trees.iter().all(|t| files::TREES.contains(&t.as_str()))
        || j.kept.is_symlink()
        || j.kept.join(DB).is_symlink()
        || home.join(DB).is_symlink()
        || tmp.is_symlink()
        || home.join("replaced").is_symlink()
        || home.join(STAGING).is_symlink()
    {
        bail!("cannot identify the original data for this restore");
    }
    let staging = home.join(STAGING);
    let done = !tmp.try_exists()? && home.join(DB).try_exists()?;
    if !done
        && home.join(DAMAGED).try_exists()?
        && !home.join(DB).try_exists()?
        && !j.kept.join(DB).try_exists()?
    {
        bail!("the original database is missing during recovery");
    }
    if !done {
        // Back the way it came: the backup's trees go back to the staging folder (every tree had a
        // folder there, so one missing there is in place), then what was kept aside returns.
        for t in &j.trees {
            let (here, staged, aside) = (home.join(t), staging.join(t), j.kept.join(t));
            if !staged.exists() && std::fs::symlink_metadata(&here).is_ok() {
                move_to(&here, &staged)?;
            }
            if std::fs::symlink_metadata(&aside).is_ok() && std::fs::symlink_metadata(&here).is_err() {
                move_to(&aside, &here)?;
            }
        }
        for suffix in SUFFIXES {
            let (aside, here) = (j.kept.join(format!("{DB}{suffix}")), home.join(format!("{DB}{suffix}")));
            if aside.exists() && !here.exists() {
                std::fs::rename(&aside, &here)?;
            }
        }
        let _ = std::fs::remove_file(&tmp);
        let _ = std::fs::remove_dir_all(&staging);
        // Only empty folders are removed here: anything kept aside that is still there stays.
        for t in &j.trees {
            if let Some(parent) = Path::new(t).parent().filter(|p| !p.as_os_str().is_empty()) {
                let _ = std::fs::remove_dir(j.kept.join(parent));
            }
        }
        let _ = std::fs::remove_dir(&j.kept);
        tracing::warn!(from = %j.from.display(), "a restore was stopped part way; the data is as it was before it");
    } else {
        // An earlier engine may have installed the copy before it knew to clear credentials.
        clear_restored_credentials(&home.join(DB))?;
        clear_replaced_local_state(&j.kept.join(DB))?;
        finish(home);
        tracing::info!(from = %j.from.display(), "a restore stopped at its last step was finished");
    }
    std::fs::remove_file(home.join(RESTORING))?;
    Ok(Some(done))
}

/// Move the database and its WAL files into `<home>/<what>/<ms>/`. Returns that folder.
pub fn set_aside(home: &Path, what: &str) -> anyhow::Result<PathBuf> {
    let parent = home.join(what);
    std::fs::create_dir_all(&parent)?;
    let dest = parent.join(now().to_string());
    std::fs::create_dir(&dest)?;
    // Move the main file last. If a rename fails, put the journals back
    // before returning so a retry cannot silently create a new database.
    let mut moved = Vec::new();
    for suffix in ["-journal", "-shm", "-wal", ""] {
        let name = format!("{DB}{suffix}");
        let from = home.join(&name);
        let to = dest.join(name);
        match std::fs::rename(&from, &to) {
            Ok(()) => moved.push((from, to)),
            Err(e) if !suffix.is_empty() && e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => {
                for (from, to) in moved.into_iter().rev() {
                    std::fs::rename(to, from)?;
                }
                return Err(e.into());
            }
        }
    }
    Ok(dest)
}

pub const DAMAGED: &str = "damaged.json";

/// What `check_database` found.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Damage {
    pub found_at: i64,
    pub problem: String,
    pub latest_backup: Option<PathBuf>,
}

/// Before opening the kernel: is the database readable and intact? A damaged one is left exactly
/// where it is (nothing is overwritten) and recorded in `damaged.json` for the desktop and
/// `chausar status`.
pub fn check_database(home: &Path) -> Result<(), Damage> {
    use std::io::Write;

    let db = home.join(DB);
    // SQLite accepts zero bytes as a new database. Only an absent file in
    // a home without outstanding recovery data may start that way.
    let missing = |name: &str| matches!(inspection::size(&home.join(name)), Ok(None));
    let problem = match inspection::size(&db) {
        Ok(None)
            if missing(DAMAGED)
                && ["-wal", "-shm", "-journal"].iter().all(|s| missing(&format!("{DB}{s}"))) =>
        {
            return Ok(());
        }
        Ok(Some(0)) => "The data file is empty.",
        Ok(Some(_))
            if ["-wal", "-shm", "-journal"]
                .iter()
                .all(|s| inspection::size(&home.join(format!("{DB}{s}"))).is_ok()) =>
        {
            let result = open_ro(&db).and_then(|c| {
                c.execute_batch("PRAGMA trusted_schema=OFF; PRAGMA query_only=ON;")?;
                c.query_row("PRAGMA quick_check(1)", [], |r| r.get::<_, String>(0))
            });
            // SQLite diagnostics can include private table names and values.
            match result {
                Ok(s) if s == "ok" => return Ok(()),
                Ok(_) => "The database failed its integrity check.",
                Err(_) => "The database could not be checked.",
            }
        }
        _ => "The database or one of its files is unavailable.",
    };
    let d = Damage { found_at: now(), problem: problem.into(), latest_backup: latest(home).map(|b| b.dir) };
    // Never follow a link or overwrite an existing file to leave this note.
    if let Ok(mut marker) = std::fs::File::create_new(home.join(DAMAGED)) {
        let _ = marker.write_all(&serde_json::to_vec_pretty(&d).unwrap_or_default());
    }
    Err(d)
}
pub fn explain(home: &Path, d: &Damage) -> String {
    let mut s = format!(
        "Chausar's data file is damaged, so the engine has not started.\n  File: {}\n  Problem: {}\n\nNothing has been deleted or overwritten.\n",
        home.join(DB).display(),
        d.problem
    );
    match &d.latest_backup {
        Some(b) => {
            s += &format!(
                "\nThe latest backup is {}.\nTo use it (the damaged file is kept in {}/replaced/):\n  chausar restore --latest\n",
                b.display(),
                home.display()
            );
        }
        None => s += "\nThere is no backup in this home.\n",
    }
    s += "\nTo keep the damaged file aside and start with empty data instead:\n  chausar recover --fresh\n";
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn home() -> PathBuf {
        let h = std::env::temp_dir().join(format!("chausar-backup-{}", chausar_kernel::new_id("t")));
        std::fs::create_dir_all(&h).unwrap();
        h
    }
    fn make_db(home: &Path, rows: i64) {
        let c = Connection::open(home.join(DB)).unwrap();
        c.execute_batch(
            "CREATE TABLE IF NOT EXISTS schema_migrations(module TEXT, version INTEGER, checksum TEXT, applied_at INTEGER);
             INSERT INTO schema_migrations VALUES('kernel',1,'x',0);
             CREATE TABLE t(x INTEGER);",
        )
        .unwrap();
        for i in 0..rows {
            c.execute("INSERT INTO t VALUES(?)", [i]).unwrap();
        }
    }
    fn count(home: &Path) -> i64 {
        Connection::open(home.join(DB))
            .unwrap()
            .query_row("SELECT count(*) FROM t", [], |r| r.get(0))
            .unwrap()
    }

    #[test]
    fn backup_restore_keeps_the_old_data() {
        let h = home();
        make_db(&h, 3);
        let b = create(&h, None).unwrap();
        Connection::open(h.join(DB)).unwrap().execute("INSERT INTO t VALUES(99)", []).unwrap();
        assert_eq!(count(&h), 4);
        let kept = restore(&h, &b.dir).unwrap();
        assert_eq!(count(&h), 3);
        assert!(kept.join(DB).exists(), "old data kept");
        std::fs::remove_dir_all(h).unwrap();
    }

    #[test]
    fn tampered_backup_is_refused_and_nothing_changes() {
        let h = home();
        make_db(&h, 3);
        let b = create(&h, None).unwrap();
        let mut bytes = std::fs::read(b.dir.join(DB)).unwrap();
        let n = bytes.len() - 10;
        bytes[n] ^= 0xff;
        std::fs::write(b.dir.join(DB), bytes).unwrap();
        let err = restore(&h, &b.dir).unwrap_err().to_string();
        assert!(err.contains("checksum"), "{err}");
        assert_eq!(count(&h), 3);
        assert!(!h.join("replaced").exists());
        std::fs::remove_dir_all(h).unwrap();
    }

    #[test]
    fn damaged_database_is_detected_and_kept() {
        let h = home();
        make_db(&h, 2000);
        create(&h, None).unwrap();
        // Overwrite a page in the middle of the file.
        let mut bytes = std::fs::read(h.join(DB)).unwrap();
        for b in &mut bytes[4096..8192] {
            *b = 0x5a;
        }
        std::fs::write(h.join(DB), &bytes).unwrap();
        let d = check_database(&h).unwrap_err();
        assert!(d.latest_backup.is_some());
        assert!(explain(&h, &d).contains("chausar restore --latest"));
        assert!(h.join(DAMAGED).exists());
        assert_eq!(std::fs::read(h.join(DB)).unwrap(), bytes, "damaged file untouched");
        let b = latest(&h).unwrap();
        let kept = restore(&h, &b.dir).unwrap();
        assert_eq!(count(&h), 2000);
        assert_eq!(std::fs::read(kept.join(DB)).unwrap(), bytes, "damaged file kept aside");
        assert!(!h.join(DAMAGED).exists());
        std::fs::remove_dir_all(h).unwrap();
    }

    /// A restore killed after any step leaves either the old data or the backup's, whole, and
    /// the next start says which.
    #[test]
    fn a_restore_stopped_at_any_step_is_whole_after_the_next_start() {
        for until in 1..=6u8 {
            let h = home();
            make_db(&h, 3);
            let b = create(&h, None).unwrap();
            Connection::open(h.join(DB)).unwrap().execute("INSERT INTO t VALUES(99)", []).unwrap();
            restore_until(&h, &b.dir, until).unwrap();
            let finished = recover(&h).unwrap();
            if until == 1 {
                // Nothing was written down yet: nothing to recover, and the old data is there.
                assert_eq!(finished, None);
                let _ = std::fs::remove_file(h.join(format!("{DB}.restoring")));
            }
            let want = if until == 6 { 3 } else { 4 };
            assert_eq!(count(&h), want, "after step {until}");
            assert_eq!(finished.unwrap_or(false), until == 6, "after step {until}");
            assert!(!h.join(RESTORING).exists());
            assert!(!h.join(format!("{DB}.restoring")).exists());
            assert_eq!(recover(&h).unwrap(), None, "once only");
            std::fs::remove_dir_all(h).unwrap();
        }
    }

    /// A workspace that moved away after the backup stays asleep here when it comes back, and one
    /// that moved in after it keeps the backup from coming back at all.
    #[test]
    fn a_workspace_that_moved_is_never_awake_twice_or_lost() {
        let h = home();
        make_db(&h, 1);
        let ddl = "CREATE TABLE workspaces(id TEXT PRIMARY KEY, name TEXT, state TEXT);
             CREATE TABLE holds(workspace_id TEXT PRIMARY KEY, why TEXT, since INTEGER);
             CREATE TABLE transfers(workspace_id TEXT, direction TEXT, source TEXT);
             INSERT INTO workspaces VALUES('ws_a','Shop','active');";
        Connection::open(h.join(DB)).unwrap().execute_batch(ddl).unwrap();
        let b = create(&h, None).unwrap();
        let now = Connection::open(h.join(DB)).unwrap();
        now.execute_batch(
            "INSERT INTO holds VALUES('ws_a','left',1); UPDATE workspaces SET state='archived';",
        )
        .unwrap();
        drop(now);
        restore(&h, &b.dir).unwrap();
        let c = Connection::open(h.join(DB)).unwrap();
        let (why, state): (String, String) = c
            .query_row("SELECT why, state FROM holds JOIN workspaces ON id=workspace_id", [], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .unwrap();
        assert_eq!((why.as_str(), state.as_str()), ("left", "archived"));
        c.execute_batch(
            "INSERT INTO workspaces VALUES('ws_b','Bakery','active'); INSERT INTO transfers VALUES('ws_b','in','move');",
        )
        .unwrap();
        drop(c);
        let err = restore(&h, &b.dir).unwrap_err().to_string();
        assert!(err.contains("Bakery came here"), "{err}");
        assert!(can_come_back(&h, &b.dir).is_err());
        std::fs::remove_dir_all(h).unwrap();
    }

    fn put(home: &Path, rel: &str, body: &str) {
        let p = home.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, body).unwrap();
    }
    fn read(home: &Path, rel: &str) -> Option<String> {
        std::fs::read_to_string(home.join(rel)).ok()
    }
    /// A home with a database and files in every tree a backup holds.
    fn with_files() -> PathBuf {
        let h = home();
        make_db(&h, 3);
        put(&h, "files/ws_a/Invoices/march.pdf", "march");
        put(&h, "files/ws_a/notes.md", "notes");
        std::fs::create_dir_all(h.join("files/ws_a/Empty folder")).unwrap();
        put(&h, "blobs/ab/abcd", "old version");
        put(&h, "content/blobs/cd/cdef", "picture");
        put(&h, "inbox/msg_abcdef1/letter.pdf", "letter");
        put(&h, "voice/kept/ws_a/rec_1.wav", "sound");
        put(&h, "content/tools/whisper/model.bin", "model");
        put(&h, "programs/codex/home/auth.json", "sign-in");
        put(&h, "engine.key", "key");
        h
    }

    #[test]
    fn files_come_back_as_they_were() {
        let h = with_files();
        let b = create(&h, None).unwrap();
        let m = verify(&b.dir).unwrap();
        let f = m.files.as_ref().unwrap();
        assert_eq!(f.count, 6);
        assert!(b.dir.join("data/files/ws_a/Invoices/march.pdf").exists());
        for never in ["data/content/tools", "data/programs", "engine.key", "data/engine.key"] {
            assert!(!b.dir.join(never).exists(), "{never} is not in a backup");
        }
        // Changed, deleted and new after the backup.
        put(&h, "files/ws_a/notes.md", "changed after");
        std::fs::remove_file(h.join("files/ws_a/Invoices/march.pdf")).unwrap();
        put(&h, "files/ws_a/new.txt", "new");
        put(&h, "inbox/msg_abcdef1/letter.pdf", "other");
        let kept = restore(&h, &b.dir).unwrap();
        assert_eq!(read(&h, "files/ws_a/notes.md").as_deref(), Some("notes"));
        assert_eq!(read(&h, "files/ws_a/Invoices/march.pdf").as_deref(), Some("march"));
        assert_eq!(read(&h, "files/ws_a/new.txt"), None);
        assert!(h.join("files/ws_a/Empty folder").is_dir());
        assert_eq!(read(&h, "inbox/msg_abcdef1/letter.pdf").as_deref(), Some("letter"));
        assert_eq!(read(&h, "voice/kept/ws_a/rec_1.wav").as_deref(), Some("sound"));
        assert_eq!(read(&h, "content/blobs/cd/cdef").as_deref(), Some("picture"));
        // What was there is kept aside, never deleted; what is not in a backup is not touched.
        assert_eq!(read(&kept, "files/ws_a/notes.md").as_deref(), Some("changed after"));
        assert_eq!(read(&kept, "files/ws_a/new.txt").as_deref(), Some("new"));
        assert_eq!(read(&h, "programs/codex/home/auth.json").as_deref(), Some("sign-in"));
        assert_eq!(read(&h, "content/tools/whisper/model.bin").as_deref(), Some("model"));
        assert!(!h.join(STAGING).exists());
        // The backup itself did not change.
        verify(&b.dir).unwrap();
        std::fs::remove_dir_all(h).unwrap();
    }

    #[test]
    fn check_finds_a_missing_or_changed_file() {
        let h = with_files();
        let b = create(&h, None).unwrap();
        std::fs::write(b.dir.join("data/files/ws_a/notes.md"), "notez").unwrap();
        let err = verify(&b.dir).unwrap_err().to_string();
        assert!(err.contains("files/ws_a/notes.md has changed"), "{err}");
        assert!(restore(&h, &b.dir).is_err());
        std::fs::write(b.dir.join("data/files/ws_a/notes.md"), "notes").unwrap();
        verify(&b.dir).unwrap();
        std::fs::remove_file(b.dir.join("data/blobs/ab/abcd")).unwrap();
        let err = verify(&b.dir).unwrap_err().to_string();
        assert!(err.contains("blobs/ab/abcd is missing"), "{err}");
        // Nothing changed in the home after a refused restore.
        assert_eq!(read(&h, "files/ws_a/notes.md").as_deref(), Some("notes"));
        assert!(!h.join("replaced").exists());
        std::fs::remove_dir_all(h).unwrap();
    }

    #[test]
    fn unchanged_files_come_from_the_previous_backup_not_the_live_folder() {
        let h = with_files();
        let first = create(&h, None).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(5));
        put(&h, "files/ws_a/notes.md", "second");
        let second = create(&h, None).unwrap();
        verify(&second.dir).unwrap();
        assert_eq!(read(&second.dir, "data/files/ws_a/notes.md").as_deref(), Some("second"));
        assert_eq!(read(&first.dir, "data/files/ws_a/notes.md").as_deref(), Some("notes"));
        // An agent editing a live file in place changes neither backup.
        std::fs::OpenOptions::new()
            .write(true)
            .open(h.join("files/ws_a/Invoices/march.pdf"))
            .unwrap()
            .write_all(b"MARCH")
            .unwrap();
        verify(&first.dir).unwrap();
        verify(&second.dir).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let live = std::fs::metadata(h.join("files/ws_a/Invoices/march.pdf")).unwrap().ino();
            let copy =
                std::fs::metadata(second.dir.join("data/files/ws_a/Invoices/march.pdf")).unwrap().ino();
            assert_ne!(live, copy, "never a link to a live file");
        }
        std::fs::remove_dir_all(h).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_symbolic_link_pointing_outside_is_never_followed() {
        let h = with_files();
        let outside = home();
        put(&outside, "secret.txt", "outside");
        std::os::unix::fs::symlink(outside.join("secret.txt"), h.join("files/ws_a/link.txt")).unwrap();
        std::os::unix::fs::symlink(&outside, h.join("files/ws_a/linked dir")).unwrap();
        let b = create(&h, None).unwrap();
        let m = verify(&b.dir).unwrap();
        assert_eq!(m.files.as_ref().unwrap().links_skipped, 2);
        assert!(std::fs::symlink_metadata(b.dir.join("data/files/ws_a/link.txt")).is_err());
        assert!(std::fs::symlink_metadata(b.dir.join("data/files/ws_a/linked dir")).is_err());
        let listing = std::fs::read_to_string(b.dir.join(files::LISTING)).unwrap();
        assert!(!listing.contains("secret") && !listing.contains("link"), "{listing}");
        restore(&h, &b.dir).unwrap();
        assert_eq!(read(&outside, "secret.txt").as_deref(), Some("outside"), "outside untouched");
        std::fs::remove_dir_all(h).unwrap();
        std::fs::remove_dir_all(outside).unwrap();
    }

    #[test]
    fn a_listing_that_points_outside_is_refused() {
        let h = with_files();
        let b = create(&h, None).unwrap();
        let mut m: Manifest =
            serde_json::from_slice(&std::fs::read(b.dir.join("manifest.json")).unwrap()).unwrap();
        let text = "{\"p\":\"files/../../escape\",\"sha\":\"00\",\"size\":1,\"mtime\":0}\n";
        std::fs::write(b.dir.join(files::LISTING), text).unwrap();
        m.files.as_mut().unwrap().sha256 = sha256_bytes(text.as_bytes());
        std::fs::write(b.dir.join("manifest.json"), serde_json::to_vec(&m).unwrap()).unwrap();
        let err = restore(&h, &b.dir).unwrap_err().to_string();
        assert!(err.contains("outside the data"), "{err}");
        assert_eq!(read(&h, "files/ws_a/notes.md").as_deref(), Some("notes"));
        std::fs::remove_dir_all(h).unwrap();
    }

    /// Killed after any step, the next start leaves the old database and files, or the backup's,
    /// whole, and keeps what was there.
    #[test]
    fn files_and_database_stopped_at_any_step_are_whole_after_the_next_start() {
        for until in 1..=6u8 {
            let h = with_files();
            let b = create(&h, None).unwrap();
            Connection::open(h.join(DB)).unwrap().execute("INSERT INTO t VALUES(99)", []).unwrap();
            put(&h, "files/ws_a/notes.md", "after");
            std::fs::remove_dir_all(h.join("inbox")).unwrap();
            restore_until(&h, &b.dir, until).unwrap();
            let finished = recover(&h).unwrap();
            let back = until == 6;
            assert_eq!(finished.unwrap_or(false), back, "after step {until}");
            assert_eq!(count(&h), if back { 3 } else { 4 }, "after step {until}");
            assert_eq!(
                read(&h, "files/ws_a/notes.md").as_deref(),
                Some(if back { "notes" } else { "after" }),
                "after step {until}"
            );
            assert_eq!(h.join("inbox").exists(), back, "after step {until}");
            assert_eq!(read(&h, "files/ws_a/Invoices/march.pdf").as_deref(), Some("march"));
            assert_eq!(read(&h, "blobs/ab/abcd").as_deref(), Some("old version"));
            assert!(!h.join(STAGING).exists() && !h.join(RESTORING).exists(), "after step {until}");
            assert!(!h.join(format!("{DB}.restoring")).exists());
            if back {
                let kept = std::fs::read_dir(h.join("replaced")).unwrap().next().unwrap().unwrap().path();
                assert_eq!(read(&kept, "files/ws_a/notes.md").as_deref(), Some("after"));
            }
            verify(&b.dir).unwrap();
            std::fs::remove_dir_all(h).unwrap();
        }
    }

    #[test]
    fn an_old_backup_without_files_still_comes_back_and_leaves_the_files() {
        let h = with_files();
        let b = create(&h, None).unwrap();
        // As backups were made before: format 1, no files.
        let mut m: Manifest =
            serde_json::from_slice(&std::fs::read(b.dir.join("manifest.json")).unwrap()).unwrap();
        m.format = 1;
        m.files = None;
        let mut v = serde_json::to_value(&m).unwrap();
        v.as_object_mut().unwrap().remove("files");
        std::fs::write(b.dir.join("manifest.json"), serde_json::to_vec(&v).unwrap()).unwrap();
        std::fs::remove_dir_all(b.dir.join(files::DATA)).unwrap();
        std::fs::remove_file(b.dir.join(files::LISTING)).unwrap();
        Connection::open(h.join(DB)).unwrap().execute("INSERT INTO t VALUES(99)", []).unwrap();
        put(&h, "files/ws_a/notes.md", "after");
        restore(&h, &b.dir).unwrap();
        assert_eq!(count(&h), 3);
        assert_eq!(read(&h, "files/ws_a/notes.md").as_deref(), Some("after"), "files stay as they are");
        std::fs::remove_dir_all(h).unwrap();
    }

    #[test]
    fn a_full_disk_says_so_and_leaves_no_backup() {
        let h = with_files();
        files::ROOM.with(|r| r.set(8));
        let err = create(&h, None).unwrap_err();
        files::ROOM.with(|r| r.set(u64::MAX));
        assert!(err.downcast_ref::<NoRoom>().is_some(), "{err:#}");
        assert!(
            err.to_string().contains("not enough free space") || err.to_string().contains("disk became full")
        );
        assert!(list(&h).is_empty());
        assert_eq!(std::fs::read_dir(h.join("backups")).unwrap().count(), 0, "no half backup left");
        // A backup stopped part way (killed) is cleared by the next one and never listed.
        std::fs::create_dir_all(h.join("backups/chausar-1.partial/data")).unwrap();
        assert!(list(&h).is_empty());
        create(&h, None).unwrap();
        assert!(!h.join("backups/chausar-1.partial").exists());
        assert_eq!(list(&h).len(), 1);
        std::fs::remove_dir_all(h).unwrap();
    }
}
