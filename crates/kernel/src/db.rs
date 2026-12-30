//! SQLite in WAL mode: one writer, pooled readers, namespaced migrations, and an event log written
//! in the same transaction as the change it describes.
//!
//! Calls are synchronous on purpose. Keep transaction bodies free of network or file work and
//! never hold one across an `.await` (the types prevent it).

use crate::clock::{Clock, Ms};
use crate::error::{Code, Error, Result};
use crate::event::{Event, NewEvent};
use crate::machine::Machine;
use crate::people::agents::{AgentScope, AgentScopeFn};
use crate::saved_signins::{self, Reset};
use rusqlite::{Connection, OptionalExtension, params};
use serde::de::DeserializeOwned;
use sha2::{Digest, Sha256};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex, MutexGuard};
use tokio::sync::broadcast;

mod snapshot;
pub use snapshot::{clear_local_snapshot_state, snapshot_to};

/// One forward-only schema step. Never edit one that has shipped: add another.
#[derive(Debug, Clone, Copy)]
pub struct Migration {
    pub module: &'static str,
    pub version: u32,
    pub sql: &'static str,
}

/// The server owns role and workspace checks. Delayed work must use the live grant
/// on the transaction's own connection, never the role saved with a queued request.
pub(crate) type MemberWrite = fn(&Connection, &str, &str) -> Result<bool>;

#[derive(Clone)]
pub struct Db {
    pub(crate) choices: Option<crate::tool_choice::ToolChoices>,
    pub(crate) media: Option<crate::paid_media::PendingMedia>,
    pub(crate) member_write: Option<MemberWrite>,
    pub(crate) agent_scope: Option<AgentScopeFn>,
    pub(crate) chat_readers: Option<crate::kernel::ChatReaders>,
    browser_signin_home: Option<PathBuf>,
    inner: Arc<Inner>,
}
/// Wakes remembered; thousands pass only while many jobs end at once.
const WOKEN_KEPT: usize = 4096;
struct Inner {
    path: PathBuf,
    writer: Mutex<Connection>,
    readers: Mutex<Vec<Connection>>,
    /// Reads going on now.
    reading: AtomicUsize,
    closed: AtomicBool,
    clock: Clock,
    committed: broadcast::Sender<Arc<Event>>,
    saved_signins: saved_signins::Accesses,
    /// The newest `wake_jobs`, numbered. A job that is about to wait asks whether its key was woken since it began.
    woken: Mutex<(u64, VecDeque<(u64, String)>)>,
}

/// Detect commits during asynchronous reads, then compare again while holding
/// the writer transaction. SQLite versions can only be compared on this same connection.
pub struct CommitObserver(Connection);

impl CommitObserver {
    pub fn version(&self) -> Result<i64> {
        Ok(self.0.query_row("PRAGMA data_version", [], |row| row.get(0))?)
    }
}

/// A write transaction. Dereferences to the SQLite connection for ordinary SQL.
pub struct Tx<'a> {
    pub choices: Option<crate::tool_choice::ToolChoices>,
    /// Work is stopped deep inside transactions; what it still owes is told in the same one.
    pub media: Option<crate::paid_media::PendingMedia>,
    member_write: Option<MemberWrite>,
    agent_scope: Option<AgentScopeFn>,
    chat_readers: Option<crate::kernel::ChatReaders>,
    conn: &'a Connection,
    pub now: Ms,
    actor: String,
    events: RefCell<Vec<Event>>,
    committed: RefCell<Vec<Box<dyn FnOnce()>>>,
    saved_signin_resets: RefCell<Vec<Reset>>,
    pub(crate) woken: RefCell<Vec<String>>,
}
impl std::ops::Deref for Tx<'_> {
    type Target = Connection;
    fn deref(&self) -> &Connection {
        self.conn
    }
}

impl Tx<'_> {
    /// Finish a local publication after SQLite succeeds, before events or the next writer.
    /// The callback must not reenter the database. Rollback drops it without running it.
    pub fn after_commit(&self, publish: impl FnOnce() + 'static) {
        self.committed.borrow_mut().push(Box::new(publish));
    }

    pub fn invalidate_host_saved_signins(&self) {
        self.saved_signin_resets.borrow_mut().push(Reset::Host);
    }

    pub fn invalidate_profile_saved_signins(&self, workspace: &str, profile: &str) {
        self.saved_signin_resets.borrow_mut().push(Reset::Profile((workspace.into(), profile.into())));
    }
}

fn open(path: &Path) -> Result<Connection> {
    let c = Connection::open(path)?;
    c.busy_timeout(std::time::Duration::from_secs(10))?;
    c.execute_batch(
        "PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; PRAGMA foreign_keys=ON; PRAGMA temp_store=MEMORY; PRAGMA cache_size=-16000;",
    )?;
    c.set_prepared_statement_cache_capacity(256);
    Ok(c)
}
fn closing() -> Error {
    Error::new(Code::Unavailable, "Chausar is closing.").recovery("Open it again, then repeat this.")
}
/// Counted from before the connection is there until it is put back or gone.
struct Reading<'a>(&'a Inner);
impl<'a> Reading<'a> {
    fn begin(i: &'a Inner) -> Result<Self> {
        i.reading.fetch_add(1, SeqCst);
        let me = Reading(i);
        if i.closed.load(SeqCst) { Err(closing()) } else { Ok(me) }
    }
}
impl Drop for Reading<'_> {
    fn drop(&mut self) {
        self.0.reading.fetch_sub(1, SeqCst);
    }
}
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

impl Db {
    /// Check a device's current write grant on the connection used for a read.
    pub fn member_can_write_in(&self, c: &Connection, device: &str, workspace: &str) -> Result<bool> {
        self.member_write.map_or(Ok(false), |check| check(c, device, workspace))
    }

    pub fn open(path: &Path, clock: Clock) -> Result<Self> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let (committed, _) = broadcast::channel(4096);
        let db = Db {
            choices: None,
            media: None,
            member_write: None,
            agent_scope: None,
            chat_readers: None,
            browser_signin_home: None,
            inner: Arc::new(Inner {
                path: path.to_path_buf(),
                writer: Mutex::new(open(path)?),
                readers: Mutex::new(Vec::new()),
                reading: AtomicUsize::new(0),
                closed: AtomicBool::new(false),
                clock,
                committed,
                saved_signins: Default::default(),
                woken: Mutex::default(),
            }),
        };
        Ok(db)
    }

    pub(crate) fn track_browser_signins(&mut self, home: &Path) -> Result<()> {
        crate::mark::browser_signins::track(&lock(&self.inner.writer))?;
        self.browser_signin_home = Some(home.to_path_buf());
        Ok(())
    }

    pub fn observe_commits(&self) -> Result<CommitObserver> {
        let conn = Connection::open_with_flags(self.path(), rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        conn.busy_timeout(std::time::Duration::from_secs(10))?;
        Ok(CommitObserver(conn))
    }

    pub fn path(&self) -> &Path {
        &self.inner.path
    }

    /// Apply pending migrations. Each runs in its own transaction; a changed, already-applied
    /// migration stops startup instead of guessing.
    pub fn migrate(&self, migrations: &[Migration]) -> Result<usize> {
        let mut w = lock(&self.inner.writer);
        w.execute_batch(
            "CREATE TABLE IF NOT EXISTS schema_migrations(module TEXT NOT NULL, version INTEGER NOT NULL, checksum TEXT NOT NULL, applied_at INTEGER NOT NULL, PRIMARY KEY(module, version)) STRICT;",
        )?;
        let pending = |w: &Connection, m: &Migration| -> Result<bool> {
            let sum = hex::encode(Sha256::digest(m.sql.as_bytes()));
            let old: Option<String> = w
                .query_row(
                    "SELECT checksum FROM schema_migrations WHERE module=? AND version=?",
                    params![m.module, m.version],
                    |r| r.get(0),
                )
                .optional()?;
            match old {
                Some(o) if o == sum => Ok(false),
                Some(_) => Err(Error::internal(format!(
                    "migration {}:{} changed after it was applied",
                    m.module, m.version
                ))
                .recovery("Update Chausar to a newer version, or restore the latest backup.")),
                None => Ok(true),
            }
        };
        let mut todo = Vec::new();
        for m in migrations {
            if pending(&w, m)? {
                todo.push(*m);
            }
        }
        let existing: i64 = w.query_row("SELECT count(*) FROM schema_migrations", [], |r| r.get(0))?;
        if !todo.is_empty() && existing > 0 {
            // Two batches can run in the same millisecond, or after a clock reset.
            // Keep the earlier backup and give the newer snapshot its own name.
            let now = self.inner.clock.now();
            let mut copy = self.inner.path.with_extension(format!("before-{now}.sqlite"));
            if copy.try_exists()? {
                copy =
                    self.inner.path.with_extension(format!("before-{now}-{}.sqlite", uuid::Uuid::now_v7()));
            }
            snapshot_to(&w, &copy)?;
        }
        for m in &todo {
            let tx = w.transaction()?;
            tx.execute_batch(m.sql)
                .map_err(|e| Error::internal(format!("migration {}:{}: {e}", m.module, m.version)))?;
            tx.execute(
                "INSERT INTO schema_migrations VALUES(?,?,?,?)",
                params![
                    m.module,
                    m.version,
                    hex::encode(Sha256::digest(m.sql.as_bytes())),
                    self.inner.clock.now()
                ],
            )?;
            tx.commit()?;
        }
        Ok(todo.len())
    }

    pub fn read<T>(&self, f: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        let _now = Reading::begin(&self.inner)?;
        let conn = match lock(&self.inner.readers).pop() {
            Some(c) => c,
            None => {
                let c = open(&self.inner.path)?;
                c.execute_batch("PRAGMA query_only=ON;")?;
                c
            }
        };
        let out = f(&conn);
        let mut pool = lock(&self.inner.readers);
        if pool.len() < 8 && !self.inner.closed.load(SeqCst) {
            pool.push(conn);
        }
        out
    }
    /// Let go of the data file for good, whoever still holds this database: nothing is read or
    /// written after it. SQLite writes the last pages when the last connection closes; left to the
    /// end of the process, that can land on a file that somebody has already put in its place. False
    /// when something was still reading after `wait`.
    pub fn close(&self, wait: std::time::Duration) -> bool {
        let i = &self.inner;
        i.closed.store(true, SeqCst);
        let begun = std::time::Instant::now();
        while i.reading.load(SeqCst) > 0 && begun.elapsed() < wait {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let all = i.reading.load(SeqCst) == 0;
        lock(&i.readers).clear();
        let mut w = lock(&i.writer);
        match Connection::open_in_memory() {
            Ok(none) => {
                drop(std::mem::replace(&mut *w, none));
                all
            }
            Err(_) => false,
        }
    }

    /// Run `f` in an immediate transaction as `actor`. Events emitted inside are published only
    /// after the commit succeeds.
    pub fn write_as<T>(&self, actor: &str, f: impl FnOnce(&Tx) -> Result<T>) -> Result<T> {
        self.write_guarded(actor, f, || Ok(()))
    }

    pub(crate) fn saved_signin_access(&self, scope: Option<(&str, &str)>) -> saved_signins::Access {
        self.inner.saved_signins.capture(scope)
    }

    pub(crate) fn write_guarded<T, G>(
        &self,
        actor: &str,
        f: impl FnOnce(&Tx) -> Result<T>,
        before_commit: impl FnOnce() -> Result<G>,
    ) -> Result<T> {
        let mut w = lock(&self.inner.writer);
        if self.inner.closed.load(SeqCst) {
            return Err(closing());
        }
        let sql = w.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let changes = sql.total_changes();
        let tx = Tx {
            choices: self.choices,
            media: self.media,
            member_write: self.member_write,
            agent_scope: self.agent_scope,
            chat_readers: self.chat_readers,
            conn: &sql,
            now: self.inner.clock.now(),
            actor: actor.to_string(),
            events: RefCell::default(),
            committed: RefCell::default(),
            saved_signin_resets: RefCell::default(),
            woken: RefCell::default(),
        };
        let out = f(&tx)?;
        let mark = if let Some(home) = &self.browser_signin_home
            && sql.total_changes() != changes
        {
            // An acknowledged erasure must survive a database-only rollback.
            crate::mark::browser_signins::before_commit(&tx, home)?
        } else {
            Default::default()
        };
        let (events, woken) = (tx.events.into_inner(), tx.woken.into_inner());
        let resets = tx.saved_signin_resets.into_inner();
        let publications = tx.committed.into_inner();
        let guard = match before_commit() {
            Ok(guard) => guard,
            Err(error) => {
                mark.restore()?;
                return Err(error);
            }
        };
        let committed = self.inner.saved_signins.commit(resets, || Ok(sql.commit()?));
        drop(guard);
        if let Err(error) = committed {
            mark.restore_if_rolled_back(&w)?;
            return Err(error);
        }
        for publish in publications {
            publish();
        }
        // Before the next write can begin, so that no job lies down to sleep without seeing it.
        if !woken.is_empty() {
            let mut w = lock(&self.inner.woken);
            for key in woken {
                w.0 += 1;
                let n = w.0;
                w.1.push_back((n, key));
            }
            let over = w.1.len().saturating_sub(WOKEN_KEPT);
            w.1.drain(..over);
        }
        for e in events {
            let _ = self.inner.committed.send(Arc::new(e));
        }
        Ok(out)
    }
    /// How many times jobs were woken so far.
    pub(crate) fn wakes(&self) -> u64 {
        lock(&self.inner.woken).0
    }
    /// Whether `key` was woken after `since`. When that is too long ago to say, yes: waking early does no harm.
    pub(crate) fn woken_since(&self, since: u64, key: &str) -> bool {
        let w = lock(&self.inner.woken);
        let forgotten = w.1.front().is_some_and(|(n, _)| *n > since + 1);
        forgotten || w.1.iter().any(|(n, k)| *n > since && k == key)
    }
    pub fn write<T>(&self, f: impl FnOnce(&Tx) -> Result<T>) -> Result<T> {
        self.write_as("system", f)
    }

    /// Committed events as they happen. Lagging receivers must catch up with `events_after`.
    pub fn watch(&self) -> broadcast::Receiver<Arc<Event>> {
        self.inner.committed.subscribe()
    }
    pub fn events_after(&self, seq: i64, limit: usize) -> Result<Vec<Event>> {
        self.read(|c| {
            let mut q = c.prepare_cached("SELECT seq,workspace_id,topic,kind,entity_id,data,actor,at FROM events WHERE seq>? ORDER BY seq LIMIT ?")?;
            let rows = q.query_map(params![seq, limit as i64], Event::from_row)?;
            Ok(rows.collect::<rusqlite::Result<_>>()?)
        })
    }
    pub fn last_seq(&self) -> Result<i64> {
        self.read(|c| Ok(c.query_row("SELECT coalesce(max(seq),0) FROM events", [], |r| r.get(0))?))
    }
    /// Consistent copy of the database with local browser sign-ins excluded, safe while running.
    pub fn backup_to(&self, path: &Path) -> Result<()> {
        if path.exists() {
            return Err(Error::conflict("A backup with that name already exists."));
        }
        self.read(|c| Ok(snapshot_to(c, path)?))
    }
    /// Rebuild the database file so pages freed earlier (which still hold old rows) are gone.
    /// Takes time in proportion to the database's size and holds the writer meanwhile.
    pub fn vacuum(&self) -> Result<()> {
        let w = lock(&self.inner.writer);
        w.execute_batch("VACUUM;")?;
        Ok(())
    }
    /// Move the write-ahead log into the main file and empty it, so overwritten pages do not
    /// linger there. True when every page made it (a reader holding an old snapshot can stop it).
    pub fn checkpoint(&self) -> Result<bool> {
        let w = lock(&self.inner.writer);
        let busy: i64 = w.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| r.get(0))?;
        Ok(busy == 0)
    }
    /// `ok`, or what SQLite found wrong.
    pub fn check(&self) -> Result<String> {
        self.read(|c| Ok(c.query_row("PRAGMA quick_check", [], |r| r.get(0))?))
    }
}

impl Tx<'_> {
    pub fn chat_reader_key(&self, workspace: &str, device: &str) -> Result<String> {
        self.chat_readers
            .map_or_else(|| Ok(device.into()), |resolve| Ok(resolve.0(self, workspace, device)?.cursor))
    }

    /// Without a device registry there is no way to verify a saved login.
    pub fn member_can_write(&self, device: &str, workspace: &str) -> Result<bool> {
        self.member_write.map_or(Ok(false), |check| check(self, device, workspace))
    }

    pub fn agent_scope(&self, device: &str, workspace: &str) -> Result<Option<AgentScope>> {
        self.agent_scope.map_or(Ok(None), |f| f(self, device, workspace))
    }

    pub fn actor(&self) -> &str {
        &self.actor
    }
    /// Append to the event log. Topic is the plural entity name, kind is past tense.
    pub fn emit(&self, e: NewEvent) -> Result<i64> {
        self.prepare_cached(
            "INSERT INTO events(workspace_id,topic,kind,entity_id,data,actor,at) VALUES(?,?,?,?,?,?,?)",
        )?
        .execute(params![
            e.workspace_id,
            e.topic,
            e.kind,
            e.entity_id,
            e.data.to_string(),
            self.actor,
            self.now
        ])?;
        let seq = self.last_insert_rowid();
        self.events.borrow_mut().push(Event {
            seq,
            workspace_id: e.workspace_id,
            topic: e.topic,
            kind: e.kind,
            entity_id: e.entity_id,
            data: e.data,
            actor: self.actor.clone(),
            at: self.now,
        });
        Ok(seq)
    }

    /// Move `id` through machine `M`. Reads the current state from `M::TABLE`, checks the table,
    /// updates `state` and `updated_at`, logs the transition and emits a `state` event.
    /// The table must have `id`, `workspace_id`, `state` and `updated_at`.
    pub fn advance<M: Machine>(&self, id: &str, event: M::Event, reason: Option<&str>) -> Result<M::State> {
        let (raw, ws): (String, Option<String>) = self
            .query_row(&format!("SELECT state, workspace_id FROM {} WHERE id=?", M::TABLE), [id], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .optional()?
            .ok_or_else(|| Error::not_found(M::NAME, id))?;
        let from = M::parse(&raw)
            .ok_or_else(|| Error::internal(format!("{} {id} has unknown state {raw}", M::NAME)))?;
        let to = M::step(from, event)?;
        self.execute(
            &format!("UPDATE {} SET state=?, updated_at=? WHERE id=?", M::TABLE),
            params![M::state_str(to), self.now, id],
        )?;
        self.prepare_cached("INSERT INTO transitions(machine,entity_id,workspace_id,from_state,event,to_state,reason,actor,at) VALUES(?,?,?,?,?,?,?,?,?)")?
            .execute(params![M::NAME, id, ws, raw, M::event_str(event), M::state_str(to), reason, self.actor, self.now])?;
        self.emit(NewEvent {
            workspace_id: ws,
            topic: M::TABLE.into(),
            kind: "state".into(),
            entity_id: id.into(),
            data: serde_json::json!({"machine": M::NAME, "from": raw, "event": M::event_str(event), "to": M::state_str(to), "reason": reason}),
        })?;
        Ok(to)
    }
}

/// Read a JSON column into a typed value.
pub fn json_col<T: DeserializeOwned>(r: &rusqlite::Row, idx: &str) -> rusqlite::Result<T> {
    let raw: String = r.get(idx)?;
    serde_json::from_str(&raw)
        .map_err(|e| rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(e)))
}
/// Read a text column holding a snake_case enum.
pub fn enum_col<T: DeserializeOwned>(r: &rusqlite::Row, idx: &str) -> rusqlite::Result<T> {
    let raw: String = r.get(idx)?;
    serde_json::from_value(serde_json::Value::String(raw))
        .map_err(|e| rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(e)))
}
/// The stored text of a snake_case enum.
pub fn enum_str<T: serde::Serialize>(v: &T) -> Result<String> {
    match serde_json::to_value(v)? {
        serde_json::Value::String(s) => Ok(s),
        other => Err(Error::internal(format!("not a plain enum: {other}"))),
    }
}
pub fn new_id(prefix: &str) -> String {
    format!("{prefix}_{}", uuid::Uuid::now_v7().simple())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn count(p: &Path) -> i64 {
        Connection::open(p).unwrap().query_row("SELECT count(*) FROM t", [], |r| r.get(0)).unwrap()
    }

    #[test]
    fn the_pre_migration_snapshot_has_no_browser_signins() {
        let dir = tempfile::tempdir().unwrap();
        let db = Db::open(&dir.path().join("state.sqlite"), Clock::manual(42)).unwrap();
        db.migrate(&[Migration {
            module: "fixture",
            version: 1,
            sql: "CREATE TABLE secrets(name TEXT PRIMARY KEY, sealed BLOB, updated_at INT);
                  INSERT INTO secrets VALUES ('browser-saved-signin:00:01:fixture', X'01', 1);
                  INSERT INTO secrets VALUES ('provider:fixture:key', X'02', 1);",
        }])
        .unwrap();
        db.migrate(&[Migration { module: "fixture", version: 2, sql: "CREATE TABLE t(x);" }]).unwrap();
        let names = |c: &Connection| -> Result<Vec<String>> {
            let mut q = c.prepare("SELECT name FROM secrets ORDER BY name")?;
            Ok(q.query_map([], |row| row.get(0))?.collect::<rusqlite::Result<_>>()?)
        };
        assert_eq!(db.read(names).unwrap().len(), 2);
        let copy = Connection::open(dir.path().join("state.before-42.sqlite")).unwrap();
        assert_eq!(names(&copy).unwrap(), ["provider:fixture:key"]);
    }

    #[test]
    fn migration_snapshots_in_the_same_millisecond_keep_both_states() {
        let dir = tempfile::tempdir().unwrap();
        let db = Db::open(&dir.path().join("state.sqlite"), Clock::manual(42)).unwrap();
        for (version, sql) in
            [(1, "CREATE TABLE t(x);"), (2, "INSERT INTO t VALUES(1);"), (3, "DELETE FROM t;")]
        {
            db.migrate(&[Migration { module: "fixture", version, sql }]).unwrap();
        }
        assert_eq!(count(&dir.path().join("state.before-42.sqlite")), 0);
        let copies: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| path.file_name().unwrap().to_string_lossy().starts_with("state.before-42-"))
            .collect();
        assert_eq!(copies.len(), 1);
        assert_eq!(count(&copies[0]), 1);
    }

    /// Somebody still holds the database when the engine has stopped, and an older file is put in its
    /// place: the old one's last pages must not be written over it when that somebody lets go.
    #[test]
    fn a_closed_database_never_touches_its_file_again() {
        let dir = std::env::temp_dir().join(format!("chausar-close-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (file, older) = (dir.join("a.sqlite"), dir.join("older.sqlite"));
        let db = Db::open(&file, Clock::System).unwrap();
        db.write(|tx| Ok(tx.execute_batch("CREATE TABLE t(x); INSERT INTO t VALUES(1);")?)).unwrap();
        db.backup_to(&older).unwrap();
        for _ in 0..50 {
            db.write(|tx| Ok(tx.execute("INSERT INTO t VALUES(2)", [])?)).unwrap();
        }
        let held = db.clone();
        let slow = db.clone();
        let reading = std::thread::spawn(move || {
            slow.read(|c| {
                std::thread::sleep(Duration::from_millis(150));
                Ok(c.query_row("SELECT count(*) FROM t", [], |r| r.get::<_, i64>(0))?)
            })
        });
        std::thread::sleep(Duration::from_millis(50));
        assert!(!db.close(Duration::from_millis(10)), "something still reads, and it says so");
        assert!(db.close(Duration::from_secs(5)), "it waits for it");
        assert_eq!(reading.join().unwrap().unwrap(), 51, "what had begun is finished");
        assert!(!file.with_extension("sqlite-wal").exists(), "everything is in the file");
        std::fs::copy(&older, &file).unwrap();
        assert_eq!(held.read(|_| Ok(())).unwrap_err().code, Code::Unavailable);
        assert_eq!(held.write(|_| Ok(())).unwrap_err().code, Code::Unavailable);
        drop((db, held));
        assert_eq!(count(&file), 1, "the older copy stays as it was put there");
        std::fs::remove_dir_all(dir).ok();
    }
}
