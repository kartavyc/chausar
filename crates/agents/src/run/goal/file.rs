//! A goal can name a file a runtime wrote directly. The Files index can be
//! absent or behind, so check the live bytes and the name that selected them.
use super::{Run, plain_path};
use crate::{access, agent, only, toolbox};
use chausar_files::paths::RelPath;
pub(super) use chausar_files::store::reply::goal::Pin as ReplyPin;
use chausar_kernel::{Actor, Ctx, Home, Result, Role, Tx};
use sha2::{Digest, Sha256};
use std::fs::{File, Metadata};
use std::io::Read;
use std::path::PathBuf;
use std::time::SystemTime;

#[derive(PartialEq)]
struct Stamp {
    disk: PathBuf,
    size: u64,
    modified: SystemTime,
    created: Option<SystemTime>,
    #[cfg(unix)]
    identity: (u64, u64, i64, i64),
}

impl Stamp {
    fn new(disk: PathBuf, m: &Metadata) -> Option<Self> {
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt;
        if !m.is_file() || m.len() == 0 {
            return None;
        }
        Some(Self {
            disk,
            size: m.len(),
            modified: m.modified().ok()?,
            created: m.created().ok(),
            #[cfg(unix)]
            identity: (m.dev(), m.ino(), m.ctime(), m.ctime_nsec()),
        })
    }
}

fn locate(home: &Home, ws: &str, dir: &str, path: &str) -> Option<Stamp> {
    if !plain_path(path) || !plain_path(dir) || !plain_path(ws) {
        return None;
    }
    let root = home.root().canonicalize().ok()?.join("files").join(ws);
    RelPath::parse(path).ok()?;
    // A file in the agent's own folder takes precedence over the workspace
    // file. Repeating the lookup also catches a new file shadowing the old one.
    [root.join(dir), root].into_iter().find_map(|base| {
        let disk = base.join(path);
        // No redirection, even of the workspace or an intermediate directory.
        if disk.canonicalize().ok()? != disk {
            return None;
        }
        let metadata = disk.symlink_metadata().ok()?;
        Stamp::new(disk, &metadata)
    })
}

#[derive(PartialEq)]
pub(super) struct Revision {
    stamp: Stamp,
    sha256: String,
}

impl Revision {
    pub(super) async fn read(c: &Ctx, dir: &str, path: &str) -> Result<Option<Self>> {
        let (c, dir, path) = (c.clone(), dir.to_owned(), path.to_owned());
        chausar_files::blocking(move || Ok(Self::capture(&c, &dir, &path))).await
    }

    fn capture(c: &Ctx, dir: &str, path: &str) -> Option<Self> {
        let (home, ws) = (c.k.home(), c.workspace().ok()?);
        let stamp = locate(home, ws, dir, path)?;
        let file = File::open(&stamp.disk).ok()?;
        if Stamp::new(stamp.disk.clone(), &file.metadata().ok()?)? != stamp {
            return None;
        }
        // Never keep the contents or follow a writer appending indefinitely.
        let mut reader = file.take(stamp.size);
        let mut hash = Sha256::new();
        let mut buffer = vec![0; 64 * 1024];
        while reader.limit() > 0 {
            if c.cancel.is_cancelled() {
                return None;
            }
            let n = reader.read(&mut buffer).ok()?;
            if n == 0 {
                return None;
            }
            hash.update(&buffer[..n]);
        }
        if locate(home, ws, dir, path)? != stamp {
            return None;
        }
        Some(Self { stamp, sha256: hex::encode(hash.finalize()) })
    }

    pub(super) fn evidence(&self, path: &str) -> String {
        format!("{path} is there ({} bytes, SHA-256 {}).", self.stamp.size, self.sha256)
    }

    /// The second digest is computed off the async thread, before taking
    /// SQLite's writer lock. Check the binding once more under that lock.
    pub(super) fn current(&self, home: &Home, ws: &str, dir: &str, path: &str) -> bool {
        locate(home, ws, dir, path).as_ref() == Some(&self.stamp)
    }
}

/// Only the checking run may use its own private writes. No tool or reviewer
/// receives their bytes, file identity, size or digest through this check.
pub(super) fn reply(tx: &Tx, c: &Ctx, run: &Run, path: &str) -> Result<Option<ReplyPin>> {
    let Ok(rel) = RelPath::parse(path) else { return Ok(None) };
    if !plain_path(path)
        || rel.is_root()
        || run.kind != crate::run::RunKind::Chat
        || !matches!(run.actor, Actor::Owner | Actor::Person { role: Role::Member, .. })
        || !access::run_is_allowed(tx, run)?
        || access::limited(tx, &run.workspace_id, &access::of_run(tx, &run.id)?)?
    {
        return Ok(None);
    }
    let a = agent::in_workspace(tx, &run.workspace_id, &run.agent_id)?;
    if a.state != agent::AgentState::Active
        || a.hidden
        || !plain_path(&a.profile.dir)
        || !["files.write", "files.read"].iter().all(|name| {
            only::within(run.tools.as_deref(), name) && toolbox::profile_allows(&a.profile.tools, name)
        })
        || locate(c.k.home(), &run.workspace_id, &a.profile.dir, path).is_some()
    {
        return Ok(None);
    }
    let autonomy = agent::autonomy(tx, &run.agent_id, &run.id)?;
    let pin = |p: &RelPath| {
        chausar_files::store::reply::goal::pin(tx, c, run.turn, &run.conversation_id, &run.actor, p, autonomy)
    };
    if let Ok(local) = RelPath::parse(&a.profile.dir).and_then(|dir| dir.join(path))
        && let Some(found) = pin(&local)?
    {
        return Ok(Some(found));
    }
    pin(&rel)
}
