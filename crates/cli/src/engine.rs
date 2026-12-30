//! Engine commands: run it, and look after it from outside.

use crate::{admin, backup, daemon, service};
use anyhow::{Context, anyhow, bail};
use chausar_server::{App, Config, devices::DeviceGate, owner_token, serve};
use clap::Subcommand;
use serde_json::json;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

/// Exit codes other programs (the desktop app, service managers) can act on.
pub const EXIT_RUNNING: i32 = 3;
pub const EXIT_DAMAGED: i32 = 4;

#[derive(clap::Args, Clone, Debug)]
pub struct ServeArgs {
    #[arg(long, default_value = "127.0.0.1:4680", env = "CHAUSAR_ADDR")]
    pub addr: SocketAddr,
    /// Built UI to serve at `/`.
    #[arg(long, env = "CHAUSAR_UI")]
    pub ui: Option<PathBuf>,
    /// Development servers allowed to call across origins.
    #[arg(long, env = "CHAUSAR_ORIGINS", value_delimiter = ',')]
    pub origins: Vec<String>,
    /// Host names this engine answers to (besides IP addresses and localhost).
    #[arg(long = "host", env = "CHAUSAR_HOSTS", value_delimiter = ',')]
    pub hosts: Vec<String>,
    /// Listen on addresses other computers can reach. Use TLS or a tunnel with it.
    #[arg(long, env = "CHAUSAR_ALLOW_REMOTE")]
    pub allow_remote: bool,
    /// Enable the OpenAI-compatible bot API on a loopback address.
    #[arg(long, env = "CHAUSAR_OPENAI_COMPAT")]
    pub openai_compat: bool,
    /// Enable the local MCP client task API.
    #[arg(long, env = "CHAUSAR_MCP_CLIENT")]
    pub mcp_client: bool,
    /// PEM certificate chain, to serve HTTPS directly.
    #[arg(long, env = "CHAUSAR_TLS_CERT", requires = "tls_key")]
    pub tls_cert: Option<PathBuf>,
    #[arg(long, env = "CHAUSAR_TLS_KEY", requires = "tls_cert")]
    pub tls_key: Option<PathBuf>,
}
impl ServeArgs {
    pub(crate) fn check_reach(&self) -> anyhow::Result<()> {
        let cfg = Config {
            allow_remote: self.allow_remote,
            openai_compat: self.openai_compat,
            mcp_client: self.mcp_client,
            ..Config::local(self.addr)
        };
        chausar_server::check_reach(&cfg)
            .map_err(|e| anyhow!("{e} {}", e.recovery.clone().unwrap_or_default()))
    }

    pub(crate) fn to_args(&self) -> Vec<String> {
        let mut a = vec!["--addr".into(), self.addr.to_string()];
        if let Some(u) = &self.ui {
            a.extend(["--ui".into(), u.display().to_string()]);
        }
        for o in &self.origins {
            a.extend(["--origins".into(), o.clone()]);
        }
        for h in &self.hosts {
            a.extend(["--host".into(), h.clone()]);
        }
        if self.allow_remote {
            a.push("--allow-remote".into());
        }
        if self.openai_compat {
            a.push("--openai-compat".into());
        }
        if self.mcp_client {
            a.push("--mcp-client".into());
        }
        if let (Some(c), Some(k)) = (&self.tls_cert, &self.tls_key) {
            a.extend([
                "--tls-cert".into(),
                c.display().to_string(),
                "--tls-key".into(),
                k.display().to_string(),
            ]);
        }
        a
    }
}

#[derive(Subcommand)]
pub enum EngineCmd {
    /// Run the engine in this terminal (service managers and the desktop app use this).
    Serve(ServeArgs),
    /// Start the engine in the background and wait until it answers.
    Start(ServeArgs),
    /// Stop the engine; work in progress is picked up again at the next start.
    Stop {
        #[arg(long, default_value_t = 30)]
        wait: u64,
    },
    /// Is the engine running, where, which version, and is anything wrong.
    Status {
        #[arg(long)]
        json: bool,
    },
    /// Show the engine's log (secrets are removed before anything is written).
    Logs {
        #[arg(short = 'n', long, default_value_t = 100)]
        lines: usize,
        #[arg(short, long)]
        follow: bool,
    },
    /// Check this installation and say how to fix what is wrong.
    Doctor {
        #[arg(long)]
        json: bool,
    },
    /// Manage redacted administrative audit delivery from this engine.
    AuditForwarding {
        #[command(subcommand)]
        cmd: AuditForwardingCmd,
    },
    /// Back up the database and the files people keep in Chausar now (safe while the engine
    /// runs). Not in it: the engine key, sign-ins, and downloaded tools. See docs/operations.md.
    Backup,
    /// List backups, newest first.
    Backups,
    /// Offline desktop inspection. Only a fixed exit code leaves the check.
    #[command(hide = true)]
    DatabaseCheck,
    /// Local recovery only. Return one checked copy, never paths or diagnostic text.
    #[command(hide = true)]
    DatabaseReview {
        #[arg(long)]
        before: Option<i64>,
        #[arg(long, conflicts_with = "before")]
        fresh: bool,
    },
    #[command(hide = true)]
    DatabaseReplace {
        #[arg(long)]
        review: String,
        #[arg(long, required_unless_present = "fresh", conflicts_with = "fresh")]
        backup: Option<i64>,
        #[arg(long)]
        fresh: bool,
    },
    /// Replace the data and files with a backup, after checking it. What was there is kept aside
    /// in <home>/replaced/. A backup made before files were included leaves the files as they are.
    Restore {
        /// Backup folder (from `chausar backups`).
        dir: Option<PathBuf>,
        #[arg(long, conflicts_with = "dir")]
        latest: bool,
        #[arg(long, hide = true, requires = "latest")]
        if_damaged: bool,
    },
    /// Check the stored bytes of file versions and library media on this computer, and bring
    /// missing ones back from a verified backup without rolling anything else back.
    Objects {
        #[command(subcommand)]
        cmd: backup::objects::Cmd,
    },
    /// When the data file is damaged and there is no usable backup: keep it aside, start empty.
    Recover {
        #[arg(long, required = true)]
        fresh: bool,
        #[arg(long, hide = true)]
        if_damaged: bool,
    },
    /// Save an offline support bundle with local checks and summary counts.
    Diagnostics {
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Start the engine at login (launchd, systemd, Task Scheduler). Nothing is installed unless asked.
    Service {
        #[command(subcommand)]
        cmd: ServiceCmd,
    },
    /// Make a one-time code (and QR code) to connect a phone, browser or another engine.
    Pair {
        #[arg(long, default_value = "member")]
        role: String,
        #[arg(long)]
        name: Option<String>,
        #[arg(long, default_value_t = 5)]
        minutes: i64,
    },
    /// Follow the engine's events, reconnecting and resuming after drops without missing any.
    Events {
        #[arg(long, env = "CHAUSAR_URL")]
        url: Option<String>,
        #[arg(long, env = "CHAUSAR_TOKEN", hide_env_values = true)]
        token: Option<String>,
        /// Start after this sequence number (0 for everything).
        #[arg(long)]
        from: Option<i64>,
        /// Stop after this many events.
        #[arg(long)]
        count: Option<usize>,
        /// Only this topic.
        #[arg(long)]
        topic: Option<String>,
    },
    /// Set up Chausar on your own Linux server over ssh.
    Deploy(crate::deploy::DeployArgs),
}
#[derive(Subcommand)]
pub enum ServiceCmd {
    /// Write the definition (and turn it on with --enable).
    Install {
        #[command(flatten)]
        args: service::Args,
        #[arg(long)]
        enable: bool,
    },
    /// Turn it off and remove the definition.
    Uninstall {
        #[arg(long)]
        system: bool,
    },
    /// Show what would be written, change nothing.
    Print {
        #[command(flatten)]
        args: service::Args,
    },
}

#[derive(Subcommand)]
pub enum AuditForwardingCmd {
    /// Start sending new administrative audit events to one endpoint.
    Enable { destination: String },
    /// Stop delivery and clear the destination and cursor.
    Disable,
    /// Show whether forwarding is enabled and where delivery stands.
    Status,
}

fn url_of(home: &Path) -> anyhow::Result<String> {
    admin::engine_url(home, None)
}

pub async fn run(home: PathBuf, cmd: EngineCmd) -> anyhow::Result<i32> {
    match cmd {
        EngineCmd::Serve(a) => return serve_engine(home, a).await,
        EngineCmd::Start(a) => {
            // A crash can leave the original in replaced/ with no database at
            // the normal path. Do not reject it (or initialize a new home)
            // before the same locked recovery used by serve has run.
            if backup::restore_pending(&home) {
                let daemon::Locked::Mine(_lock) = daemon::lock(&home)? else {
                    return Ok(EXIT_RUNNING);
                };
                if !resume_restore(&home) {
                    return Ok(EXIT_DAMAGED);
                }
            }
            if let Err(d) = backup::check_database(&home) {
                eprintln!("{}", backup::explain(&home, &d));
                return Ok(EXIT_DAMAGED);
            }
            let Some(info) = daemon::start_detached(&home, &a).await? else {
                return Ok(EXIT_DAMAGED);
            };
            println!("Chausar is running at {} (process {}, version {}).", info.url, info.pid, info.version);
            if a.openai_compat {
                println!("The OpenAI-compatible API is enabled.");
            }
            if a.mcp_client {
                println!("The MCP client API is enabled.");
            }
        }
        EngineCmd::Stop { wait } => match daemon::stop(&home, Duration::from_secs(wait)).await? {
            true => println!("Chausar has stopped."),
            false => println!("Chausar was not running."),
        },
        EngineCmd::Status { json } => {
            let s = admin::status(&home).await;
            if json {
                println!("{}", serde_json::to_string_pretty(&s)?);
            } else {
                match &s.engine {
                    Some(e) => println!("Running at {} (process {}, version {}).", e.url, e.pid, e.version),
                    None => println!("Not running. Home: {}", s.home),
                }
                if let Some(h) = &s.health {
                    println!("{}", serde_json::to_string_pretty(h)?);
                }
                if s.damaged.is_some() {
                    println!("The data file is damaged: run `chausar doctor` for what to do.");
                }
                if let Some(b) = &s.latest_backup {
                    println!("Latest backup: {}", b.dir.display());
                }
            }
            return Ok(if s.running { 0 } else { 1 });
        }
        EngineCmd::Logs { lines, follow } => admin::logs(&home, lines, follow).await?,
        EngineCmd::AuditForwarding { cmd } => {
            let (op, input) = match cmd {
                AuditForwardingCmd::Enable { destination } => {
                    ("audit.forwarding_enable", json!({ "destination": destination }))
                }
                AuditForwardingCmd::Disable => ("audit.forwarding_disable", json!({})),
                AuditForwardingCmd::Status => ("audit.forwarding_status", json!({})),
            };
            let url = url_of(&home)?;
            let reply = admin::call(&home, &url, op, input).await?;
            println!("{}", serde_json::to_string_pretty(&reply)?);
        }
        EngineCmd::Doctor { json } => {
            let checks = admin::doctor(&home).await;
            if json {
                println!("{}", serde_json::to_string_pretty(&checks)?);
            } else {
                for c in &checks {
                    let mark = match c.level {
                        admin::Level::Ok => "ok  ",
                        admin::Level::Warn => "warn",
                        admin::Level::Fail => "FAIL",
                    };
                    println!("{mark}  {:<11} {}", c.name, c.found);
                    if let Some(f) = &c.fix {
                        println!("      {:<11} {f}", "");
                    }
                }
            }
            return Ok(if checks.iter().any(|c| c.level == admin::Level::Fail) { 1 } else { 0 });
        }
        EngineCmd::Backup => {
            let b = backup::create(&home, None)?;
            let files = backup::list(&home)
                .into_iter()
                .find(|(x, _)| x.dir == b.dir)
                .and_then(|(_, m)| m.files.map(|f| f.count))
                .unwrap_or(0);
            println!("Backed up to {} ({} KB, the data and {files} files).", b.dir.display(), b.bytes / 1024);
        }
        EngineCmd::Backups => {
            for (b, m) in backup::list(&home) {
                let files = match &m.files {
                    Some(f) => format!("{} files", f.count),
                    None => "database only".into(),
                };
                println!("{}  {} KB  {files}  version {}", b.dir.display(), b.bytes / 1024, m.engine_version);
            }
        }
        EngineCmd::DatabaseReview { before, fresh } => {
            return Ok(backup::review::preview(&home, before, fresh));
        }
        EngineCmd::DatabaseReplace { review, backup, fresh } => {
            return Ok(backup::review::replace(&home, &review, backup, fresh));
        }
        EngineCmd::DatabaseCheck => return Ok(backup::inspection::check(&home) as i32),
        EngineCmd::Restore { if_damaged: true, .. } => {
            return Ok(backup::inspection::recover(&home, backup::inspection::Action::Restore));
        }
        EngineCmd::Restore { dir, latest, .. } => {
            let dir = match (dir, latest) {
                (Some(d), _) => d,
                (None, true) => backup::latest(&home).context("there are no backups in this home")?.dir,
                (None, false) => bail!("name a backup folder, or use --latest"),
            };
            if backup::verify(&dir).is_ok_and(|m| m.files.is_none()) {
                println!(
                    "This backup was made before files were part of backups: it brings back the data only, and the files stay as they are now."
                );
            }
            let kept = backup::restore(&home, &dir)?;
            println!("Restored {}.\nThe data it replaced is kept in {}.", dir.display(), kept.display());
        }
        EngineCmd::Objects { cmd } => return backup::objects::run(&home, cmd),
        EngineCmd::Recover { if_damaged: true, .. } => {
            return Ok(backup::inspection::recover(&home, backup::inspection::Action::Fresh));
        }
        EngineCmd::Recover { .. } => {
            let daemon::Locked::Mine(_lock) = daemon::lock(&home)? else {
                bail!("the engine is running; stop it first");
            };
            let kept = backup::set_aside(&home, "damaged")?;
            let _ = std::fs::remove_file(home.join(backup::DAMAGED));
            println!("The damaged data is kept in {}. Chausar will start with empty data.", kept.display());
        }
        EngineCmd::Diagnostics { out } => {
            let p = admin::diagnostics(&home, out)?;
            println!("Diagnostics saved to {}.", p.display());
        }
        EngineCmd::Service { cmd } => {
            let exe = std::env::current_exe()?;
            match cmd {
                ServiceCmd::Print { args } => {
                    let p = service::plan(&exe, &home, &args)?;
                    println!("# {}\n{}", p.path.display(), p.contents);
                    for c in &p.enable {
                        println!("# then: {}", c.join(" "));
                    }
                }
                ServiceCmd::Install { args, enable } => {
                    let p = service::plan(&exe, &home, &args)?;
                    if let Some(d) = p.path.parent() {
                        std::fs::create_dir_all(d)?;
                    }
                    if cfg!(windows) {
                        // Task Scheduler reads UTF-16 with a byte order mark.
                        let mut b = vec![0xFF, 0xFE];
                        b.extend(p.contents.encode_utf16().flat_map(u16::to_le_bytes));
                        std::fs::write(&p.path, b)?;
                    } else {
                        std::fs::write(&p.path, &p.contents)?;
                    }
                    println!("Wrote {}.", p.path.display());
                    if enable {
                        service::run(&p.enable)?;
                        println!("Chausar will now start at login.");
                    } else {
                        for c in &p.enable {
                            println!("To turn it on: {}", c.join(" "));
                        }
                    }
                }
                ServiceCmd::Uninstall { system } => {
                    let p = service::plan(&exe, &home, &service::Args { system, ..Default::default() })?;
                    let _ = service::run(&p.disable);
                    if p.path.exists() {
                        std::fs::remove_file(&p.path)?;
                    }
                    println!("Chausar no longer starts at login.");
                }
            }
        }
        EngineCmd::Pair { role, name, minutes } => {
            let url = url_of(&home)?;
            let p = admin::call(
                &home,
                &url,
                "devices.pair_start",
                json!({ "role": role, "name": name, "minutes": minutes }),
            )
            .await?;
            println!("Code: {}", p["code"].as_str().unwrap_or(""));
            println!("Works once, within {minutes} minutes.");
            if let Some(u) = p["url"].as_str() {
                println!("Or open: {u}");
            }
        }
        EngineCmd::Events { url, token, from, count, topic } => {
            let url = admin::engine_url(&home, url.as_deref())?;
            let token = match token {
                Some(t) => t,
                None => std::fs::read_to_string(home.join("owner.token"))
                    .context("no token: pass --token")?
                    .trim()
                    .to_string(),
            };
            crate::follow::follow(&url, &token, from, count, topic.as_deref()).await?;
        }
        EngineCmd::Deploy(a) => return crate::deploy::run(a).await,
    }
    Ok(0)
}

fn resume_restore(home: &Path) -> bool {
    if crate::restore::on_start(home).is_err()
        || !matches!(backup::inspection::size(&home.join(backup::RESTORING)), Ok(None))
    {
        eprintln!("Chausar could not finish an interrupted restore. Keep the data folder and try again.");
        return false;
    }
    true
}

async fn serve_engine(home: PathBuf, a: ServeArgs) -> anyhow::Result<i32> {
    a.check_reach()?;
    let lock = match daemon::lock(&home)? {
        daemon::Locked::Mine(l) => l,
        daemon::Locked::Theirs(info) => {
            match info {
                Some(i) => {
                    eprintln!("Chausar is already running for this home at {} (process {}).", i.url, i.pid)
                }
                None => eprintln!("Another Chausar engine is using {}.", home.display()),
            }
            return Ok(EXIT_RUNNING);
        }
    };
    crate::logging::init(Some(&home.join("logs")))?;
    // A restore stopped part way is finished or undone, and one asked for is carried out, before
    // anything opens the database.
    if !resume_restore(&home) {
        return Ok(EXIT_DAMAGED);
    }
    if let Err(d) = backup::check_database(&home) {
        let text = backup::explain(&home, &d);
        tracing::error!(problem = %d.problem, "data file damaged; not starting");
        eprintln!("{text}");
        return Ok(EXIT_DAMAGED);
    }
    // A folder without the app in it would answer every page with "not found"; the built-in page is better.
    let ui = a.ui.filter(|u| {
        let there = u.join("index.html").is_file();
        if !there {
            tracing::warn!(ui = %u.display(), "no app in this folder; serving the built-in page instead");
        }
        there
    });
    let cfg = Config {
        addr: a.addr,
        ui,
        origins: a.origins,
        hosts: a.hosts,
        allow_remote: a.allow_remote,
        openai_compat: a.openai_compat,
        mcp_client: a.mcp_client,
        tls: a.tls_cert.zip(a.tls_key),
    };
    let k = crate::open(home.clone())?;
    k.start().await.map_err(|e| anyhow!("{e} {}", e.detail.clone().unwrap_or_default()))?;
    let token = owner_token(&k)?;
    let stop = k.clone();
    tokio::spawn(async move {
        let why = daemon::signal().await;
        tracing::info!(signal = why, "stopping");
        stop.shutdown().await;
        // A second signal means now.
        daemon::signal().await;
        std::process::exit(130);
    });
    tokio::spawn(daemon::watchdog(k.clone()));
    let app = App { k: k.clone(), gate: Arc::new(DeviceGate { owner: token }) };
    let (remote, tls) = (cfg.allow_remote && !cfg.addr.ip().is_loopback(), cfg.tls.is_some());
    let (openai_compat, mcp_client) = (cfg.openai_compat, cfg.mcp_client);
    // A desktop on an automatically selected port reconnects to this exact origin after restore.
    let mut bound = None;
    let served = serve(app, crate::assembly::routes(), cfg, |addr| {
        bound = Some(addr);
        let scheme = if tls { "https" } else { "http" };
        let host = if addr.ip().is_unspecified() {
            SocketAddr::new([127, 0, 0, 1].into(), addr.port())
        } else {
            addr
        };
        let info = daemon::EngineInfo {
            pid: std::process::id(),
            url: format!("{scheme}://{host}"),
            addr: addr.to_string(),
            version: crate::VERSION.into(),
            started_at: chausar_kernel::Clock::System.now(),
            home: home.display().to_string(),
            remote,
            openai_compat: Some(openai_compat),
            mcp_client: Some(mcp_client),
        };
        if let Err(e) = daemon::write_info(&home, &info) {
            tracing::warn!(error = %e, "could not write engine.json");
        }
        tracing::info!(url = %info.url, version = %info.version, pid = info.pid, "Chausar engine ready");
    })
    .await;
    // Let jobs hand back their leases before the lock (and engine.json) go away.
    k.shutdown().await;
    // Whoever gets the lock next may put another data file in place of this one, so nothing of this
    // process may touch it any more. If something still does, the lock is kept until the process ends.
    let free = k.db().close(std::time::Duration::from_secs(5));
    drop(k);
    if free {
        drop(lock);
    } else {
        tracing::warn!("the data file is still in use at stop; its lock is kept to the end");
        std::mem::forget(lock);
    }
    served.map_err(|e| anyhow!("{e} {}", e.recovery.clone().unwrap_or_default()))?;
    if crate::restore::requested(&home) {
        tracing::info!("starting again to bring back a backup");
        return crate::restore::start_again(bound.filter(|_| a.addr.port() == 0));
    }
    tracing::info!("stopped");
    Ok(0)
}
