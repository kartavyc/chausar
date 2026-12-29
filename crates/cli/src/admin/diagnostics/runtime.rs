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
    fn collect(
        db: &Connection,
        table: &'static str,
        summarize: impl FnOnce(i64) -> rusqlite::Result<T>,
    ) -> Self {
        // Inspect one extra row to detect a partial count. Rowids bound the work,
        // but they do not tell us when a row was last updated.
        // Only fixed table names from this module are used in SQL.
        let boundary = format!("SELECT rowid FROM {table} NOT INDEXED ORDER BY rowid DESC LIMIT 1 OFFSET ?1");
        let Ok(omitted) = db.query_row(&boundary, [ROW_SCAN_LIMIT], |r| r.get::<_, i64>(0)).optional() else {
            return Self::Unavailable;
        };
        let from = match omitted {
            Some(i64::MAX) => return Self::Unavailable, // Not a real rowid boundary.
            Some(rowid) => rowid + 1,
            None => i64::MIN,
        };
        match summarize(from) {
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
    workspace_moves: Section<Vec<MoveStage>>,
    workspace_holds: Section<Holds>,
}

impl Runtime {
    pub(super) fn collect(home: &Path, now: Ms, stopped_lock_held: bool) -> Self {
        let path = home.join(DB);
        let mut report = Self {
            database: Database::Unreadable,
            failed_runs: Section::Unavailable,
            job_queue: Section::Unavailable,
            mcp_health: Section::Unavailable,
            workspace_moves: Section::Unavailable,
            workspace_holds: Section::Unavailable,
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
        // The first read pins a consistent snapshot across all summaries.
        if db.query_row("SELECT 1 FROM sqlite_schema LIMIT 1", [], |_| Ok(())).optional().is_err() {
            return report;
        }
        report.database = Database::Readable;
        report.failed_runs = match Section::collect(&db, "runs", |from| failed_runs(&db, now, from)) {
            Section::Available(summary) if summary.grouped < summary.failed => Section::Partial(summary),
            section => section,
        };
        report.job_queue = Section::collect(&db, "jobs", |from| job_queue(&db, now, from));
        report.mcp_health = Section::collect(&db, "mcp_servers", |from| mcp_health(&db, now, from));
        report.workspace_moves = Section::collect(&db, "moves", |from| move_stages(&db, now, from));
        report.workspace_holds = Section::collect(&db, "holds", |from| holds(&db, from));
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
    latest_failed_at: Option<Ms>,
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
    let (failed, latest_failed_at) = db.query_row(
        "SELECT count(*), max(coalesce(ended_at, updated_at)) FROM runs NOT INDEXED
         WHERE rowid >= ?1 AND state = 'failed' AND coalesce(ended_at, updated_at) BETWEEN ?2 AND ?3",
        (from, cutoff, now),
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let by_error_code = failure_codes(db, "runs", "coalesce(ended_at, updated_at)", now, from)?
        .into_iter()
        .map(|(code, runs)| FailureCount { code, runs })
        .collect::<Vec<_>>();
    let grouped = by_error_code.iter().map(|group| group.runs).sum();
    Ok(FailedRuns { window_hours: 24, failed, latest_failed_at, grouped, by_error_code })
}

fn failure_codes(
    db: &Connection,
    table: &'static str,
    time: &'static str,
    now: Ms,
    from: i64,
) -> rusqlite::Result<Vec<(String, i64)>> {
    // Only parse bounded error records from the most recent failures. Messages and provider
    // details can contain user data. Only fixed kernel codes may leave SQLite.
    db.prepare(&format!(
        "WITH recent AS MATERIALIZED (
                 SELECT rowid
                 FROM {table} NOT INDEXED
                 WHERE rowid >= ?1 AND state = 'failed' AND {time} BETWEEN ?2 AND ?3
                 ORDER BY {time} DESC, rowid DESC LIMIT ?4
             ), codes AS (
                 SELECT CASE WHEN octet_length(error) <= 65536 THEN
                     CASE WHEN json_valid(error) THEN error->>'$.code' END
                 END AS code FROM recent CROSS JOIN {table} WHERE {table}.rowid = recent.rowid
             )
             SELECT CASE WHEN code IN (
                 'invalid_input', 'not_found', 'conflict', 'not_allowed_now', 'denied', 'approval_required',
                 'auth_required', 'missing', 'rate_limited', 'budget_exceeded', 'unavailable', 'timeout',
                 'cancelled', 'uncertain', 'internal'
             ) THEN code ELSE 'unclassified' END AS category, count(*)
             FROM codes GROUP BY category ORDER BY count(*) DESC, category",
    ))?
    .query_map((from, now.saturating_sub(DAY), now, FAILURE_SAMPLE), |r| Ok((r.get(0)?, r.get(1)?)))?
    .collect()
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
    latest_failed_at: Option<Ms>,
    by_error_code: Section<std::collections::BTreeMap<String, i64>>,
}

fn job_queue(db: &Connection, now: Ms, from: i64) -> rusqlite::Result<JobQueue> {
    let mut queue = db.query_row(
        "SELECT count(*) FILTER (WHERE state = 'queued' AND run_at <= ?1),
                count(*) FILTER (WHERE state = 'queued' AND run_at > ?1),
                min(run_at) FILTER (WHERE state = 'queued' AND run_at <= ?1),
                count(*) FILTER (WHERE state = 'running'),
                count(*) FILTER (WHERE state = 'running' AND lease_until < ?1),
                count(*) FILTER (WHERE state = 'waiting'),
                count(*) FILTER (WHERE state = 'waiting' AND run_at > 0 AND run_at <= ?1),
                count(*) FILTER (WHERE state = 'failed' AND updated_at BETWEEN ?2 AND ?1),
                max(updated_at) FILTER (WHERE state = 'failed' AND updated_at BETWEEN ?2 AND ?1)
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
                latest_failed_at: r.get(8)?,
                by_error_code: Section::Unavailable,
            })
        },
    )?;
    // Older schemas may still have useful queue counts without error records.
    if let Ok(counts) = failure_codes(db, "jobs", "updated_at", now, from) {
        let counts = counts.into_iter().collect();
        queue.by_error_code = if queue.failed_last_24_hours > i64::from(FAILURE_SAMPLE) {
            Section::Partial(counts)
        } else {
            Section::Available(counts)
        };
    }
    Ok(queue)
}

#[derive(Debug, Serialize)]
struct McpHealth {
    configured: i64,
    disabled: i64,
    last_known_ready: i64,
    last_known_failed: i64,
    latest_failed_record_update_at: Option<Ms>,
    added: i64,
    unknown: i64,
}

fn mcp_health(db: &Connection, now: Ms, from: i64) -> rusqlite::Result<McpHealth> {
    // A sparse or older snapshot may have states but no update times.
    let latest_failed_record_update_at = db
        .query_row(
            "SELECT max(updated_at) FROM mcp_servers NOT INDEXED
         WHERE rowid >= ?1 AND enabled = 1 AND state = 'failed' AND updated_at BETWEEN 1 AND ?2",
            (from, now),
            |r| r.get(0),
        )
        .ok()
        .flatten();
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
                latest_failed_record_update_at,
            })
        },
    )
}

// A saved stage is historical evidence, not proof of current ownership. After
// restart an incomplete move may have released its hold on this computer.
#[derive(Debug, Serialize)]
struct MoveStage {
    stage: String,
    moves: i64,
    with_error: i64,
    latest_updated_at: Option<Ms>,
}

fn move_stages(db: &Connection, now: Ms, from: i64) -> rusqlite::Result<Vec<MoveStage>> {
    db.prepare(
        "SELECT CASE WHEN state COLLATE BINARY IN
            ('started','asleep_here','drained','packed','sent','checked','waking','woken','archived')
            THEN state ELSE 'unknown' END AS stage,
            count(*), count(*) FILTER (WHERE error IS NOT NULL), max(updated_at) FILTER (WHERE updated_at BETWEEN 1 AND ?2)
         FROM moves NOT INDEXED WHERE rowid >= ?1 GROUP BY 1 ORDER BY 1",
    )?
    .query_map((from, now), |r| {
        Ok(MoveStage {
            stage: r.get(0)?,
            moves: r.get(1)?,
            with_error: r.get(2)?,
            latest_updated_at: r.get(3)?,
        })
    })?
    .collect()
}

#[derive(Debug, Serialize)]
struct Holds {
    leaving: i64,
    arrived: i64,
    left: i64,
    other: i64,
}

fn holds(db: &Connection, from: i64) -> rusqlite::Result<Holds> {
    db.query_row(
        "SELECT count(*) FILTER (WHERE why = 'leaving'),
                count(*) FILTER (WHERE why = 'arrived'),
                count(*) FILTER (WHERE why = 'left'),
                count(*) FILTER (WHERE why NOT IN ('leaving','arrived','left'))
         FROM holds NOT INDEXED WHERE rowid >= ?1",
        [from],
        |r| Ok(Holds { leaving: r.get(0)?, arrived: r.get(1)?, left: r.get(2)?, other: r.get(3)? }),
    )
}
