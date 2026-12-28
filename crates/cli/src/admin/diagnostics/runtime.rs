use crate::backup::DB;
use chausar_kernel::rusqlite::{self, Connection, OpenFlags, OptionalExtension};
use chausar_kernel::{DAY, Ms, SECOND};
use serde::Serialize;
use std::io::Read;
use std::path::Path;
use std::time::Duration;

const FAILURE_SAMPLE: u32 = 5_000;
const ROW_SCAN_LIMIT: u32 = 50_000;

#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Database {
    Missing,
    Unreadable,
    Readable,
}

#[derive(Debug, Serialize)]
#[serde(tag = "status", content = "summary", rename_all = "snake_case")]
enum Section<T> {
    Available(T),
    Partial(T),
    Unavailable,
}

impl<T> Section<T> {
    fn collect(db: &Connection, boundary: &str, summarize: impl FnOnce(i64) -> rusqlite::Result<T>) -> Self {
        // Inspect one extra row to detect a partial count. Rowids bound the work,
        // but they do not tell us when a row was last updated.
        let Ok(omitted) = db.query_row(boundary, [ROW_SCAN_LIMIT], |r| r.get::<_, i64>(0)).optional() else {
            return Self::Unavailable;
        };
        match summarize(omitted.map_or(i64::MIN, |rowid| rowid + 1)) {
            Ok(value) if omitted.is_some() => Self::Partial(value),
            Ok(value) => Self::Available(value),
            Err(_) => Self::Unavailable,
        }
    }
}

#[derive(Debug, Serialize)]
pub(super) struct Runtime {
    pub(super) database: Database,
    failed_runs: Section<FailedRuns>,
    job_queue: Section<JobQueue>,
    mcp_health: Section<McpHealth>,
}

impl Runtime {
    pub(super) fn collect(home: &Path, now: Ms, stopped_lock_held: bool) -> Self {
        let path = home.join(DB);
        let mut report = Self {
            database: Database::Unreadable,
            failed_runs: Section::Unavailable,
            job_queue: Section::Unavailable,
            mcp_health: Section::Unavailable,
        };
        match path.symlink_metadata() {
            Ok(meta) if meta.is_file() => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                report.database = Database::Missing;
                return report;
            }
            _ => return report,
        }

        // A read-only connection can still create a missing WAL file. Decide how to
        // open the database before SQLite reads the schema, even on writable homes.
        let wal = home.join(format!("{DB}-wal")).symlink_metadata();
        let no_wal_data = match &wal {
            Ok(meta) => meta.is_file() && meta.len() == 0,
            Err(e) => e.kind() == std::io::ErrorKind::NotFound,
        };
        let immutable = stopped_lock_held
            && no_wal_data
            && home
                .join(format!("{DB}-journal"))
                .symlink_metadata()
                .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound);
        if !immutable
            && (!wal.is_ok_and(|m| m.is_file())
                || !home.join(format!("{DB}-shm")).symlink_metadata().is_ok_and(|m| m.is_file()))
        {
            // With no engine lock we cannot safely ignore WAL contents. Only
            // rollback-journal databases can be opened here without sidecars.
            let mut header = [0; 20];
            if std::fs::File::open(&path).and_then(|mut f| f.read_exact(&mut header)).is_err()
                || header[18..] != [1, 1]
            {
                return report;
            }
        }
        let Some(mut db) = open(&path, immutable) else {
            return report;
        };
        let Ok(db) = db.transaction() else {
            return report;
        };
        // The first read pins a consistent snapshot across the three summaries.
        if db.query_row("SELECT 1 FROM sqlite_schema LIMIT 1", [], |_| Ok(())).optional().is_err() {
            return report;
        }
        report.database = Database::Readable;
        report.failed_runs =
            Section::collect(&db, "SELECT rowid FROM runs ORDER BY rowid DESC LIMIT 1 OFFSET ?1", |from| {
                failed_runs(&db, now, from)
            });
        report.job_queue =
            Section::collect(&db, "SELECT rowid FROM jobs ORDER BY rowid DESC LIMIT 1 OFFSET ?1", |from| {
                job_queue(&db, now, from)
            });
        report.mcp_health = Section::collect(
            &db,
            "SELECT rowid FROM mcp_servers ORDER BY rowid DESC LIMIT 1 OFFSET ?1",
            |from| mcp_health(&db, from),
        );
        report
    }
}

fn open(path: &Path, immutable: bool) -> Option<Connection> {
    // A file URI keeps characters in the engine home's path out of SQLite's options.
    let parent = path.parent()?.canonicalize().ok()?;
    let mut uri = reqwest::Url::from_file_path(parent.join(path.file_name()?)).ok()?;
    uri.set_query(Some(if immutable { "immutable=1" } else { "readonly_shm=1" }));
    let db = Connection::open_with_flags(
        uri.as_str(),
        OpenFlags::SQLITE_OPEN_READ_ONLY
            | OpenFlags::SQLITE_OPEN_URI
            | OpenFlags::SQLITE_OPEN_NO_MUTEX
            | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )
    .ok()?;
    db.busy_timeout(Duration::from_millis(250)).ok()?;
    db.execute_batch("PRAGMA trusted_schema=OFF; PRAGMA temp_store=MEMORY;").ok()?;
    Some(db)
}

#[derive(Debug, Serialize)]
struct FailedRuns {
    window_hours: u32,
    failed: i64,
    grouped: i64,
    by_error_code: Vec<FailureCount>,
}

#[derive(Debug, Serialize)]
struct FailureCount {
    code: String,
    runs: i64,
}

fn failed_runs(db: &Connection, now: Ms, from: i64) -> rusqlite::Result<FailedRuns> {
    let cutoff = now.saturating_sub(DAY);
    let failed = db.query_row(
        "SELECT count(*) FROM runs NOT INDEXED
         WHERE rowid >= ?1 AND state = 'failed' AND coalesce(ended_at, updated_at) BETWEEN ?2 AND ?3",
        (from, cutoff, now),
        |r| r.get(0),
    )?;
    // Only parse bounded error records from the most recent failures. Messages and provider
    // details can contain user data. Only fixed kernel codes may leave SQLite.
    let by_error_code = db
        .prepare(
            "WITH recent AS MATERIALIZED (
                 SELECT rowid
                 FROM runs NOT INDEXED
                 WHERE rowid >= ?1 AND state = 'failed' AND coalesce(ended_at, updated_at) BETWEEN ?2 AND ?3
                 ORDER BY coalesce(ended_at, updated_at) DESC, rowid DESC LIMIT ?4
             ), codes AS (
                 SELECT CASE WHEN octet_length(error) <= 65536 THEN
                     CASE WHEN json_valid(error) THEN error->>'$.code' END
                 END AS code FROM recent CROSS JOIN runs WHERE runs.rowid = recent.rowid
             )
             SELECT CASE WHEN code IN (
                 'invalid_input', 'not_found', 'conflict', 'not_allowed_now', 'denied', 'approval_required',
                 'auth_required', 'missing', 'rate_limited', 'budget_exceeded', 'unavailable', 'timeout',
                 'cancelled', 'uncertain', 'internal'
             ) THEN code ELSE 'unclassified' END AS category, count(*)
             FROM codes GROUP BY category ORDER BY count(*) DESC, category",
        )?
        .query_map((from, cutoff, now, FAILURE_SAMPLE), |r| {
            Ok(FailureCount { code: r.get(0)?, runs: r.get(1)? })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let grouped = by_error_code.iter().map(|group| group.runs).sum();
    Ok(FailedRuns { window_hours: 24, failed, grouped, by_error_code })
}

#[derive(Debug, Serialize)]
struct JobQueue {
    queued_due: i64,
    queued_scheduled: i64,
    oldest_due_seconds: Option<Ms>,
    running: i64,
    expired_leases: i64,
    waiting: i64,
    waiting_timers_due: i64,
    failed_last_24_hours: i64,
}

fn job_queue(db: &Connection, now: Ms, from: i64) -> rusqlite::Result<JobQueue> {
    db.query_row(
        "SELECT count(*) FILTER (WHERE state = 'queued' AND run_at <= ?1),
                count(*) FILTER (WHERE state = 'queued' AND run_at > ?1),
                min(run_at) FILTER (WHERE state = 'queued' AND run_at <= ?1),
                count(*) FILTER (WHERE state = 'running'),
                count(*) FILTER (WHERE state = 'running' AND lease_until < ?1),
                count(*) FILTER (WHERE state = 'waiting'),
                count(*) FILTER (WHERE state = 'waiting' AND run_at > 0 AND run_at <= ?1),
                count(*) FILTER (WHERE state = 'failed' AND updated_at BETWEEN ?2 AND ?1)
         FROM jobs NOT INDEXED WHERE rowid >= ?3 AND state IN ('queued', 'running', 'waiting', 'failed')",
        (now, now.saturating_sub(DAY), from),
        |r| {
            Ok(JobQueue {
                queued_due: r.get(0)?,
                queued_scheduled: r.get(1)?,
                oldest_due_seconds: r.get::<_, Option<Ms>>(2)?.map(|at| now.saturating_sub(at) / SECOND),
                running: r.get(3)?,
                expired_leases: r.get(4)?,
                waiting: r.get(5)?,
                waiting_timers_due: r.get(6)?,
                failed_last_24_hours: r.get(7)?,
            })
        },
    )
}

#[derive(Debug, Serialize)]
struct McpHealth {
    configured: i64,
    disabled: i64,
    last_known_ready: i64,
    last_known_failed: i64,
    added: i64,
    unknown: i64,
}

fn mcp_health(db: &Connection, from: i64) -> rusqlite::Result<McpHealth> {
    db.query_row(
        "SELECT count(*),
                count(*) FILTER (WHERE enabled = 0),
                count(*) FILTER (WHERE enabled = 1 AND state = 'ready'),
                count(*) FILTER (WHERE enabled = 1 AND state = 'failed'),
                count(*) FILTER (WHERE enabled = 1 AND state = 'added'),
                count(*) FILTER (WHERE enabled NOT IN (0, 1)
                    OR (enabled = 1 AND state NOT IN ('added', 'ready', 'failed')))
         FROM mcp_servers NOT INDEXED WHERE rowid >= ?1 AND state <> 'removed'",
        [from],
        |r| {
            Ok(McpHealth {
                configured: r.get(0)?,
                disabled: r.get(1)?,
                last_known_ready: r.get(2)?,
                last_known_failed: r.get(3)?,
                added: r.get(4)?,
                unknown: r.get(5)?,
            })
        },
    )
}
