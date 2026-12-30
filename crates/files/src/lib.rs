//! Workspace files: real folders on disk under the engine home (and folders the owner links), every
//! version kept by content hash, trash, snapshots, search, previews, upload and download over HTTP,
//! git for repositories, terminals and background processes, and documents in and out.
//!
//! Read `paths` first (how a path is kept inside its workspace), then `store`.

pub mod archive;
mod cleanup;
pub mod documents;
pub mod forget;
pub mod git;
pub mod http;
pub mod index;
pub mod kept;
pub mod mime;
pub mod model;
pub mod ops;
pub mod paths;
pub mod preview;
mod revision;
mod shared;
pub mod sharing;
pub mod snapshot;
pub mod store;
pub mod terminals;
pub mod trash;
pub mod watch;
pub mod yes;

use chausar_kernel::{Kernel, Migration, Module, Result, Setup};
use std::sync::{Arc, OnceLock};

pub use http::FileRoutes;
pub use store::Store;

/// Run blocking file work off the async threads.
pub async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    tokio::task::spawn_blocking(f).await?
}

/// Live parts that exist only while the engine runs.
#[derive(Default)]
pub struct Running {
    watch: OnceLock<watch::Watch>,
}
impl Running {
    /// Start watching a folder the owner just linked.
    pub fn watch_more(&self, p: &std::path::Path) {
        if let Some(w) = self.watch.get() {
            w.add(p);
        }
    }
}

#[derive(Default)]
pub struct FilesModule {
    running: Arc<Running>,
}

#[async_trait::async_trait]
impl Module for FilesModule {
    /// Nothing here starts by itself; links to folders on this computer never arrive.
    fn waking(
        &self,
        _: &chausar_kernel::rusqlite::Connection,
        _: &str,
    ) -> chausar_kernel::Result<Option<Vec<chausar_kernel::hold::Waking>>> {
        Ok(Some(vec![]))
    }
    fn name(&self) -> &'static str {
        "files"
    }
    fn migrations(&self) -> Vec<Migration> {
        vec![
            Migration { module: "files", version: 1, sql: include_str!("schema.sql") },
            Migration { module: "files", version: 2, sql: include_str!("schema_2.sql") },
            Migration { module: "files", version: 3, sql: include_str!("schema_3.sql") },
            Migration { module: "files", version: 4, sql: include_str!("schema_4.sql") },
            Migration { module: "files", version: 5, sql: include_str!("schema_5.sql") },
            Migration { module: "files", version: 6, sql: include_str!("schema_6.sql") },
        ]
    }
    fn forget(
        &self,
        tx: &chausar_kernel::Tx,
        f: &chausar_kernel::Forget,
    ) -> Result<Option<Vec<chausar_kernel::Kept>>> {
        forget::forget(tx, f).map(Some)
    }
    fn register(&self, s: &mut Setup) {
        s.machine::<model::FileMachine>();
        s.machine::<terminals::TerminalMachine>();
        s.provide(Arc::new(http::Links::default()));
        s.provide(Arc::new(http::Sources::default()));
        s.provide(Arc::new(terminals::Hub::default()));
        s.provide(self.running.clone());
        s.job(index::JOB, IndexJob);
        s.job(cleanup::JOB, cleanup::Cleanup);
        ops::register(s);
        sharing::register(s);
        shared::register(s);
    }
    async fn start(&self, k: &Kernel) -> Result<()> {
        let db = k.db().clone();
        let home = k.home().clone();
        blocking(move || {
            let cleared = db.write(|tx| {
                store::reply::recover(tx, home.root())?;
                tx.execute_batch("PRAGMA secure_delete = ON")?;
                let result = index::clear_papers(tx, None);
                tx.execute_batch("PRAGMA secure_delete = OFF")?;
                result
            })?;
            if cleared > 0 && !db.checkpoint()? {
                tracing::warn!("old billing search rows will leave the log at the next checkpoint");
            }
            Ok(())
        })
        .await?;
        let lost = terminals::Terminals::of(k)?.recover()?;
        if lost > 0 {
            tracing::info!(lost, "terminals ended by the restart");
        }
        let store = Store::new(k.clone());
        match watch::start(store.clone()) {
            Ok(w) => {
                let _ = self.running.watch.set(w);
            }
            Err(e) => {
                tracing::warn!(error = ?e, "file changes made outside Chausar will be noticed only when folders are opened")
            }
        }
        tokio::task::spawn_blocking(move || {
            if let Err(e) = watch::catch_up(&store) {
                tracing::warn!(error = ?e, "could not check files for outside changes");
            }
        });
        let k2 = k.clone();
        tokio::spawn(async move {
            k2.stopping().cancelled().await;
            if let Ok(t) = terminals::Terminals::of(&k2) {
                t.stop_all();
            }
        });
        Ok(())
    }
}

/// The search-index job, built on each run from the kernel it runs in.
struct IndexJob;
#[async_trait::async_trait]
impl chausar_kernel::JobHandler for IndexJob {
    async fn run(&self, job: chausar_kernel::JobCtx) -> Result<chausar_kernel::Outcome> {
        index::IndexHandler(Store::new(job.k.clone())).run(job).await
    }
}
