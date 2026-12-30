//! Offline desktop review. The shell receives a date, a count and an opaque
//! review value. Only this process reads the manifest and opens SQLite.
use super::inspection::{self, Finding, size};
use super::{DB, Manifest, files, sha256_file};
use crate::daemon;
use chausar_kernel::rusqlite::Connection;
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};

const CHANGED: i32 = 5;
const MISSING: i32 = 8;
const INVALID: i32 = 11;
const PROFILE: i32 = 12;

fn directory(path: &Path) -> bool {
    path.symlink_metadata().is_ok_and(|m| m.is_dir())
}

fn read(path: &Path) -> Option<Vec<u8>> {
    match size(path) {
        Ok(Some(1..=262144)) => fs::read(path).ok(),
        _ => None,
    }
}

// Include the current profile, the damaged bytes, committed WAL changes
// and the specific action. Shared memory is a transient SQLite index.
fn stamp(home: &Path, manifest: Option<&Manifest>) -> Option<String> {
    let digest = |name: &str| {
        let path = home.join(name);
        match size(&path).ok()? {
            Some(_) => Some(Some(sha256_file(&path).ok()?)),
            None => Some(None),
        }
    };
    let state = (
        home.canonicalize().ok()?,
        digest(DB)??,
        digest("chausar.sqlite-wal")?,
        digest("key.json")?,
        manifest,
    );
    Some(super::sha256_bytes(&serde_json::to_vec(&state).ok()?))
}

fn checked(home: &Path, at: i64) -> Result<(PathBuf, Manifest), i32> {
    let root = home.join("backups");
    let dir = root.join(format!("chausar-{at}"));
    if !(1..=253_402_214_399_999).contains(&at) || !directory(&root) || !directory(&dir) {
        return Err(INVALID);
    }
    let bytes = read(&dir.join("manifest.json")).ok_or(INVALID)?;
    let m: Manifest = serde_json::from_slice(&bytes).map_err(|_| INVALID)?;
    if m.created_at != at || m.bytes < 100 || size(&dir.join(DB)) != Ok(Some(m.bytes)) {
        return Err(INVALID);
    }
    match (m.format, &m.files) {
        (1, None) => {}
        (2, Some(f))
            if f.trees == files::TREES
                && directory(&dir.join(files::DATA))
                && matches!(size(&dir.join(files::LISTING)), Ok(Some(_))) => {}
        _ => return Err(INVALID),
    }
    // No keychain access. A foreign or missing key record is not evidence
    // that these workspaces belong to this profile.
    let local: Value =
        serde_json::from_slice(&read(&home.join("key.json")).ok_or(PROFILE)?).map_err(|_| PROFILE)?;
    let check = local["check"].as_str().filter(|s| !s.is_empty()).ok_or(PROFILE)?;
    if m.key.as_ref().and_then(|k| k["check"].as_str()) != Some(check) {
        return Err(PROFILE);
    }
    let m = super::verify_manifest(&dir, m).map_err(|_| INVALID)?;
    Ok((dir, m))
}

fn next(home: &Path, before: Option<i64>) -> Result<Value, i32> {
    let root = home.join("backups");
    if !directory(&root) {
        return Err(MISSING);
    }
    let mut dates: Vec<i64> = fs::read_dir(root)
        .map_err(|_| INVALID)?
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name();
            let name = name.to_str()?;
            let at = name.strip_prefix("chausar-")?.parse::<i64>().ok()?;
            (at > 0 && before.is_none_or(|b| at < b) && name == format!("chausar-{at}")).then_some(at)
        })
        .collect();
    dates.sort_unstable();
    let mut problem = MISSING;
    for at in dates.into_iter().rev() {
        let m = match checked(home, at) {
            Ok((_, m)) => m,
            Err(code) => {
                problem = code;
                continue;
            }
        };
        let when: String = Connection::open_in_memory()
            .and_then(|db| {
                db.query_row("SELECT datetime(?1 / 1000, 'unixepoch', 'localtime')", [at], |r| r.get(0))
            })
            .map_err(|_| INVALID)?;
        let review = stamp(home, Some(&m)).ok_or(CHANGED)?;
        return Ok(json!({
            "at": at, "when": when, "files": m.files.map(|f| f.count),
            "review": review, "skipped": problem != MISSING
        }));
    }
    Err(problem)
}

pub fn preview(home: &Path, before: Option<i64>, fresh: bool) -> i32 {
    match inspection::check(home) {
        Finding::Damaged | Finding::InvalidHeader => {}
        Finding::Busy => return Finding::Busy as i32,
        _ => return CHANGED,
    }
    let result = if fresh {
        stamp(home, None).map(|review| json!({"review": review})).ok_or(CHANGED)
    } else {
        next(home, before)
    };
    match result {
        Ok(summary) => {
            println!("{summary}");
            0
        }
        Err(code) => code,
    }
}

pub fn replace(home: &Path, review: &str, at: Option<i64>, fresh: bool) -> i32 {
    let Ok(daemon::Locked::Mine(_lock)) = daemon::lock(home) else { return Finding::Busy as i32 };
    match inspection::inspect(home, true) {
        Err(Finding::Damaged | Finding::InvalidHeader) => {}
        Err(Finding::Busy) => return Finding::Busy as i32,
        _ => return CHANGED,
    }
    for name in ["replaced", "damaged", "content", "voice"] {
        let path = home.join(name);
        if !directory(&path) && !matches!(size(&path), Ok(None)) {
            return CHANGED;
        }
    }
    if fresh && at.is_none() && stamp(home, None).as_deref() == Some(review) {
        return inspection::recover_locked(home, inspection::Action::Fresh);
    }
    let Some(at) = at.filter(|_| !fresh) else { return CHANGED };
    let (dir, m) = match checked(home, at) {
        Ok(pair) => pair,
        Err(code) => return code,
    };
    if stamp(home, Some(&m)).as_deref() != Some(review) || super::restore_pending(home) {
        return CHANGED;
    }
    let original = m.clone();
    let result = super::restore_verified(home, &dir, m, u8::MAX, || {
        anyhow::ensure!(
            matches!(inspection::inspect(home, true), Err(Finding::Damaged | Finding::InvalidHeader))
                && stamp(home, Some(&original)).as_deref() == Some(review),
            "database changed"
        );
        Ok(())
    });
    let code = inspection::restored(home, result);
    if code == 0 && inspection::inspect(home, true).is_err() {
        return 13;
    }
    code
}
