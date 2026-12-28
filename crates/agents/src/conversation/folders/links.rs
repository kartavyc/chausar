//! A workspace link can expose a project to a wider audience. Check aliases
//! even outside this workspace, but never wait indefinitely for a mounted drive.
use super::{Root, identity};
use chausar_kernel::Result;
use rusqlite::Connection;
use std::io::ErrorKind;
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::Duration;
use tokio::sync::Semaphore;

type Identity = (u64, u64);

pub(super) struct Link {
    path: PathBuf,
    directory: Option<Identity>,
    parents: Vec<Identity>,
}

impl Link {
    fn inspect(path: PathBuf) -> Self {
        let directory = identity(&path);
        let parents = path.ancestors().skip(1).filter_map(identity).collect();
        Self { path, directory, parents }
    }

    fn overlaps(&self, root: &Root) -> bool {
        self.path.starts_with(&root.path)
            || root.path.starts_with(&self.path)
            || self.parents.contains(&(root.dev, root.ino))
            || self.directory.is_some_and(|dir| root.path.ancestors().any(|p| identity(p) == Some(dir)))
    }
}

pub(super) enum Links {
    Clear,
    Checked(Vec<Link>),
    Unavailable,
}

impl Links {
    pub(super) fn permits(&self, root: &Root) -> bool {
        match self {
            Self::Clear => true,
            Self::Checked(links) => !links.iter().any(|link| link.overlaps(root)),
            Self::Unavailable => false,
        }
    }
}

pub(super) fn linked(db: &Connection) -> Result<Links> {
    let mut q = db.prepare_cached("SELECT DISTINCT disk_path FROM file_links")?;
    let names = q.query_map([], |r| r.get::<_, String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
    if names.is_empty() {
        return Ok(Links::Clear);
    }
    // The worker owns only paths, never a database handle, transaction or read grant.
    // Treat a timeout as unknown overlap, not permission. Owners can still revoke.
    Ok(probe(Duration::from_secs(2), move || {
        let mut inspected = Vec::with_capacity(names.len());
        for name in names {
            let path = PathBuf::from(name);
            match path.canonicalize() {
                Ok(real) if real != path => inspected.push(Link::inspect(real)),
                Ok(_) => {}
                Err(e) if e.kind() == ErrorKind::NotFound => {}
                Err(_) => return Links::Unavailable,
            }
            inspected.push(Link::inspect(path));
        }
        Links::Checked(inspected)
    }))
}

fn probe(timeout: Duration, inspect: impl FnOnce() -> Links + Send + 'static) -> Links {
    // A blocked filesystem syscall cannot be cancelled. Its slot remains in use
    // until it exits, even if the reader has already stopped waiting.
    static SLOTS: Semaphore = Semaphore::const_new(4);
    let Ok(slot) = SLOTS.try_acquire() else { return Links::Unavailable };
    let (send, recv) = mpsc::sync_channel(1);
    let worker = std::thread::Builder::new().name("check-folder-links".into()).spawn(move || {
        let result = inspect();
        drop(slot);
        let _ = send.send(result);
    });
    if worker.is_err() {
        return Links::Unavailable;
    }
    recv.recv_timeout(timeout).unwrap_or(Links::Unavailable)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn delayed_volume_does_not_grant_access_or_hold_the_reader() {
        let (finish, delayed) = mpsc::channel();
        let links = probe(Duration::from_millis(15), move || {
            let _ = delayed.recv_timeout(Duration::from_secs(5));
            Links::Clear
        });
        assert!(matches!(links, Links::Unavailable));
        finish.send(()).unwrap();
    }
}
