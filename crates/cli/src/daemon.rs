//! The engine as a long-running process: one per home (a lock), an address and version file for
//! clients, clean shutdown on signals, and a disk watchdog.

use crate::engine::{EXIT_RUNNING, ServeArgs};
use anyhow::{Context, anyhow, bail};
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const LOCK: &str = "engine.lock";
pub const INFO: &str = "engine.json";

/// Written when the engine is listening, removed when it stops. Clients (the desktop app, the
/// CLI, `chausar status`) read it to find the engine; the lock says whether it is really alive.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EngineInfo {
    pub pid: u32,
    pub url: String,
    pub addr: String,
    pub version: String,
    pub started_at: i64,
    pub home: String,
    /// Listening beyond this computer.
    #[serde(default)]
    pub remote: bool,
    /// Whether this engine registered the OpenAI-compatible API. Older engines omit the field.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub openai_compat: Option<bool>,
    /// Whether this engine registered the local MCP client API.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mcp_client: Option<bool>,
}

/// Held for the life of the engine. Dropping it (or the process dying) releases the home.
pub struct HomeLock {
    _file: File,
    home: PathBuf,
}
impl HomeLock {
    fn clear_info(&self) {
        let _ = std::fs::remove_file(self.home.join(INFO));
        let _ = std::fs::remove_file(self.home.join("engine.addr"));
    }
}
impl Drop for HomeLock {
    fn drop(&mut self) {
        self.clear_info();
    }
}

pub enum Locked {
    Mine(HomeLock),
    /// Another engine holds it; its info if it wrote any.
    Theirs(Option<EngineInfo>),
}

pub fn lock(home: &Path) -> anyhow::Result<Locked> {
    std::fs::create_dir_all(home).with_context(|| format!("cannot create {}", home.display()))?;
    let f = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(home.join(LOCK))
        .context("cannot open the engine lock")?;
    match f.try_lock() {
        Ok(()) => {
            let lock = HomeLock { _file: f, home: home.to_path_buf() };
            // A process that died may have left settings from its own launch behind.
            lock.clear_info();
            Ok(Locked::Mine(lock))
        }
        Err(std::fs::TryLockError::WouldBlock) => Ok(Locked::Theirs(read_info(home))),
        Err(std::fs::TryLockError::Error(e)) => Err(e).context("cannot lock the engine home"),
    }
}

/// Whether an engine holds this home right now (without taking the lock for long).
pub fn running(home: &Path) -> Option<EngineInfo> {
    match lock(home) {
        Ok(Locked::Theirs(info)) => info.or_else(|| {
            Some(EngineInfo {
                pid: 0,
                url: String::new(),
                addr: String::new(),
                version: "unknown".into(),
                started_at: 0,
                home: home.display().to_string(),
                remote: false,
                openai_compat: None,
                mcp_client: None,
            })
        }),
        _ => None,
    }
}

pub fn read_info(home: &Path) -> Option<EngineInfo> {
    serde_json::from_slice(&std::fs::read(home.join(INFO)).ok()?).ok()
}
pub fn write_info(home: &Path, info: &EngineInfo) -> anyhow::Result<()> {
    write_atomic(&home.join(INFO), &serde_json::to_vec_pretty(info)?)?;
    // Older clients read this one.
    write_atomic(&home.join("engine.addr"), info.addr.as_bytes())
}
/// Write to a temporary sibling and rename, so a reader never sees half a file.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> anyhow::Result<()> {
    let tmp = path.with_extension(format!("tmp{}", std::process::id()));
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

/// Resolves on SIGTERM, SIGINT or SIGHUP (Unix), or Ctrl-C / Ctrl-Break (Windows).
pub async fn signal() -> &'static str {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let (Ok(mut term), Ok(mut int), Ok(mut hup)) =
            (signal(SignalKind::terminate()), signal(SignalKind::interrupt()), signal(SignalKind::hangup()))
        else {
            let _ = tokio::signal::ctrl_c().await;
            return "interrupt";
        };
        tokio::select! {
            _ = term.recv() => "terminate",
            _ = int.recv() => "interrupt",
            _ = hup.recv() => "hangup",
        }
    }
    #[cfg(windows)]
    {
        let mut brk = tokio::signal::windows::ctrl_break().ok();
        tokio::select! {
            _ = tokio::signal::ctrl_c() => "interrupt",
            _ = async { match brk.as_mut() { Some(b) => { b.recv().await; } None => std::future::pending().await } } => "break",
        }
    }
}

pub use chausar_server::resources::{LOW_DISK, free_space};

/// Every minute: warn (log and a live signal for screens) when the disk is nearly full, and make
/// a daily backup, keeping the last seven.
pub async fn watchdog(k: chausar_kernel::Kernel) {
    let stop = k.stopping();
    let mut warned = false;
    loop {
        tokio::select! {
            _ = stop.cancelled() => return,
            _ = tokio::time::sleep(Duration::from_secs(60)) => {}
        }
        let home = k.home().root().to_path_buf();
        if let Some(free) = free_space(&home) {
            if free < LOW_DISK && !warned {
                tracing::warn!(free, "disk nearly full");
                k.signal(None, "system", "disk_low", serde_json::json!({ "free_bytes": free }));
            }
            warned = free < LOW_DISK;
        }
        let due = crate::backup::latest(&home)
            .map(|b| chausar_kernel::Clock::System.now() - b.created_at > chausar_kernel::DAY)
            .unwrap_or(true);
        if due && !warned {
            match crate::backup::create(&home, Some(&k)) {
                Ok(b) => {
                    tracing::info!(path = %b.dir.display(), "daily backup made");
                    crate::backup::prune(&home, 7);
                }
                Err(e) => tracing::warn!(error = %e, "daily backup failed"),
            }
        }
    }
}

/// Start `chausar serve` for this home in the background and wait until it answers.
/// None means the child refused the data before it opened a listener.
/// Preserve that verdict through the start command for the native dialog.
pub async fn start_detached(home: &Path, args: &ServeArgs) -> anyhow::Result<Option<EngineInfo>> {
    args.check_reach()?;
    if let Some(info) = running(home) {
        return reuse_running(info, args).map(Some);
    }
    let logs = home.join("logs");
    std::fs::create_dir_all(&logs)?;
    let out = std::fs::OpenOptions::new().create(true).append(true).open(logs.join("engine.out"))?;
    let mut cmd = std::process::Command::new(std::env::current_exe()?);
    cmd.arg("--home").arg(home).arg("serve").args(args.to_args());
    cmd.stdin(std::process::Stdio::null()).stdout(out.try_clone()?).stderr(out);
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut cmd, 0x0000_0008 | 0x0000_0200);
    let mut child = cmd.spawn().context("could not start the engine")?;
    let started = std::time::Instant::now();
    while started.elapsed() < Duration::from_secs(30) {
        if let Some(status) = child.try_wait()? {
            if status.code() == Some(crate::engine::EXIT_DAMAGED) {
                return Ok(None);
            }
            if (args.openai_compat || args.mcp_client)
                && status.code() == Some(EXIT_RUNNING)
                && let Some(info) = running(home)
            {
                return reuse_running(info, args).map(Some);
            }
            let tail = crate::admin::tail(&logs.join("engine.out"), 15).unwrap_or_default();
            return Err(anyhow!("the engine stopped straight away ({status}).\n{tail}"));
        }
        if let Some(info) = read_info(home).filter(|i| i.pid == child.id())
            && crate::admin::health(&info.url).await.is_ok()
        {
            return Ok(Some(info));
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    Err(anyhow!("the engine did not answer within 30 seconds; see `chausar logs`"))
}

fn reuse_running(info: EngineInfo, args: &ServeArgs) -> anyhow::Result<EngineInfo> {
    for (requested, enabled, api, flag, env) in [
        (
            args.openai_compat,
            info.openai_compat,
            "OpenAI-compatible API",
            "--openai-compat",
            "CHAUSAR_OPENAI_COMPAT",
        ),
        (args.mcp_client, info.mcp_client, "MCP client API", "--mcp-client", "CHAUSAR_MCP_CLIENT"),
    ] {
        if !requested {
            continue;
        }
        let status = match enabled {
            Some(true)
                if !info.remote
                    && info.addr.parse::<std::net::SocketAddr>().is_ok_and(|a| a.ip().is_loopback()) =>
            {
                continue;
            }
            Some(true) => format!("The {api} requires a verified loopback address."),
            Some(false) => format!("The {api} is off."),
            None => format!("The running engine has not reported whether the {api} is enabled."),
        };
        bail!(
            "Chausar is already running for this home. {status}\n\
             For the same home, run `chausar stop` followed by `chausar start {flag}`, keeping any other start options.\n\
             If the desktop app or a service manages the engine, set `{env}=true` in its launch environment and restart it there."
        );
    }
    Ok(info)
}

/// Ask the engine to stop and wait for it to let go of the home.
pub async fn stop(home: &Path, wait: Duration) -> anyhow::Result<bool> {
    let Some(info) = running(home) else { return Ok(false) };
    let token = std::fs::read_to_string(home.join("owner.token")).unwrap_or_default();
    let asked = reqwest::Client::new()
        .post(format!("{}/api/shutdown", info.url))
        .bearer_auth(token.trim())
        .timeout(Duration::from_secs(5))
        .send()
        .await
        .map(|r| r.status().is_success())
        .unwrap_or(false);
    if !asked && info.pid != 0 {
        terminate(info.pid);
    }
    let start = std::time::Instant::now();
    while start.elapsed() < wait {
        if running(home).is_none() {
            return Ok(true);
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    Err(anyhow!("the engine (process {}) did not stop within {}s", info.pid, wait.as_secs()))
}

pub fn terminate(pid: u32) -> bool {
    let sys = sysinfo::System::new_with_specifics(
        sysinfo::RefreshKind::nothing().with_processes(sysinfo::ProcessRefreshKind::nothing()),
    );
    sys.process(sysinfo::Pid::from_u32(pid))
        .map(|p| p.kill_with(sysinfo::Signal::Term).unwrap_or_else(|| p.kill()))
        .unwrap_or(false)
}
