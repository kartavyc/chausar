//! Only directories created for one model turn are eligible. The queue carries filesystem
//! identities and a generated name, never a path or a directory from the agent's profile.
use chausar_kernel::{Ctx, Result, new_id};
use std::path::{Path, PathBuf};

pub(super) struct Scratch {
    path: PathBuf,
    #[cfg(unix)]
    _cleanup: unix::Lease,
}

// On platforms without directory leases, only attempt empty-directory cleanup.
// Never recursively delete files left by a program or supplied by the owner.
#[cfg(not(unix))]
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir(&self.path);
    }
}

impl Scratch {
    pub(super) fn new(c: &Ctx, agent: Option<&str>) -> Result<Self> {
        let id = new_id("think");
        #[cfg(unix)]
        {
            let (path, cleanup) = unix::Lease::new(c, id, agent)?;
            Ok(Self { path, _cleanup: cleanup })
        }
        #[cfg(not(unix))]
        {
            let _ = agent;
            let path = c.k.home().dir("scratch")?.join(id);
            std::fs::create_dir(&path)?;
            Ok(Self { path })
        }
    }

    pub(super) fn path(&self) -> &Path {
        &self.path
    }
}

#[cfg(unix)]
pub(crate) use unix::{Rechecks, register};

#[cfg(unix)]
mod unix {
    use super::*;
    use chausar_kernel::{
        Code, Error, JobCtx, JobHandler, Kernel, NewJob, Outcome, Setup, Tx, clock::MINUTE, shown::Shown,
    };
    use rusqlite::OptionalExtension;
    use rustix::{
        fd::OwnedFd,
        fs::{self, AtFlags, FlockOperation, Mode, OFlags, Stat},
        io::Errno,
    };
    use serde::{Deserialize, Serialize};
    use serde_json::json;
    use sha2::{Digest, Sha256};
    use std::io;

    const JOB: &str = "kernel.agent_scratch_cleanup";
    const FOLDER: &str = "agent-scratch";
    const DIRECTORY: OFlags =
        OFlags::RDONLY.union(OFlags::DIRECTORY).union(OFlags::NOFOLLOW).union(OFlags::CLOEXEC);

    #[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
    struct Identity {
        device: i128,
        inode: i128,
    }
    impl Identity {
        fn of(s: &Stat) -> Self {
            Self { device: i128::from(s.st_dev), inode: i128::from(s.st_ino) }
        }
    }

    #[derive(Serialize, Deserialize)]
    struct Artifact {
        id: String,
        parent: Identity,
        folder: Identity,
        // Older jobs and work with no single agent remain ineligible for removal rechecks.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        binding: Option<String>,
        // Sequence of the committed deletion, only for a reviewed second pass.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        deletion: Option<i64>,
    }

    impl Artifact {
        // Job payloads are visible in background work. Don't put agent names, IDs or paths there.
        fn binding_for(&self, ws: &str, agent: &str) -> Result<String> {
            let key = ("agent-scratch", ws, agent, &self.id, &self.parent, &self.folder);
            Ok(hex::encode(Sha256::digest(serde_json::to_vec(&key)?)))
        }
    }

    /// A completed turn may have left files behind. The lease proves ownership of the
    /// directory only. Even an approved recheck must never enumerate or unlink its contents.
    #[derive(Serialize)]
    pub(crate) struct Rechecks(Vec<(String, Artifact)>);

    impl Rechecks {
        pub(crate) fn review(db: &rusqlite::Connection, ws: &str, agent: &str) -> Result<Self> {
            let mut q = db.prepare_cached(
                "SELECT id, payload FROM jobs
                 WHERE workspace_id=? AND kind=? AND state='done'
                   AND result->>'$.folder'='retained' AND result->>'$.reason'='nonempty'
                 ORDER BY id",
            )?;
            let mut rows = q.query((ws, JOB))?;
            let mut jobs = Vec::new();
            while let Some(row) = rows.next()? {
                let Ok(a) = serde_json::from_str::<Artifact>(&row.get::<_, String>(1)?) else {
                    continue;
                };
                if a.deletion.is_none()
                    && let Some(binding) = &a.binding
                    && *binding == a.binding_for(ws, agent)?
                {
                    jobs.push((row.get(0)?, a));
                }
            }
            Ok(Self(jobs))
        }

        pub(crate) fn show(&self, lines: &mut Vec<Shown>) -> Result<()> {
            let mut line = match self.0.len() {
                0 => return Ok(()),
                1 => Shown::new(
                    "Temporary AI folders",
                    "After deletion, Chausar will recheck one folder and remove it only if it is empty. Files and local copies stay. If cleanup fails, retry from Home.",
                ),
                n => Shown::new(
                    "Temporary AI folders",
                    format!(
                        "After deletion, Chausar will recheck {n} folders and remove only empty ones. Files and local copies stay. If cleanup fails, retry from Home."
                    ),
                ),
            };
            line.digest = Some(hex::encode(Sha256::digest(serde_json::to_vec(self)?)));
            lines.push(line);
            Ok(())
        }

        pub(crate) fn queue(self, tx: &Tx, ws: &str, deletion: i64) -> Result<()> {
            for (_, mut artifact) in self.0 {
                // A recheck is final even if the folder still has files. Only I/O failures retry.
                artifact.deletion = Some(deletion);
                let payload = serde_json::to_value(&artifact)?;
                tx.enqueue(NewJob::new(ws, JOB, payload).dedupe(wait_key(&artifact.id)))?;
            }
            Ok(())
        }
    }

    fn root(k: &Kernel) -> rustix::io::Result<OwnedFd> {
        fs::open(k.home().root(), DIRECTORY, Mode::empty())
    }

    fn wait_key(id: &str) -> String {
        format!("agent-scratch:{id}")
    }

    pub(super) struct Lease {
        k: Kernel,
        id: String,
        lock: Option<OwnedFd>,
    }

    impl Lease {
        pub(super) fn new(c: &Ctx, id: String, agent: Option<&str>) -> Result<(PathBuf, Self)> {
            let ws = c.workspace()?;
            let (mut artifact, lock) = prepare(&c.k, &id).map_err(io::Error::from)?;
            artifact.binding = agent.map(|agent| artifact.binding_for(ws, agent)).transpose()?;
            let payload = serde_json::to_value(&artifact)?;
            if let Err(e) = c.k.db().write(|tx| {
                tx.enqueue(NewJob::new(ws, JOB, payload).dedupe(wait_key(&id)))?;
                Ok(())
            }) {
                drop(lock);
                let _ = clean(&c.k, &artifact);
                return Err(e);
            }
            let path = c.k.home().root().join(FOLDER).join(&id);
            Ok((path, Self { k: c.k.clone(), id, lock: Some(lock) }))
        }
    }
    impl Drop for Lease {
        fn drop(&mut self) {
            drop(self.lock.take());
            let _ = self.k.db().write(|tx| tx.wake_jobs(&wait_key(&self.id)));
        }
    }

    fn prepare(k: &Kernel, id: &str) -> rustix::io::Result<(Artifact, OwnedFd)> {
        let home = root(k)?;
        match fs::mkdirat(&home, FOLDER, Mode::RWXU) {
            Ok(()) | Err(Errno::EXIST) => {}
            Err(e) => return Err(e),
        }
        let parent = fs::openat(&home, FOLDER, DIRECTORY, Mode::empty())?;
        let parent_stat = fs::fstat(&parent)?;
        if parent_stat.st_uid != fs::fstat(&home)?.st_uid || parent_stat.st_mode & 0o077 != 0 {
            return Err(Errno::ACCESS);
        }
        fs::mkdirat(&parent, id, Mode::RWXU)?;
        let folder = fs::openat(&parent, id, DIRECTORY, Mode::empty())?;
        fs::flock(&folder, FlockOperation::NonBlockingLockExclusive)?;
        let artifact = Artifact {
            id: id.into(),
            parent: Identity::of(&parent_stat),
            folder: Identity::of(&fs::fstat(&folder)?),
            binding: None,
            deletion: None,
        };
        Ok((artifact, folder))
    }

    // A missing artifact is already cleaned. A moved, replaced or nonempty one is retained.
    fn clean(k: &Kernel, a: &Artifact) -> rustix::io::Result<&'static str> {
        if !a
            .id
            .strip_prefix("think_")
            .is_some_and(|id| id.len() == 32 && id.bytes().all(|byte| byte.is_ascii_hexdigit()))
        {
            return Ok("retained");
        }
        let (parent, child) = match (|| {
            let home = root(k)?;
            let parent = fs::openat(&home, FOLDER, DIRECTORY, Mode::empty())?;
            let parent_stat = fs::fstat(&parent)?;
            if Identity::of(&parent_stat) != a.parent
                || parent_stat.st_uid != fs::fstat(&home)?.st_uid
                || parent_stat.st_mode & 0o077 != 0
            {
                return Err(Errno::NOTDIR);
            }
            let child = fs::openat(&parent, a.id.as_str(), DIRECTORY, Mode::empty())?;
            let stat = fs::fstat(&child)?;
            if Identity::of(&stat) != a.folder
                || stat.st_uid != parent_stat.st_uid
                || stat.st_mode & 0o077 != 0
            {
                return Err(Errno::NOTDIR);
            }
            Ok((parent, child))
        })() {
            Ok(paths) => paths,
            Err(Errno::NOENT) => return Ok("removed"),
            Err(Errno::NOTDIR | Errno::LOOP) => return Ok("retained"),
            Err(e) => return Err(e),
        };
        match fs::flock(&child, FlockOperation::NonBlockingLockExclusive) {
            Ok(()) => {}
            Err(Errno::WOULDBLOCK) => return Ok("in_use"),
            Err(e) => return Err(e),
        }
        if Identity::of(&fs::statat(&parent, a.id.as_str(), AtFlags::SYMLINK_NOFOLLOW)?) != a.folder {
            return Ok("retained");
        }
        match fs::unlinkat(&parent, a.id.as_str(), AtFlags::REMOVEDIR) {
            Ok(()) | Err(Errno::NOENT) => Ok("removed"),
            Err(Errno::NOTEMPTY | Errno::EXIST) => Ok("nonempty"),
            Err(Errno::NOTDIR) => Ok("retained"),
            Err(e) => Err(e),
        }
    }

    // The transaction fences work before committing. Its processes may still be exiting.
    // Recheck the same native leases as the removal caller, even if that caller disconnected.
    fn before_recheck(job: &JobCtx, a: &Artifact, deletion: i64) -> Result<Option<Outcome>> {
        let ws = job.workspace()?;
        let removed: Option<(String, String)> = job.read(|db| {
            Ok(db
                .query_row(
                    "SELECT entity_id, data->>'$.draining_runs' FROM events
                 WHERE seq=? AND workspace_id=? AND topic='agents' AND kind='deleted'",
                    (deletion, ws),
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?)
        })?;
        let retained = || Some(Outcome::Done(json!({"folder":"retained"})));
        let Some((agent, runs)) = removed else { return Ok(retained()) };
        if a.binding != Some(a.binding_for(ws, &agent)?) {
            return Ok(retained());
        }
        let live = job
            .k
            .ext::<crate::run::live::Live>()
            .ok_or_else(|| Error::internal("agents module is not registered"))?;
        let runs: Vec<String> = serde_json::from_str(&runs)?;
        let commands = chausar_files::terminals::Terminals::of(&job.k).ok();
        let driving = live.driving();
        if runs.iter().any(|run| live.free.used(run) || driving.contains(run))
            || commands.map(|t| t.agent_is_running(ws, &agent)).transpose()?.unwrap_or(false)
        {
            return Ok(Some(Outcome::Again { at: job.k.now() + chausar_kernel::SECOND }));
        }
        Ok(None)
    }

    struct Cleanup;
    #[async_trait::async_trait]
    impl JobHandler for Cleanup {
        async fn run(&self, job: JobCtx) -> Result<Outcome> {
            let artifact: Artifact = job.payload()?;
            if let Some(seq) = artifact.deletion
                && let Some(outcome) = before_recheck(&job, &artifact, seq)?
            {
                return Ok(outcome);
            }
            let state = clean(&job.k, &artifact).map_err(|e| {
                Error::new(Code::Unavailable, "An agent’s temporary folder could not be cleaned up.")
                    .recovery("Try the cleanup again from Home.")
                    .detail(e.to_string())
            })?;
            if state == "in_use" {
                return Ok(Outcome::Wait { key: wait_key(&artifact.id), until: Some(job.k.now() + MINUTE) });
            }
            if state == "nonempty" {
                return Ok(Outcome::Done(json!({"folder":"retained", "reason":"nonempty"})));
            }
            Ok(Outcome::Done(json!({"folder": state})))
        }
    }

    pub(crate) fn register(s: &mut Setup) {
        s.job(JOB, Cleanup);
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use chausar_kernel::{Clock, Module, job, testkit};
        use std::os::unix::fs::PermissionsExt;

        struct Jobs;
        impl Module for Jobs {
            fn name(&self) -> &'static str {
                "scratch_test"
            }
            fn register(&self, s: &mut Setup) {
                super::register(s);
            }
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn a_restart_finishes_cleanup_after_the_turn_loses_its_lease() {
            let home = testkit::temp_home();
            let clock = Clock::manual(testkit::START);
            let k = testkit::open(home.clone(), clock.clone(), vec![Box::new(Jobs)]);
            let ws = testkit::first_workspace(&k);
            let id = new_id("think");
            let (artifact, lock) = prepare(&k, &id).unwrap();
            let path = home.root().join(FOLDER).join(&id);
            let job = k
                .db()
                .write(|tx| tx.enqueue(NewJob::new(&ws, JOB, serde_json::to_value(&artifact)?)))
                .unwrap();
            k.start().await.unwrap();
            testkit::eventually("cleanup waiting for the turn", || {
                k.db().read(|db| job::get(db, &job)).unwrap().state == job::JobState::Waiting
            })
            .await;
            assert!(path.is_dir());
            k.shutdown().await;
            drop(k);
            drop(lock); // The OS releases the lock on process exit, without a wake.
            clock.advance(MINUTE + 1);
            let k = testkit::open(home, clock, vec![Box::new(Jobs)]);
            k.start().await.unwrap();
            testkit::eventually("cleanup recovered", || {
                k.db().read(|db| job::get(db, &job)).unwrap().state == job::JobState::Done
            })
            .await;
            assert!(!path.exists());
            assert_eq!(clean(&k, &artifact), Ok("removed"));
            k.shutdown().await;
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn cleanup_retries_io_errors_and_never_removes_replacements_or_contents() {
            let home = testkit::temp_home();
            let clock = Clock::manual(testkit::START);
            let k = testkit::open(home.clone(), clock.clone(), vec![Box::new(Jobs)]);
            let ws = testkit::first_workspace(&k);
            let parent = home.root().join(FOLDER);
            let id = new_id("think");
            let (artifact, lock) = prepare(&k, &id).unwrap();
            drop(lock);
            let replaced = parent.join(&id);
            let moved = parent.join("moved");
            std::fs::rename(&replaced, &moved).unwrap();
            std::fs::create_dir(&replaced).unwrap();
            assert_eq!(clean(&k, &artifact), Ok("retained"));
            assert!(replaced.is_dir());
            assert!(moved.is_dir());

            let id = new_id("think");
            let (artifact, lock) = prepare(&k, &id).unwrap();
            drop(lock);
            let path = parent.join(&id);
            let file = path.join("owner-evidence.txt");
            std::fs::write(&file, "keep this").unwrap();
            assert_eq!(clean(&k, &artifact), Ok("nonempty"));
            assert_eq!(std::fs::read_to_string(&file).unwrap(), "keep this");
            std::fs::remove_file(file).unwrap();

            std::fs::set_permissions(&parent, std::fs::Permissions::from_mode(0o500)).unwrap();
            let writable_anyway = clean(&k, &artifact).is_ok();
            if !writable_anyway {
                let job = k
                    .db()
                    .write(|tx| tx.enqueue(NewJob::new(&ws, JOB, serde_json::to_value(&artifact)?)))
                    .unwrap();
                k.start().await.unwrap();
                testkit::eventually("the first cleanup attempt was retried", || {
                    let job = k.db().read(|db| job::get(db, &job)).unwrap();
                    job.state == job::JobState::Queued && job.attempts == 1
                })
                .await;
                std::fs::set_permissions(&parent, std::fs::Permissions::from_mode(0o700)).unwrap();
                clock.advance(MINUTE);
                testkit::eventually("cleanup succeeded on retry", || {
                    k.db().read(|db| job::get(db, &job)).unwrap().state == job::JobState::Done
                })
                .await;
            }
            std::fs::set_permissions(&parent, std::fs::Permissions::from_mode(0o700)).unwrap();
            assert!(!path.exists());
            assert!(replaced.is_dir());
            k.shutdown().await;
        }
    }
}
