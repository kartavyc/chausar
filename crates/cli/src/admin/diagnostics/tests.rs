use super::*;
use chausar_kernel::rusqlite::Connection;
use chausar_kernel::{DAY, HOUR, SECOND, new_id};
use serde_json::Value;
use std::collections::BTreeMap;

const PRIVATE: &str = "fixture-private-name-and-content";
const NOW: Ms = 3 * DAY;

struct Home(PathBuf);

impl Home {
    fn new() -> Self {
        let path = std::env::temp_dir().join(new_id("diagnostics-fixture"));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn database(&self) -> Connection {
        let db = Connection::open(self.0.join(backup::DB)).unwrap();
        db.execute_batch(
            "CREATE TABLE runs(id TEXT, state TEXT NOT NULL, ended_at INTEGER, updated_at INTEGER NOT NULL,
                error TEXT, title TEXT, report TEXT);
             CREATE TABLE jobs(id TEXT, state TEXT NOT NULL, run_at INTEGER NOT NULL, updated_at INTEGER NOT NULL,
                lease_until INTEGER, kind TEXT, payload TEXT, error TEXT);
             CREATE TABLE mcp_servers(id TEXT, state TEXT NOT NULL, enabled INTEGER NOT NULL,
                name TEXT, transport TEXT, last_error TEXT, updated_at INTEGER);
             CREATE TABLE moves(state TEXT, error TEXT, updated_at INTEGER);
             CREATE TABLE holds(why TEXT);",
        )
        .unwrap();
        db
    }

    fn snapshot(&self, now: Ms) -> Value {
        let (_, lock) = engine_lock(&self.0);
        serde_json::to_value(Runtime::collect(&self.0, now, lock.is_some())).unwrap()
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn archive_contains_only_safe_values_and_leaves_home_untouched() {
    let home = Home::new();
    let now = Clock::System.now();
    let db = home.database();
    db.execute(
        "INSERT INTO runs VALUES (?1, 'failed', ?2, ?2, ?3, ?1, ?1)",
        (PRIVATE, now - SECOND, json!({"code":"timeout", "message":PRIVATE, "detail":PRIVATE}).to_string()),
    )
    .unwrap();
    db.execute("INSERT INTO jobs VALUES (?1, 'queued', ?2, ?2, NULL, ?1, ?1, NULL)", (PRIVATE, now - SECOND))
        .unwrap();
    db.execute("INSERT INTO mcp_servers VALUES (?1, 'failed', 1, ?1, ?1, ?1, ?2)", (PRIVATE, now)).unwrap();
    drop(db);
    let before = fs::read(home.0.join(backup::DB)).unwrap();
    let logs = home.0.join("logs");
    fs::create_dir(&logs).unwrap();
    fs::write(logs.join("engine.log"), format!("2026-12-01T01:02:03Z  WARN {PRIVATE}\n")).unwrap();
    fs::write(logs.join(PRIVATE), PRIVATE).unwrap();
    for name in [daemon::INFO, "engine.addr", "key.json", "owner.token", backup::DAMAGED] {
        fs::write(home.0.join(name), PRIVATE).unwrap();
    }

    let dest = home.0.join("support.tar.gz");
    assert_eq!(diagnostics(&home.0, Some(dest.clone())).unwrap(), dest);
    let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(File::open(&dest).unwrap()));
    let entries: BTreeMap<_, Value> = tar
        .entries()
        .unwrap()
        .map(|entry| {
            let mut entry = entry.unwrap();
            let name = entry.path().unwrap().into_owned();
            let mut text = String::new();
            entry.read_to_string(&mut text).unwrap();
            assert!(!text.contains(PRIVATE));
            assert!(!text.contains(home.0.to_str().unwrap()));
            (name.to_str().unwrap().to_string(), serde_json::from_str(&text).unwrap())
        })
        .collect();
    assert_eq!(
        entries.keys().map(String::as_str).collect::<Vec<_>>(),
        ["about.json", "doctor.json", "logs/summary.json", "runtime.json", "status.json"],
    );
    assert_eq!(
        entries["status.json"],
        json!({"running":false,"damage_recorded":true, "engine_version":null, "engine_started_at":null, "damage_found_at":null})
    );
    let report = &entries["runtime.json"];
    assert_eq!(report["failed_runs"]["summary"]["by_error_code"], json!([{"code":"timeout","runs":1}]));
    assert_eq!(report["job_queue"]["summary"]["queued_due"], 1);
    assert_eq!(report["mcp_health"]["summary"]["last_known_failed"], 1);
    assert_eq!(report["mcp_health"]["summary"]["latest_failed_record_update_at"], now);
    assert_eq!(entries["logs/summary.json"]["warn"], 1);
    assert!(!home.0.join(daemon::LOCK).exists());
    assert!(!home.0.join("engine.key").exists());
    for name in [daemon::INFO, "engine.addr", "key.json", "owner.token", backup::DAMAGED] {
        assert_eq!(fs::read_to_string(home.0.join(name)).unwrap(), PRIVATE);
    }
    assert_eq!(fs::read(home.0.join(backup::DB)).unwrap(), before);
    let content = fs::read(&dest).unwrap();
    assert!(diagnostics(&home.0, Some(dest.clone())).is_err());
    assert_eq!(fs::read(&dest).unwrap(), content);
    #[cfg(unix)]
    assert!(super::super::private(&dest).unwrap());
}

#[test]
fn failed_runs_group_only_the_latest_failures_by_known_codes() {
    let home = Home::new();
    let db = home.database();
    db.execute(
        "WITH RECURSIVE sample(n) AS (VALUES(1) UNION ALL SELECT n + 1 FROM sample WHERE n < 4999)
         INSERT INTO runs(state, ended_at, updated_at, error)
         SELECT 'failed', ?1, ?1, '{\"code\":\"timeout\"}' FROM sample",
        [NOW],
    )
    .unwrap();
    for (state, ended, updated, error) in [
        ("failed", None, NOW - 1, json!({"code":PRIVATE}).to_string()),
        ("failed", Some(NOW - 2), NOW - 2, "{malformed".to_string()),
        ("failed", Some(NOW - DAY), NOW - DAY, json!({"code":"auth_required"}).to_string()),
        ("failed", Some(NOW - DAY - 1), NOW, json!({"code":"internal"}).to_string()),
        ("failed", Some(NOW + 1), NOW + 1, json!({"code":"internal"}).to_string()),
        ("stopped", Some(NOW), NOW, json!({"code":"cancelled"}).to_string()),
    ] {
        db.execute(
            "INSERT INTO runs(state, ended_at, updated_at, error) VALUES (?1, ?2, ?3, ?4)",
            (state, ended, updated, error),
        )
        .unwrap();
    }
    let report = home.snapshot(NOW);
    assert_eq!(
        report["failed_runs"],
        json!({
            "status":"partial", "summary":{"window_hours":24,"latest_failed_at":NOW,"failed":5002,"grouped":5000,
            "by_error_code":[{"code":"timeout","runs":4999},{"code":"unclassified","runs":1}]}
        })
    );
}

#[test]
fn oversized_and_malformed_errors_count_as_unclassified() {
    let home = Home::new();
    let db = home.database();
    for error in [json!({"code":"timeout", "detail":PRIVATE.repeat(4_000)}).to_string(), "{bad".into()] {
        db.execute("INSERT INTO runs(state, updated_at, error) VALUES ('failed', ?1, ?2)", (NOW, error))
            .unwrap();
    }
    assert_eq!(
        home.snapshot(NOW)["failed_runs"]["summary"]["by_error_code"],
        json!([{"code":"unclassified","runs":2}])
    );
}

#[test]
fn queue_and_mcp_counts_reflect_current_states_and_lease_boundaries() {
    let home = Home::new();
    let db = home.database();
    for (state, run_at, updated_at, lease_until) in [
        ("queued", NOW - HOUR, NOW, Some(NOW + SECOND)),
        ("queued", NOW, NOW, None),
        ("queued", NOW + 1, NOW, None),
        ("running", NOW, NOW, Some(NOW)),
        ("running", NOW, NOW, Some(NOW - 1)),
        ("waiting", 0, NOW, Some(NOW - DAY)),
        ("waiting", NOW - 1, NOW, None),
        ("waiting", NOW, NOW, None),
        ("waiting", NOW + 1, NOW, None),
        ("failed", NOW, NOW - DAY, None),
        ("failed", NOW, NOW - DAY - 1, None),
        ("done", NOW, NOW, None),
    ] {
        db.execute(
            "INSERT INTO jobs(state,run_at,updated_at,lease_until) VALUES (?1,?2,?3,?4)",
            (state, run_at, updated_at, lease_until),
        )
        .unwrap();
    }
    for (state, enabled) in
        [("added", 1), ("ready", 1), ("failed", 1), ("failed", 0), ("removed", 1), (PRIVATE, 1)]
    {
        db.execute("INSERT INTO mcp_servers(state,enabled) VALUES (?1,?2)", (state, enabled)).unwrap();
    }
    let report = home.snapshot(NOW);
    assert_eq!(
        report["job_queue"]["summary"],
        json!({
            "queued_due":2,"queued_scheduled":1,"oldest_due_seconds":3600,"running":2,"expired_leases":1,
            "waiting":4,"waiting_timers_due":2,"failed_last_24_hours":1,"latest_failed_at":NOW - DAY,
            "by_error_code":{"status":"available","summary":{"unclassified":1}}
        })
    );
    assert_eq!(
        report["mcp_health"]["summary"],
        json!({
            "configured":5,"disabled":1,"last_known_ready":1,"last_known_failed":1,"added":1,"unknown":1,"latest_failed_record_update_at":null
        })
    );
}

#[test]
fn scan_caps_are_reported_even_when_omitted_rows_would_change_zero_counts() {
    let home = Home::new();
    let db = home.database();
    db.execute_batch(
        "CREATE TEMP TABLE sample AS
         WITH RECURSIVE numbers(n) AS (VALUES(1) UNION ALL SELECT n + 1 FROM numbers WHERE n < 50000)
         SELECT n FROM numbers;",
    )
    .unwrap();
    db.execute(
        "INSERT INTO runs(state, updated_at) SELECT CASE n WHEN 1 THEN 'failed' ELSE 'done' END, ?1 FROM sample",
        [NOW],
    )
    .unwrap();
    db.execute(
        "INSERT INTO jobs(state, run_at, updated_at)
         SELECT CASE n WHEN 1 THEN 'waiting' ELSE 'done' END, ?1, ?1 FROM sample",
        [NOW],
    )
    .unwrap();
    db.execute(
        "INSERT INTO mcp_servers(state, enabled) SELECT CASE n WHEN 1 THEN 'failed' ELSE 'removed' END, 1 FROM sample",
        [],
    )
    .unwrap();
    db.execute_batch(
        "INSERT INTO moves SELECT CASE n WHEN 1 THEN 'sent' ELSE 'archived' END, NULL, 1 FROM sample;
         INSERT INTO holds SELECT CASE n WHEN 1 THEN 'leaving' ELSE 'left' END FROM sample;",
    )
    .unwrap();
    let exact = home.snapshot(NOW);

    db.execute_batch(
        "INSERT INTO runs(state, updated_at) VALUES ('done', 0);
         INSERT INTO jobs(state, run_at, updated_at) VALUES ('done', 0, 0);
         INSERT INTO mcp_servers(state, enabled) VALUES ('removed', 1);
         INSERT INTO moves VALUES ('archived', NULL, 1);
         INSERT INTO holds VALUES ('left');",
    )
    .unwrap();
    let partial = home.snapshot(NOW);
    assert_eq!(exact["workspace_moves"]["status"], "available");
    assert_eq!(exact["workspace_moves"]["summary"][1]["stage"], "sent");
    assert_eq!(partial["workspace_moves"]["status"], "partial");
    assert_eq!(partial["workspace_moves"]["summary"].as_array().unwrap().len(), 1);
    for (section, field) in [
        ("workspace_holds", "leaving"),
        ("failed_runs", "failed"),
        ("job_queue", "waiting"),
        ("mcp_health", "configured"),
    ] {
        assert_eq!(exact[section]["status"], "available");
        assert_eq!(exact[section]["summary"][field], 1);
        assert_eq!(partial[section]["status"], "partial");
        assert_eq!(partial[section]["summary"][field], 0);
    }
}

#[test]
fn missing_corrupt_and_older_homes_have_explicit_unavailable_sections() {
    let home = Home::new();
    assert_eq!(home.snapshot(NOW)["database"], "missing");
    let path = home.0.join(backup::DB);
    assert!(!path.exists());
    fs::write(&path, PRIVATE).unwrap();
    let broken = home.snapshot(NOW);
    assert_eq!(broken["database"], "unreadable");
    for section in ["failed_runs", "job_queue", "mcp_health", "workspace_moves", "workspace_holds"] {
        assert_eq!(broken[section], json!({"status":"unavailable"}));
    }
    assert!(!home.0.join(backup::DAMAGED).exists());
    fs::remove_file(path).unwrap();

    let db = home.database();
    db.execute_batch(
        "ALTER TABLE mcp_servers DROP COLUMN enabled; ALTER TABLE jobs DROP COLUMN error; DROP TABLE moves;",
    )
    .unwrap();
    let older = home.snapshot(NOW);
    assert_eq!(older["database"], "readable");
    assert_eq!(older["mcp_health"], json!({"status":"unavailable"}));
    assert_eq!(older["workspace_moves"]["status"], "unavailable");
    assert_eq!(older["workspace_holds"]["summary"]["arrived"], 0);
    assert_eq!(older["failed_runs"]["summary"]["failed"], 0);
    assert_eq!(older["job_queue"]["summary"]["by_error_code"]["status"], "unavailable");
    assert_eq!(older["job_queue"]["summary"]["queued_due"], 0);
    assert!(older["job_queue"]["summary"]["oldest_due_seconds"].is_null());
}

#[test]
fn log_summary_counts_only_complete_records_in_the_bounded_tail() {
    let home = Home::new();
    let logs = home.0.join("logs");
    fs::create_dir(&logs).unwrap();
    let log = format!(
        "2026-12-01T01:02:03Z ERROR {PRIVATE}\n{}\n2026-12-01T01:02:03Z WARN {PRIVATE}\n2026-12-01T01:02:03Z INFO {PRIVATE}",
        "x".repeat(LOG_TAIL_BYTES as usize),
    );
    fs::write(logs.join("engine.log.1"), log).unwrap();
    let summary = LogSummary::collect(&home.0);
    assert_eq!(summary.files_sampled, 1);
    assert_eq!(summary.truncated_files, 1);
    assert_eq!(summary.warn, 1);
    assert_eq!(summary.error, 0);
    assert_eq!(summary.info, 0);
}

#[test]
fn reads_active_wal_and_checkpointed_database_without_changing_data() {
    let home = Home::new();
    let daemon::Locked::Mine(held) = daemon::lock(&home.0).unwrap() else { panic!("fixture already locked") };
    let db = home.database();
    db.query_row("PRAGMA journal_mode=WAL", [], |r| r.get::<_, String>(0)).unwrap();
    db.execute("INSERT INTO mcp_servers(state,enabled) VALUES ('ready',1)", []).unwrap();
    assert_eq!(engine_lock(&home.0).0, Some(true));
    assert_eq!(home.snapshot(NOW)["mcp_health"]["summary"]["last_known_ready"], 1);
    let busy: i64 = db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| r.get(0)).unwrap();
    assert_eq!(busy, 0);
    drop(db);
    drop(held);
    for suffix in ["-wal", "-shm"] {
        match fs::remove_file(home.0.join(format!("{}{suffix}", backup::DB))) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => panic!("could not remove synthetic SQLite sidecar: {e}"),
        }
    }
    let files = || {
        let mut names: Vec<_> =
            fs::read_dir(&home.0).unwrap().map(|entry| entry.unwrap().file_name()).collect();
        names.sort();
        names
    };
    let before = files();
    let unlocked = Runtime::collect(&home.0, NOW, false);
    assert!(matches!(unlocked.database, runtime::Database::Unreadable));
    assert_eq!(files(), before);
    assert_eq!(engine_lock(&home.0).0, Some(false));
    assert_eq!(home.snapshot(NOW)["mcp_health"]["summary"]["last_known_ready"], 1);
    assert_eq!(files(), before);
}

#[test]
fn job_failures_use_only_recent_known_categories_and_moves_never_copy_text() {
    let home = Home::new();
    let db = home.database();
    db.execute(
        "WITH RECURSIVE sample(n) AS (VALUES(1) UNION ALL SELECT n+1 FROM sample WHERE n < 4999)
         INSERT INTO jobs(state,run_at,updated_at,error) SELECT 'failed',0,?1,?2 FROM sample",
        (NOW, json!({"code":"auth_required","message":PRIVATE}).to_string()),
    )
    .unwrap();
    for (at, code) in [(NOW - 1, PRIVATE), (NOW - 2, "internal"), (NOW + 1, "denied")] {
        db.execute(
            "INSERT INTO jobs(state,run_at,updated_at,error) VALUES ('failed',0,?1,?2)",
            (at, json!({"code":code}).to_string()),
        )
        .unwrap();
    }
    db.execute("INSERT INTO moves VALUES ('checked',?1,?2),(?1,NULL,?3)", (PRIVATE, NOW - 1, NOW + 1))
        .unwrap();
    db.execute("INSERT INTO holds VALUES (?1),('operator'),('leaving')", [PRIVATE]).unwrap();
    let snapshot = home.snapshot(NOW);
    assert!(!snapshot.to_string().contains(PRIVATE));
    let jobs = &snapshot["job_queue"]["summary"];
    assert_eq!(jobs["failed_last_24_hours"], 5001);
    assert_eq!(jobs["latest_failed_at"], NOW);
    assert_eq!(
        jobs["by_error_code"],
        json!({"status":"partial","summary":{"auth_required":4999,"unclassified":1}})
    );
    assert_eq!(
        snapshot["workspace_moves"]["summary"],
        json!([
            {"stage":"checked","moves":1,"with_error":1,"latest_updated_at":NOW-1},
            {"stage":"unknown","moves":1,"with_error":0,"latest_updated_at":null}
        ])
    );
    assert_eq!(snapshot["workspace_holds"]["summary"], json!({"leaving":1,"left":0,"arrived":0,"other":2}));
}

#[test]
fn metadata_and_error_times_are_bounded_and_allowlisted() {
    let home = Home::new();
    for version in ["0.1.0", "0.1.0+abc1234", "0.1.0+5c1325b5.1790000000"] {
        assert_eq!(build(version), Some(version));
    }
    for version in ["0.1.0+person@example.invalid", "0.1.0+private.txt", PRIVATE] {
        assert_eq!(build(version), None);
    }
    let file = home.0.join(daemon::INFO);
    let launch = json!({"version":"0.1.0","started_at":NOW, "url": PRIVATE});
    fs::write(&file, launch.to_string()).unwrap();
    assert_eq!(metadata::<Launch>(&home.0, daemon::INFO).unwrap().started_at, NOW);
    fs::write(file, format!("{launch}{}", " ".repeat(16 * 1024))).unwrap();
    assert!(metadata::<Launch>(&home.0, daemon::INFO).is_none());
    let logs = home.0.join("logs");
    fs::create_dir(&logs).unwrap();
    fs::write(
        logs.join("engine.log"),
        format!("2026-12-10T01:02:04.123456Z ERROR {PRIVATE}\n2026-12-10T{PRIVATE}Z ERROR private\n"),
    )
    .unwrap();
    fs::write(logs.join("engine.log.1"), "2026-12-09T01:02:04Z ERROR older\n").unwrap();
    let logs = LogSummary::collect(&home.0);
    assert_eq!(logs.error, 2);
    assert_eq!(logs.latest_error_utc.as_deref(), Some("2026-12-10T01:02:04Z"));
}
