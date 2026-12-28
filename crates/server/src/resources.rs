//! What the machine running this engine has left (CPU, memory, disk), and a soak job: steady,
//! durable, harmless background work used to check that an engine keeps working on its own and
//! that clients miss nothing across reconnects (`scripts/remote-proof.sh`, the performance run).

use chausar_kernel::rusqlite::{OptionalExtension, params};
use chausar_kernel::{Ctx, Error, JobCtx, JobHandler, NewEvent, NewJob, Op, Outcome, Result, Setup};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

mod daily;
pub use daily::ResourceDay;

#[derive(Deserialize, JsonSchema)]
struct ResourceQuery {
    /// Include seven days of sampled machine usage for the owner.
    #[serde(default)]
    include_daily: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Resources {
    pub version: String,
    pub os: String,
    pub arch: String,
    pub cpus: usize,
    /// Whole machine, percent of all cores.
    pub cpu_percent: f32,
    /// This engine process, percent of one core.
    pub engine_cpu_percent: f32,
    pub memory_total: u64,
    pub memory_used: u64,
    pub engine_memory: u64,
    pub disk_total: u64,
    pub disk_free: u64,
    pub data_bytes: u64,
    pub uptime_secs: u64,
    pub pid: u32,
    /// Present only for an explicit owner request when local history is available.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub daily: Option<Vec<ResourceDay>>,
}

static SYS: LazyLock<Mutex<(sysinfo::System, Option<Instant>)>> =
    LazyLock::new(|| Mutex::new((sysinfo::System::new(), None)));
static STARTED: LazyLock<Instant> = LazyLock::new(Instant::now);

/// Capacity and bytes available to this process on the volume containing the path.
/// Query the destination directly. On macOS, enumerating volumes can cause Core
/// Foundation to index the executable's whole directory before an upload starts.
#[cfg(unix)]
fn disk_space(path: &std::path::Path) -> Option<(u64, u64)> {
    let fs = rustix::fs::statvfs(path).ok()?;
    let unit = if fs.f_frsize == 0 { fs.f_bsize } else { fs.f_frsize };
    (unit > 0).then(|| (fs.f_blocks.saturating_mul(unit), fs.f_bavail.saturating_mul(unit)))
}

#[cfg(not(unix))]
fn disk_space(path: &std::path::Path) -> Option<(u64, u64)> {
    let path = std::fs::canonicalize(path).ok()?;
    let disks = sysinfo::Disks::new_with_refreshed_list();
    disks
        .list()
        .iter()
        .filter(|d| path.starts_with(d.mount_point()))
        .max_by_key(|d| d.mount_point().as_os_str().len())
        .map(|d| (d.total_space(), d.available_space()))
}

/// Below this much free space Chausar warns, and starts nothing that takes up more.
pub const LOW_DISK: u64 = 200 * 1024 * 1024;

/// Free bytes on the disk that holds the workspace or backup.
pub fn free_space(path: &std::path::Path) -> Option<u64> {
    disk_space(path).map(|(_, free)| free)
}

pub fn measure(home: &std::path::Path) -> Resources {
    sample(home, false).0
}

fn sample(home: &std::path::Path, warm_cpu: bool) -> (Resources, bool) {
    let _ = *STARTED;
    let pid = sysinfo::Pid::from_u32(std::process::id());
    let mut system = SYS.lock().unwrap_or_else(|p| p.into_inner());
    let (sys, previous) = &mut *system;
    // CPU is a difference between measurements. Don't count a cold start,
    // a repeated reading or an interval spanning hours as today's CPU load.
    let interval = sysinfo::MINIMUM_CPU_UPDATE_INTERVAL;
    let elapsed = previous.map(|at| at.elapsed());
    let mut ready = elapsed.is_some_and(|d| d >= interval && d <= Duration::from_secs(60));
    if elapsed.is_none_or(|d| d >= interval) {
        sys.refresh_cpu_usage();
        *previous = Some(Instant::now());
    }
    if warm_cpu && !ready {
        std::thread::sleep(interval.saturating_sub(previous.map_or(Duration::ZERO, |at| at.elapsed())));
        sys.refresh_cpu_usage();
        *previous = Some(Instant::now());
        ready = true;
    }
    sys.refresh_memory();
    sys.refresh_processes(sysinfo::ProcessesToUpdate::Some(&[pid]), true);
    let me = sys.process(pid);
    let (disk_total, disk_free) = disk_space(home).unwrap_or_default();
    let data_bytes = ["chausar.sqlite", "chausar.sqlite-wal"]
        .iter()
        .filter_map(|f| std::fs::metadata(home.join(f)).ok())
        .map(|m| m.len())
        .sum();
    (
        Resources {
            version: chausar_kernel::VERSION.into(),
            os: std::env::consts::OS.into(),
            arch: std::env::consts::ARCH.into(),
            cpus: sys.cpus().len(),
            cpu_percent: sys.global_cpu_usage(),
            engine_cpu_percent: me.map_or(0.0, |p| p.cpu_usage()),
            memory_total: sys.total_memory(),
            memory_used: sys.used_memory(),
            engine_memory: me.map_or(0, |p| p.memory()),
            disk_total,
            disk_free,
            data_bytes,
            uptime_secs: STARTED.elapsed().as_secs(),
            pid: std::process::id(),
            daily: None,
        },
        ready,
    )
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
pub struct SoakStart {
    /// How many steps, 1 to 100000.
    pub steps: u32,
    /// Pause between steps in milliseconds (0 to 3600000).
    #[serde(default)]
    pub every_ms: u64,
    /// A label to find it by.
    #[serde(default)]
    pub label: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SoakStarted {
    pub job_id: String,
}
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
pub struct SoakQuery {
    pub job_id: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SoakState {
    pub job_id: String,
    pub done: u32,
    pub steps: u32,
    pub state: String,
}

#[derive(Deserialize)]
struct Payload {
    steps: u32,
    every_ms: u64,
}
struct Soak;
#[async_trait::async_trait]
impl JobHandler for Soak {
    async fn run(&self, job: JobCtx) -> Result<Outcome> {
        let p: Payload = job.payload()?;
        let id = job.job.id.clone();
        // One step per run, committed with its event, so a crash or restart repeats nothing and
        // loses nothing.
        let done = job.write(|tx| {
            let done: u32 = tx
                .query_row("SELECT done FROM soak_runs WHERE job_id=?", [&id], |r| r.get(0))
                .optional()?
                .unwrap_or(0);
            if done >= p.steps {
                return Ok(done);
            }
            let n = done + 1;
            tx.execute(
                "INSERT INTO soak_runs(job_id,done,updated_at) VALUES(?,?,?) ON CONFLICT(job_id) DO UPDATE SET done=?2, updated_at=?3",
                params![id, n, tx.now],
            )?;
            tx.emit(NewEvent {
                workspace_id: job.job.workspace_id.clone(),
                topic: "soak".into(),
                kind: "step".into(),
                entity_id: id.clone(),
                data: json!({ "n": n, "of": p.steps }),
            })?;
            Ok(n)
        })?;
        if done >= p.steps {
            return Ok(Outcome::Done(json!({ "steps": done })));
        }
        Ok(Outcome::Again { at: job.k.now() + p.every_ms as i64 })
    }
}

pub fn register(s: &mut Setup) {
    s.job("diagnostics.soak", Soak);
    let o = &mut s.ops;
    o.add(
        Op::read("system.resources", "Machine resources").describe(
            "CPU, memory and disk of the machine running this engine, and what the engine itself uses.",
        ),
        |c: Ctx, query: ResourceQuery| async move {
            tokio::task::spawn_blocking(move || daily::report(&c, query.include_daily, sample)).await?
        },
    );
    o.add(
        Op::write("diagnostics.soak", "Run test work")
            .describe("Start harmless background work that records a numbered step at a steady pace, to check an engine keeps working and clients miss nothing.")
            .ui_only(),
        |c: Ctx, i: SoakStart| async move {
            if i.steps == 0 || i.steps > 100_000 || i.every_ms > 3_600_000 {
                return Err(Error::invalid("Choose 1 to 100000 steps and at most an hour between them."));
            }
            let ws = c.workspace_opt();
            let job_id = c.write(|tx| {
                tx.enqueue(NewJob {
                    workspace_id: ws.clone(),
                    kind: "diagnostics.soak".into(),
                    payload: json!({ "steps": i.steps, "every_ms": i.every_ms, "label": i.label }),
                    priority: 0,
                    run_at: None,
                    max_attempts: 5,
                    dedupe: None,
                    lane: None,
                })
            })?;
            Ok(SoakStarted { job_id })
        },
    );
    o.add(
        Op::read("diagnostics.soak_state", "Test work progress").ui_only(),
        |c: Ctx, i: SoakQuery| async move {
            c.read(|db| {
                let (state, payload): (String, String) =
                    db.query_row("SELECT state, payload FROM jobs WHERE id=?", [&i.job_id], |r| {
                        Ok((r.get(0)?, r.get(1)?))
                    })?;
                let steps = serde_json::from_str::<serde_json::Value>(&payload)?["steps"]
                    .as_u64()
                    .unwrap_or(0) as u32;
                let done: u32 = db
                    .query_row("SELECT done FROM soak_runs WHERE job_id=?", [&i.job_id], |r| r.get(0))
                    .optional()?
                    .unwrap_or(0);
                Ok(SoakState { job_id: i.job_id.clone(), done, steps, state })
            })
        },
    );
}

#[cfg(all(test, unix))]
mod tests {
    use super::{disk_space, free_space};

    #[test]
    fn capacity_follows_the_destination_including_symlinks() {
        let home = tempfile::tempdir().unwrap();
        let (total, available) = disk_space(home.path()).unwrap();
        assert!(total > 0 && available <= total);
        let file = home.path().join("data");
        let link = home.path().join("linked");
        std::os::unix::fs::symlink(&file, &link).unwrap();
        assert_eq!(free_space(&link), None);
        std::fs::write(&file, b"sample").unwrap();
        assert_eq!(disk_space(&link).unwrap().0, total);
        assert!(free_space(&link).unwrap() <= total);
    }
}
