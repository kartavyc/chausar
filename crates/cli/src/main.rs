use anyhow::{Context, anyhow};
use chausar_kernel::{Clock, Home, Kernel, Options};
use clap::{Parser, Subcommand};
use std::path::PathBuf;
use std::sync::Arc;

mod admin;
mod ask;
mod assembly;
mod backup;
mod daemon;
mod deploy;
mod engine;
mod follow;
mod logging;
mod restore;
mod sealer;
mod service;

/// This build. An app made by `scripts/desktop.sh` adds the commit (`0.1.0+a2a72e6`): the desktop app
/// replaces a running engine that is not its own, so two builds must never call themselves the same.
pub const VERSION: &str = chausar_kernel::VERSION;

#[derive(Parser)]
#[command(name = "chausar", version = VERSION, about = "Chausar's engine and command line.")]
struct Cli {
    /// Where Chausar keeps its data.
    #[arg(long, env = "CHAUSAR_HOME", global = true)]
    home: Option<PathBuf>,
    #[command(subcommand)]
    cmd: Cmd,
}
#[derive(Subcommand)]
enum Cmd {
    #[command(flatten)]
    Engine(engine::EngineCmd),
    #[command(flatten)]
    Question(ask::Command),
    /// Call an operation on the running engine, for example: chausar call workspaces.list
    Call {
        op: String,
        /// JSON input, or - to read JSON from stdin.
        #[arg(default_value = "{}")]
        input: String,
        #[arg(long)]
        workspace: Option<String>,
        /// Engine address. Default: the engine running for --home (from its engine.json).
        #[arg(long, env = "CHAUSAR_URL")]
        url: Option<String>,
    },
    /// Chausar's tools over standard streams, for the AI programs the engine works with. The engine
    /// has them started; there is nothing to run by hand.
    #[command(hide = true)]
    Mcp,
    /// Write the TypeScript contracts.
    Contracts { out: PathBuf },
    /// Write one diagram per state machine, plus an inventory.
    Machines { dir: PathBuf },
    /// Work with playbooks, for example: chausar playbook check playbooks/receivables-desk
    Playbook {
        #[command(subcommand)]
        cmd: PlaybookCmd,
    },
}
#[derive(Subcommand)]
enum PlaybookCmd {
    /// Validate a playbook folder against an engine with every module, and run its scenarios.
    Check {
        dir: PathBuf,
        /// Print the full report as JSON.
        #[arg(long)]
        json: bool,
        /// Also fail when some checks could not run because a module is missing.
        #[arg(long)]
        strict: bool,
    },
}

fn home(arg: Option<PathBuf>) -> anyhow::Result<PathBuf> {
    if let Some(h) = arg {
        return Ok(h);
    }
    let user = std::env::home_dir().context("no home folder")?;
    Ok(if cfg!(target_os = "macos") {
        user.join("Library/Application Support/Chausar")
    } else if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA").map_or(user.join("AppData/Local"), PathBuf::from).join("Chausar")
    } else {
        std::env::var_os("XDG_DATA_HOME").map_or(user.join(".local/share"), PathBuf::from).join("chausar")
    })
}
pub(crate) fn open(home: PathBuf) -> anyhow::Result<Kernel> {
    let sealer = sealer::EngineSealer::from_env(&home)
        .map_err(|e| anyhow!("{e} {}", e.recovery.clone().unwrap_or_default()))?;
    // How far the data had come is also kept beside the home, so a home put back is noticed.
    if let Some(w) = chausar_kernel::mark::witness_beside(&home) {
        chausar_kernel::mark::witness(w);
    }
    let opts = Options { home: Home::new(home), clock: clock(), sealer: Arc::new(sealer), slots: 16 };
    // Bringing back a backup needs the engine's own files and its start, so it lives here.
    let mut modules = assembly::modules();
    #[cfg(debug_assertions)]
    assembly::review_stand_in(&mut modules)?;
    modules.push(Box::new(restore::Restores));
    // What to do comes with it: a home whose key is not on this computer says how to go on.
    Kernel::open(opts, modules).map_err(|e| {
        let more = [e.recovery.clone(), e.detail.clone()].into_iter().flatten().collect::<Vec<_>>().join(" ");
        anyhow!("{e} {more}")
    })
}
/// The computer's clock. A debug build started with `CHAUSAR_CLOCK_SHIFT_MS` runs that far ahead (or
/// behind), so a script can walk a throwaway engine through days by stopping and starting it. A
/// release build ignores it: the owner's engine always keeps the real time.
fn clock() -> Clock {
    let shift = std::env::var("CHAUSAR_CLOCK_SHIFT_MS").ok().and_then(|s| s.trim().parse::<i64>().ok());
    match shift {
        Some(by) if cfg!(debug_assertions) && by != 0 => {
            tracing::warn!(by, "the clock is shifted for a test");
            Clock::Shifted(by)
        }
        _ => Clock::System,
    }
}
fn scratch() -> PathBuf {
    std::env::temp_dir().join(format!("chausar-tool-{}", std::process::id()))
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    // It runs shut in beside an AI program: no home, no logs, and nothing on stdout but protocol.
    if matches!(cli.cmd, Cmd::Mcp) {
        return chausar_providers::bridge::main()
            .await
            .map_err(|e| anyhow!("{e} {}", e.recovery.clone().unwrap_or_default()));
    }
    // `serve` sets up its own logging, to the home's rotating log as well as stderr.
    if !matches!(cli.cmd, Cmd::Engine(engine::EngineCmd::Serve(_))) {
        logging::init(None)?;
    }
    match cli.cmd {
        Cmd::Engine(cmd) => {
            let code = engine::run(home(cli.home)?, cmd).await?;
            if code != 0 {
                std::process::exit(code);
            }
        }
        Cmd::Question(command) => {
            let code = ask::run(&home(cli.home)?, command).await?;
            if code != 0 {
                std::process::exit(code);
            }
        }
        Cmd::Call { op, input, workspace, url } => {
            chausar_kernel::saved_signins::check_indirect(&op, &serde_json::Value::Null)?;
            let input = if input == "-" { ask::stdin()? } else { input };
            let input = serde_json::from_str::<serde_json::Value>(&input).context("input must be JSON")?;
            chausar_kernel::saved_signins::check_indirect(&op, &input)?;
            let home = home(cli.home)?;
            let url = admin::engine_url(&home, url.as_deref())?;
            let token = std::fs::read_to_string(home.join("owner.token"))
                .context("this home has no owner token yet; start its engine with `chausar start`")?;
            let mut req = reqwest::Client::new()
                .post(format!("{url}/api/op/{op}"))
                .bearer_auth(token.trim())
                .json(&input);
            if let Some(w) = workspace {
                req = req.header("x-chausar-workspace", w);
            }
            let body: serde_json::Value = req.send().await?.json().await?;
            match body.get("ok") {
                Some(v) => println!("{}", serde_json::to_string_pretty(v)?),
                None => return Err(anyhow!("{}", serde_json::to_string_pretty(&body)?)),
            }
        }
        Cmd::Mcp => {} // done above
        Cmd::Contracts { out } => {
            let dir = scratch();
            let ts = open(dir.clone())?.ops().typescript();
            std::fs::write(&out, ts)?;
            std::fs::remove_dir_all(dir)?;
        }
        Cmd::Playbook { cmd: PlaybookCmd::Check { dir, json, strict } } => {
            let code = chausar_market::cli::playbook_check(
                &dir,
                std::sync::Arc::new(assembly::modules),
                json,
                strict,
            )
            .await;
            std::process::exit(code);
        }
        Cmd::Machines { dir } => {
            let tmp = scratch();
            let machines = open(tmp.clone())?.machines();
            std::fs::remove_dir_all(tmp)?;
            std::fs::create_dir_all(&dir)?;
            let mut index =
                String::from("# State machines\n\nGenerated by `chausar machines`. Do not edit.\n");
            for m in &machines {
                let problems = m.audit();
                if !problems.is_empty() {
                    return Err(anyhow!(problems.join("\n")));
                }
                index += &format!(
                    "\n## {}\n\nStored in `{}`.\n\n```mermaid\n{}```\n\n| State | Final | Meaning |\n|---|---|---|\n",
                    m.name,
                    m.table,
                    m.mermaid()
                );
                for s in &m.states {
                    index += &format!(
                        "| {} | {} | {} |\n",
                        s.name,
                        if s.terminal { "yes" } else { "" },
                        s.explain
                    );
                }
            }
            std::fs::write(dir.join("README.md"), index)?;
            std::fs::write(dir.join("machines.json"), serde_json::to_string_pretty(&machines)?)?;
        }
    }
    Ok(())
}
