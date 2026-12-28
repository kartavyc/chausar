//! Check folder identities and containment without holding the database writer.
use super::directory_identity;
use chausar_kernel::Result;
use rusqlite::Connection;
use std::path::{Component, Path, PathBuf};
use std::sync::{Condvar, Mutex, mpsc};
use std::time::{Duration, Instant};

type Identity = (u64, u64);

pub(super) struct Directory {
    path: PathBuf,
    lineage: Vec<Identity>,
}

impl Directory {
    pub(super) fn inspect(path: PathBuf) -> Option<Self> {
        if !path.is_absolute() || path.components().any(|c| c == Component::ParentDir) {
            return None;
        }
        let lineage =
            path.ancestors().map(|p| directory_identity(&p.metadata().ok()?)).collect::<Option<Vec<_>>>()?;
        Some(Self { path, lineage })
    }

    pub(super) fn identity(&self) -> Identity {
        self.lineage[0]
    }

    pub(super) fn contains(&self, other: &Self) -> bool {
        // Compare identities as well as paths for alternate spellings and mounts.
        other.path.starts_with(&self.path) || other.lineage.contains(&self.identity())
    }

    pub(super) fn overlaps(&self, other: &Self) -> bool {
        self.contains(other) || other.contains(self)
    }
}

pub(super) fn paths(db: &Connection) -> Result<Vec<PathBuf>> {
    let mut q = db.prepare_cached("SELECT DISTINCT disk_path FROM file_links ORDER BY disk_path")?;
    let paths = q.query_map([], |r| r.get::<_, String>(0).map(PathBuf::from))?;
    Ok(paths.collect::<rusqlite::Result<_>>()?)
}

pub(super) fn inspect(paths: Vec<PathBuf>) -> Option<Vec<Directory>> {
    let mut linked = Vec::with_capacity(paths.len());
    for path in paths {
        let real = path.canonicalize().ok()?;
        let canonical = Directory::inspect(real.clone())?;
        if real != path {
            let alias = Directory::inspect(path)?;
            if alias.identity() != canonical.identity() {
                return None;
            }
            linked.push(alias);
        }
        linked.push(canonical);
    }
    Some(linked)
}

pub(super) fn probe<T: Send + 'static>(inspect: impl FnOnce() -> Option<T> + Send + 'static) -> Option<T> {
    probe_with_timeout(Duration::from_secs(2), inspect)
}

static ACTIVE: Mutex<usize> = Mutex::new(0);
static RELEASED: Condvar = Condvar::new();

struct Slot;

impl Drop for Slot {
    fn drop(&mut self) {
        *ACTIVE.lock().unwrap_or_else(|e| e.into_inner()) -= 1;
        RELEASED.notify_one();
    }
}

fn probe_with_timeout<T: Send + 'static>(
    timeout: Duration,
    inspect: impl FnOnce() -> Option<T> + Send + 'static,
) -> Option<T> {
    // A blocked syscall cannot be cancelled. Its slot stays occupied even after the caller times out.
    let start = Instant::now();
    let mut active = ACTIVE.lock().ok()?;
    active = RELEASED.wait_timeout_while(active, timeout, |active| *active >= 4).ok()?.0;
    timeout.checked_sub(start.elapsed())?;
    *active += 1;
    let slot = Slot;
    drop(active);
    let (send, recv) = mpsc::sync_channel(1);
    std::thread::Builder::new()
        .name("check-team-folder".into())
        .spawn(move || {
            let result = inspect();
            drop(slot);
            let _ = send.send(result);
        })
        .ok()?;
    recv.recv_timeout(timeout.checked_sub(start.elapsed())?).ok().flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delayed_volume_does_not_grant_access_or_hold_the_reader() {
        let (finish, delayed) = mpsc::channel();
        let checked = probe_with_timeout(Duration::from_millis(15), move || {
            let _ = delayed.recv_timeout(Duration::from_secs(5));
            Some(())
        });
        assert!(checked.is_none());
        let _ = finish.send(());
    }
}
