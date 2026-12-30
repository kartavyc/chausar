//! Test helpers shared by every crate: the real kernel on a temporary home with a manual clock.
//! There is no fake engine; tests exercise the same code the product runs.

use crate::clock::Clock;
use crate::error::Result;
use crate::kernel::{Actor, Ctx, Home, Kernel, Module, Options};
use crate::vault::Sealer;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// 2026-01-05 10:00 in Kolkata, a Monday.
pub const START: i64 = 1_767_587_400_000;

/// Not secret at all; for tests only.
pub struct PlainSealer;
impl Sealer for PlainSealer {
    fn seal(&self, plain: &[u8]) -> Result<Vec<u8>> {
        Ok(plain.iter().rev().copied().collect())
    }
    fn open(&self, sealed: &[u8]) -> Result<Vec<u8>> {
        self.seal(sealed)
    }
}

pub fn temp_home() -> Home {
    Home::new(std::env::temp_dir().join(format!("chausar-test-{}", uuid::Uuid::new_v4().simple())))
}
/// The data as it is on disk at this moment, for an engine that loses its power now. The same place
/// must come back, not a copy of it: a copy elsewhere starts asleep (`mark`), a power cut does not.
pub struct PowerCut(std::path::PathBuf);
/// The power goes out in `k`. What it does from now on is lost; nothing gets to tidy up.
pub fn power_cut(k: &Kernel) -> PowerCut {
    let aside = temp_home().root().to_path_buf();
    // The database last: the marks beside it may be older than it, as after a real power cut.
    copy_beside(k.home().root(), &aside);
    // Losing power leaves local editor state and device choices intact. The owner's
    // backup operation deliberately removes them, so take a consistent SQLite image here.
    k.db()
        .read(|db| {
            db.backup(rusqlite::MAIN_DB, aside.join(DATABASE), None::<fn(rusqlite::backup::Progress)>)?;
            Ok(())
        })
        .expect("the database as it is");
    PowerCut(aside)
}
impl PowerCut {
    /// The old engine is gone and its folder holds what was on disk then. The folder is the same
    /// one under a new name, so nothing the old engine still does by path can reach it.
    pub async fn home(self, old: &Kernel) -> Home {
        old.shutdown().await;
        let root = old.home().root();
        for e in std::fs::read_dir(root).expect("the home").flatten() {
            let gone = match e.file_type().is_ok_and(|t| t.is_dir()) {
                true => std::fs::remove_dir_all(e.path()),
                false => std::fs::remove_file(e.path()),
            };
            // Something the old engine was still putting away may have gone by itself.
            match gone {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => panic!("not cleared: {e}"),
                _ => {}
            }
        }
        for e in std::fs::read_dir(&self.0).expect("what was on disk").flatten() {
            std::fs::rename(e.path(), root.join(e.file_name())).expect("put there");
        }
        let _ = std::fs::remove_dir(&self.0);
        let home = temp_home();
        std::fs::rename(root, home.root()).expect("the same folder");
        home
    }
}
const DATABASE: &str = "chausar.sqlite";
fn copy_beside(from: &std::path::Path, to: &std::path::Path) {
    // Create each copy privately, then restore its mode. A restart cannot make a
    // private agent directory readable by other users (or repair an unsafe one).
    #[cfg(unix)]
    use std::os::unix::fs::DirBuilderExt;
    let entries = match std::fs::read_dir(from) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
        Err(e) => panic!("cannot snapshot folder: {e}"),
    };
    #[cfg(unix)]
    let permissions = match std::fs::metadata(from) {
        Ok(meta) => meta.permissions(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
        Err(e) => panic!("cannot read folder permissions: {e}"),
    };
    #[cfg(unix)]
    std::fs::DirBuilder::new().mode(0o700).create(to).expect("a folder");
    #[cfg(not(unix))]
    std::fs::create_dir(to).expect("a folder");
    for e in entries.flatten() {
        let (path, name) = (e.path(), e.file_name());
        if path.is_dir() {
            copy_beside(&path, &to.join(name));
        } else if !name.to_string_lossy().starts_with(DATABASE) {
            // A file that is being replaced may be gone by now.
            let _ = std::fs::copy(&path, to.join(name));
        }
    }
    #[cfg(unix)]
    std::fs::set_permissions(to, permissions).expect("the original folder permissions");
}
/// Open, without starting, a kernel in `home`. Call twice with the same home to test restarts.
pub fn open(home: Home, clock: Clock, modules: Vec<Box<dyn Module>>) -> Kernel {
    let k = Kernel::open(Options { home, clock, sealer: Arc::new(PlainSealer), slots: 8 }, modules)
        .expect("kernel opens");
    opened().lock().unwrap_or_else(|e| e.into_inner()).push(k.downgrade());
    k
}
fn opened() -> &'static std::sync::Mutex<Vec<crate::kernel::WeakKernel>> {
    static OPENED: std::sync::OnceLock<std::sync::Mutex<Vec<crate::kernel::WeakKernel>>> =
        std::sync::OnceLock::new();
    OPENED.get_or_init(Default::default)
}
/// What a screen showed for request `id` edited to `input` (`approvals.preview`), for its yes.
pub async fn seen_edited(k: &Kernel, id: &str, input: &serde_json::Value) -> String {
    let o = owner(k);
    let v =
        o.call("approvals.preview", serde_json::json!({"id": id, "input": input})).await.expect("preview");
    v["bound"].as_str().unwrap_or_default().to_string()
}
/// What a screen that opened request `id` now would have read: its `facts.bound`, for the `seen` of
/// a yes (`approvals.answer`). Takes the id as text or as JSON. Empty when no test kernel has it.
pub fn seen(id: impl serde::Serialize) -> String {
    let id = match serde_json::to_value(id).unwrap_or_default() {
        serde_json::Value::String(s) => s,
        v => v.to_string(),
    };
    for k in opened().lock().unwrap_or_else(|e| e.into_inner()).iter().filter_map(|w| w.upgrade()) {
        if let Ok(a) = k.db().read(|c| crate::approval::get(c, &id)) {
            return a.facts.bound.unwrap_or_default();
        }
    }
    String::new()
}
/// A started kernel on a fresh home with a manual clock.
pub async fn kernel(modules: Vec<Box<dyn Module>>) -> Kernel {
    let k = open(temp_home(), Clock::manual(START), modules);
    k.start().await.expect("kernel starts");
    k
}
pub fn first_workspace(k: &Kernel) -> String {
    k.db()
        .read(|c| Ok(c.query_row("SELECT id FROM workspaces ORDER BY created_at LIMIT 1", [], |r| r.get(0))?))
        .expect("workspace")
}
pub fn owner(k: &Kernel) -> Ctx {
    k.ctx(Actor::Owner, Some(&first_workspace(k)))
}
pub fn agent(k: &Kernel, agent_id: &str) -> Ctx {
    k.ctx(Actor::Agent { agent_id: agent_id.into(), run_id: "run_test".into() }, Some(&first_workspace(k)))
}
/// Poll until `f` is true. The limit is generous so a busy machine does not look like a fault.
pub async fn eventually(what: &str, mut f: impl FnMut() -> bool) {
    let start = Instant::now();
    while !f() {
        assert!(start.elapsed() < Duration::from_secs(30), "timed out waiting for {what}");
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
}
