//! Run the engine at login or boot, only when asked: `chausar service install|uninstall|print`.
//! macOS gets a launchd agent, Linux a systemd user unit (or a system unit with `--system`), and
//! Windows a Task Scheduler task that starts the engine at logon and restarts it if it stops.

use anyhow::{Context, anyhow, bail};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};

pub const LABEL: &str = "dev.chausar.engine";
const DEFAULT_ADDR: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 4680);

#[derive(clap::Args)]
pub struct Args {
    #[arg(long, default_value_t = DEFAULT_ADDR)]
    pub addr: SocketAddr,
    /// Linux: a system unit instead of a user unit.
    #[arg(long)]
    pub system: bool,
    /// Enable the OpenAI-compatible bot API when the service starts.
    #[arg(long)]
    pub openai_compat: bool,
    /// Enable the local MCP client task API when the service starts.
    #[arg(long)]
    pub mcp_client: bool,
}

impl Default for Args {
    fn default() -> Self {
        Self { addr: DEFAULT_ADDR, system: false, openai_compat: false, mcp_client: false }
    }
}

impl Args {
    fn check_reach(&self) -> anyhow::Result<()> {
        if self.openai_compat || self.mcp_client {
            let cfg = chausar_server::Config {
                openai_compat: self.openai_compat,
                mcp_client: self.mcp_client,
                ..chausar_server::Config::local(self.addr)
            };
            chausar_server::check_reach(&cfg)
                .map_err(|e| anyhow!("{e} {}", e.recovery.as_deref().unwrap_or_default()))?;
        }
        Ok(())
    }

    fn api_flags(&self) -> impl Iterator<Item = &'static str> {
        [self.openai_compat.then_some("--openai-compat"), self.mcp_client.then_some("--mcp-client")]
            .into_iter()
            .flatten()
    }

    fn api_suffix(&self) -> String {
        self.api_flags().map(|flag| format!(" {flag}")).collect()
    }
}

pub struct Plan {
    pub path: PathBuf,
    pub contents: String,
    /// Commands that turn it on (run with `--enable`, otherwise printed).
    pub enable: Vec<Vec<String>>,
    pub disable: Vec<Vec<String>>,
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn launchd(exe: &Path, home: &Path, args: &Args) -> String {
    let log = xml_escape(&home.join("logs/engine.out").display().to_string());
    let addr = args.addr;
    let flags: String = args.api_flags().map(|flag| format!("    <string>{flag}</string>\n")).collect();
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>{LABEL}</string>
  <key>ProgramArguments</key>
  <array>
    <string>{}</string><string>--home</string><string>{}</string>
    <string>serve</string><string>--addr</string><string>{addr}</string>
{flags}  </array>
  <key>RunAtLoad</key><true/>
  <key>KeepAlive</key><dict><key>SuccessfulExit</key><false/></dict>
  <key>ThrottleInterval</key><integer>10</integer>
  <key>ProcessType</key><string>Background</string>
  <key>StandardOutPath</key><string>{}</string>
  <key>StandardErrorPath</key><string>{}</string>
</dict>
</plist>
"#,
        xml_escape(&exe.display().to_string()),
        xml_escape(&home.display().to_string()),
        log,
        log
    )
}

fn systemd(exe: &Path, home: &Path, args: &Args) -> String {
    let (exe, home, addr, flags) = (exe.display(), home.display(), args.addr, args.api_suffix());
    let wanted = if args.system { "multi-user.target" } else { "default.target" };
    format!(
        "[Unit]\nDescription=Chausar engine\nAfter=network-online.target\nWants=network-online.target\n\n\
         [Service]\nType=simple\nExecStart=\"{exe}\" --home \"{home}\" serve --addr {addr}{flags}\n\
         Environment=CHAUSAR_KEY=file\nRestart=on-failure\nRestartSec=5\nKillSignal=SIGTERM\nTimeoutStopSec=30\n\
         NoNewPrivileges=yes\nPrivateTmp=yes\nUMask=0077\n\n[Install]\nWantedBy={wanted}\n"
    )
}

fn windows_task(exe: &Path, home: &Path, args: &Args) -> String {
    let (addr, flags) = (args.addr, args.api_suffix());
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.4" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo><Description>Chausar engine</Description></RegistrationInfo>
  <Triggers><LogonTrigger><Enabled>true</Enabled></LogonTrigger></Triggers>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <RestartOnFailure><Interval>PT1M</Interval><Count>999</Count></RestartOnFailure>
    <Hidden>true</Hidden>
  </Settings>
  <Actions><Exec><Command>{}</Command><Arguments>--home "{}" serve --addr {addr}{flags}</Arguments></Exec></Actions>
</Task>
"#,
        xml_escape(&exe.display().to_string()),
        xml_escape(&home.display().to_string())
    )
}

pub fn plan(exe: &Path, home: &Path, args: &Args) -> anyhow::Result<Plan> {
    args.check_reach()?;
    let user = std::env::home_dir().context("no home folder")?;
    if cfg!(target_os = "macos") {
        let path = user.join(format!("Library/LaunchAgents/{LABEL}.plist"));
        let target = format!("gui/{}", uid());
        let p = path.display().to_string();
        return Ok(Plan {
            enable: vec![vec!["launchctl".into(), "bootstrap".into(), target.clone(), p.clone()]],
            disable: vec![vec!["launchctl".into(), "bootout".into(), format!("{target}/{LABEL}")]],
            path,
            contents: launchd(exe, home, args),
        });
    }
    if cfg!(target_os = "linux") {
        let (path, scope) = if args.system {
            (PathBuf::from("/etc/systemd/system/chausar.service"), vec![])
        } else {
            (user.join(".config/systemd/user/chausar.service"), vec!["--user".to_string()])
        };
        let ctl = |args: &[&str]| {
            let mut v = vec!["systemctl".to_string()];
            v.extend(scope.iter().cloned());
            v.extend(args.iter().map(|s| s.to_string()));
            v
        };
        return Ok(Plan {
            enable: vec![ctl(&["daemon-reload"]), ctl(&["enable", "--now", "chausar.service"])],
            disable: vec![ctl(&["disable", "--now", "chausar.service"])],
            path,
            contents: systemd(exe, home, args),
        });
    }
    if cfg!(windows) {
        let base = std::env::var_os("LOCALAPPDATA").map_or(user.join("AppData/Local"), PathBuf::from);
        let path = base.join("Chausar").join("chausar-task.xml");
        let p = path.display().to_string();
        return Ok(Plan {
            enable: vec![vec![
                "schtasks".into(),
                "/Create".into(),
                "/TN".into(),
                "Chausar".into(),
                "/XML".into(),
                p,
                "/F".into(),
            ]],
            disable: vec![vec![
                "schtasks".into(),
                "/Delete".into(),
                "/TN".into(),
                "Chausar".into(),
                "/F".into(),
            ]],
            path,
            contents: windows_task(exe, home, args),
        });
    }
    bail!("running at login is not supported on this system")
}

#[cfg(unix)]
fn uid() -> u32 {
    std::process::Command::new("id")
        .arg("-u")
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(501)
}
#[cfg(not(unix))]
fn uid() -> u32 {
    0
}

pub fn run(cmds: &[Vec<String>]) -> anyhow::Result<()> {
    for c in cmds {
        let st = std::process::Command::new(&c[0]).args(&c[1..]).status().with_context(|| c.join(" "))?;
        if !st.success() {
            bail!("`{}` failed ({st})", c.join(" "));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
