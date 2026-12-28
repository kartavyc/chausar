//! `chausar objects`: the content-addressed bytes on this disk, which are Chausar's object store.
//! `blobs/` holds every version of the workspace files and `content/blobs/` the library's media
//! and previews. Each object is named by the SHA-256 of its bytes, so the database says which
//! names must be there and a name says what must be inside. There is no remote storage.
//!
//! `check` compares the two and changes nothing. `recover` adds back single objects from a
//! verified backup without rolling anything else back. The database as it is *now* decides what
//! is wanted, so nothing removed since the backup comes back. It never replaces a file: when one
//! that the backup could repair is in the way, nothing at all is written.

use super::{DB, RESTORING, files, open_ro, sha256_file, verify};
use anyhow::{Context, bail};
use chausar_server::transfer::bytes::is_sha;
use clap::{Args, Subcommand, ValueEnum};
use serde::Serialize;
use std::collections::BTreeSet;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Scope {
    All,
    /// File versions and snapshots (`blobs/`).
    Files,
    /// Library media and previews (`content/blobs/`).
    Content,
}

#[derive(Subcommand)]
pub enum Cmd {
    /// Say which stored objects are missing or damaged. Changes nothing; safe while running.
    Check {
        #[arg(long, value_enum, default_value_t = Scope::All)]
        store: Scope,
        /// Check what a backup folder holds against its own database, not the data in use.
        #[arg(long)]
        backup: Option<PathBuf>,
        #[arg(long)]
        json: bool,
    },
    /// Bring missing objects back from a backup. Shows the plan unless --apply is given.
    Recover(RecoverArgs),
}

#[derive(Args)]
pub struct RecoverArgs {
    /// Backup folder (from `chausar backups`).
    #[arg(long, required_unless_present = "latest", conflicts_with = "latest")]
    from: Option<PathBuf>,
    #[arg(long)]
    latest: bool,
    #[arg(long, value_enum, default_value_t = Scope::All)]
    store: Scope,
    /// Write the missing objects. The engine must be stopped.
    #[arg(long)]
    apply: bool,
    #[arg(long)]
    json: bool,
}

/// Objects are listed by their place below the home, such as `blobs/ab/ab12…`.
#[derive(Debug, Default, Serialize)]
pub struct Report {
    pub named: usize,
    pub intact: usize,
    pub missing: Vec<String>,
    /// The bytes do not match the name.
    pub damaged: Vec<String>,
    /// A link, a folder or another kind of thing stands where a file or its folder should.
    pub blocked: Vec<String>,
}
impl Report {
    pub fn sound(&self) -> bool {
        self.intact == self.named
    }
}

#[derive(Debug, Default, Serialize)]
pub struct Recovery {
    pub from: PathBuf,
    pub applied: bool,
    pub intact: usize,
    /// Missing here and whole in the backup; written when applied.
    pub recoverable: Vec<String>,
    /// Missing or damaged here, with no whole copy in this backup.
    pub unavailable: Vec<String>,
    /// Damaged or blocked here although the backup has a whole copy. Never replaced.
    pub conflicts: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum State {
    Intact,
    Missing,
    Damaged,
    Blocked,
}

/// Every object the database at `db` names, as `(place, hash)`.
fn wanted(db: &Path, scope: Scope) -> anyhow::Result<BTreeSet<(String, String)>> {
    if !db.exists() {
        bail!("there is no data file at {}", db.display());
    }
    let c = open_ro(db)?;
    let sound: String = c.query_row("PRAGMA quick_check", [], |r| r.get(0))?;
    if sound != "ok" {
        bail!("the data file is damaged, so what should be stored cannot be told; run `chausar doctor`");
    }
    let has = |table: &str| {
        c.query_row("SELECT 1 FROM sqlite_master WHERE type='table' AND name=?", [table], |_| Ok(())).is_ok()
    };
    let mut queries = vec![];
    if scope != Scope::Content {
        if has("file_versions") {
            queries.push(("blobs", "SELECT sha256 FROM file_versions"));
        }
        if has("file_snapshots") {
            queries
                .push(("blobs", "SELECT e.value->>'sha256' FROM file_snapshots s, json_each(s.entries) e"));
        }
    }
    if scope != Scope::Files && has("content_assets") {
        queries.push(("content/blobs", "SELECT sha256 FROM content_assets"));
        queries.push((
            "content/blobs",
            "SELECT meta->>'thumb' FROM content_assets WHERE coalesce(meta->>'thumb','')<>''",
        ));
    }
    let mut out = BTreeSet::new();
    for (tree, sql) in queries {
        let mut q = c.prepare(sql)?;
        for sha in q.query_map([], |r| r.get::<_, String>(0))? {
            let sha = sha?;
            // The name becomes part of a path, so anything but a hash is refused.
            if !is_sha(&sha) {
                bail!("the data names a stored object that is not a content hash, so nothing was checked");
            }
            out.insert((format!("{tree}/{}/{sha}", &sha[..2]), sha));
        }
    }
    Ok(out)
}

/// What stands at `rel` below `root`. No link below `root` is followed.
fn look(root: &Path, rel: &str, sha: &str) -> anyhow::Result<State> {
    let mut path = root.to_path_buf();
    let mut parts = rel.split('/').peekable();
    while let Some(part) = parts.next() {
        path.push(part);
        let m = match std::fs::symlink_metadata(&path) {
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(State::Missing),
            found => found.with_context(|| format!("could not look at {}", path.display()))?,
        };
        let right_kind = if parts.peek().is_some() { m.is_dir() } else { m.is_file() };
        if !right_kind {
            return Ok(State::Blocked);
        }
    }
    let found = sha256_file(&path).with_context(|| format!("could not read {}", path.display()))?;
    Ok(if found == sha { State::Intact } else { State::Damaged })
}

fn inventory(root: &Path, db: &Path, scope: Scope) -> anyhow::Result<Report> {
    let mut r = Report::default();
    for (rel, sha) in wanted(db, scope)? {
        r.named += 1;
        match look(root, &rel, &sha)? {
            State::Intact => r.intact += 1,
            State::Missing => r.missing.push(rel),
            State::Damaged => r.damaged.push(rel),
            State::Blocked => r.blocked.push(rel),
        }
    }
    Ok(r)
}

/// The data in use.
pub fn check(home: &Path, scope: Scope) -> anyhow::Result<Report> {
    inventory(home, &home.join(DB), scope)
}

/// A backup verified against its manifest can still lack an object that was already gone, or keep
/// one that was already damaged, when it was made. This says so.
pub fn check_backup(dir: &Path, scope: Scope) -> anyhow::Result<Report> {
    if verify(dir)?.files.is_none() {
        bail!("this backup was made before files were part of backups; it holds no stored objects");
    }
    inventory(&dir.join(files::DATA), &dir.join(DB), scope)
}

pub fn recover_missing(home: &Path, from: &Path, scope: Scope, apply: bool) -> anyhow::Result<Recovery> {
    if !home.join(DB).exists() {
        bail!("there is no data in {}", home.display());
    }
    // Held until everything is written, so no engine or restore changes the data meanwhile.
    let _lock = match apply.then(|| crate::daemon::lock(home)).transpose()? {
        Some(crate::daemon::Locked::Theirs(_)) => {
            bail!("the engine is running. Stop it first with `chausar stop`, then run this again.")
        }
        mine => mine,
    };
    if home.join(RESTORING).exists() {
        bail!("a restore was stopped part way. Start Chausar once so that it is finished, then try again.");
    }
    if verify(from)?.files.is_none() {
        bail!("this backup was made before files were part of backups; it holds no stored objects");
    }
    let source = from.join(files::DATA);
    let mut r = Recovery { from: from.to_path_buf(), ..Default::default() };
    let mut plan = vec![];
    for (rel, sha) in wanted(&home.join(DB), scope)? {
        let here = look(home, &rel, &sha)?;
        if here == State::Intact {
            r.intact += 1;
        } else if look(&source, &rel, &sha)? != State::Intact {
            r.unavailable.push(rel);
        } else if here == State::Missing {
            r.recoverable.push(rel.clone());
            plan.push((rel, sha));
        } else {
            r.conflicts.push(rel);
        }
    }
    if !apply {
        return Ok(r);
    }
    if !r.conflicts.is_empty() {
        bail!(
            "nothing was changed: these differ from what their name says, and Chausar never replaces a file. Move them somewhere else, then run this again.\n  {}",
            r.conflicts.join("\n  ")
        );
    }
    let mut need = 0;
    for (rel, _) in &plan {
        need += std::fs::metadata(source.join(rel))?.len();
    }
    if let Some(free) = crate::daemon::free_space(home)
        && free < need + crate::daemon::LOW_DISK / 4
    {
        bail!(
            "nothing was changed: there is not enough free space on the disk ({} MB free, about {} MB needed)",
            free / 1_000_000,
            (need + crate::daemon::LOW_DISK / 4) / 1_000_000
        );
    }
    for (done, (rel, sha)) in plan.iter().enumerate() {
        place(&source.join(rel), &home.join(rel), sha).with_context(|| {
            format!("stopped at {rel}; {done} objects were brought back and are whole. Run this again")
        })?;
    }
    r.applied = true;
    Ok(r)
}

/// Copy beside the destination, check the copy, then give it its name. A hard link fails when the
/// name is taken, so nothing is ever replaced and a half-written object never has a real name.
fn place(src: &Path, dst: &Path, sha: &str) -> anyhow::Result<()> {
    let dir = dst.parent().context("an object has no folder")?;
    std::fs::create_dir_all(dir)?;
    // Backups leave names starting like this out, should one ever be left behind.
    let tmp = dir.join(format!(".chausar-{}", chausar_kernel::new_id("obj")));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut out = options.open(&tmp)?;
    let placed = (|| {
        // Not `fs::copy`, which would carry a read-only mark over and keep this from syncing.
        std::io::copy(&mut std::fs::File::open(src)?, &mut out)?;
        out.sync_all()?;
        drop(out);
        if sha256_file(&tmp)? != sha {
            bail!("the copy did not match its name (the disk may be full or failing)");
        }
        std::fs::hard_link(&tmp, dst)?;
        Ok(())
    })();
    let _ = std::fs::remove_file(&tmp);
    placed
}

fn list(title: &str, objects: &[String]) {
    if !objects.is_empty() {
        println!("{title}: {}", objects.len());
        for o in objects {
            println!("  {o}");
        }
    }
}

/// Exit status 1: `check` found something that is not whole, or `recover` something it cannot bring back.
pub fn run(home: &Path, cmd: Cmd) -> anyhow::Result<i32> {
    match cmd {
        Cmd::Check { store, backup, json } => {
            let r = match &backup {
                Some(dir) => check_backup(dir, store)?,
                None => check(home, store)?,
            };
            if json {
                println!("{}", serde_json::to_string_pretty(&r)?);
            } else {
                println!("{} of {} stored objects are whole.", r.intact, r.named);
                list("Missing", &r.missing);
                list("Damaged", &r.damaged);
                list("Blocked", &r.blocked);
            }
            Ok(i32::from(!r.sound()))
        }
        Cmd::Recover(a) => {
            let from = match a.from {
                Some(dir) => dir,
                // Without a folder the parser has made sure that `--latest` was given.
                None => super::latest(home).context("there are no backups in this home")?.dir,
            };
            let r = recover_missing(home, &from, a.store, a.apply)?;
            if a.json {
                println!("{}", serde_json::to_string_pretty(&r)?);
            } else {
                println!("Backup: {}", r.from.display());
                println!("{} stored objects are already whole.", r.intact);
                list(if r.applied { "Brought back" } else { "Can be brought back" }, &r.recoverable);
                list("Not in this backup (try another from `chausar backups`)", &r.unavailable);
                list("In the way and left as they are (move them, then run again)", &r.conflicts);
                if !r.applied && !r.recoverable.is_empty() && r.conflicts.is_empty() {
                    println!("Nothing was changed. Stop the engine and add --apply to bring them back.");
                }
            }
            Ok(i32::from(!r.unavailable.is_empty() || !r.conflicts.is_empty()))
        }
    }
}

#[cfg(test)]
mod tests;
