//! Run the engine at login or boot, only when asked: `chausar service install|uninstall|print`.
//! macOS gets a launchd agent, Linux a systemd user unit (or a system unit with `--system`), and
//! Windows a Task Scheduler task that starts the engine at logon and restarts it if it stops.

use anyhow::{Context, bail};
use std::path::{Path, PathBuf};

pub const LABEL: &str = "dev.chausar.engine";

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

pub fn plan(exe: &Path, home: &Path, addr: &str, system: bool) -> anyhow::Result<Plan> {
    let user = std::env::home_dir().context("no home folder")?;
    let (exe_s, home_s) = (exe.display().to_string(), home.display().to_string());
    if cfg!(target_os = "macos") {
        let path = user.join(format!("Library/LaunchAgents/{LABEL}.plist"));
        let log = home.join("logs/engine.out").display().to_string();
        let contents = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>{LABEL}</string>
  <key>ProgramArguments</key>
  <array>
    <string>{}</string><string>--home</string><string>{}</string>
    <string>serve</string><string>--addr</string><string>{addr}</string>
  </array>
  <key>RunAtLoad</key><true/>
  <key>KeepAlive</key><dict><key>SuccessfulExit</key><false/></dict>
  <key>ThrottleInterval</key><integer>10</integer>
  <key>ProcessType</key><string>Background</string>
  <key>StandardOutPath</key><string>{}</string>
  <key>StandardErrorPath</key><string>{}</string>
</dict>
</plist>
"#,
            xml_escape(&exe_s),
            xml_escape(&home_s),
            xml_escape(&log),
            xml_escape(&log)
        );
        let target = format!("gui/{}", uid());
        let p = path.display().to_string();
        return Ok(Plan {
            enable: vec![vec!["launchctl".into(), "bootstrap".into(), target.clone(), p.clone()]],
            disable: vec![vec!["launchctl".into(), "bootout".into(), format!("{target}/{LABEL}")]],
            path,
            contents,
        });
    }
    if cfg!(target_os = "linux") {
        let (path, scope, wanted) = if system {
            (PathBuf::from("/etc/systemd/system/chausar.service"), vec![], "multi-user.target")
        } else {
            (user.join(".config/systemd/user/chausar.service"), vec!["--user".to_string()], "default.target")
        };
        let contents = format!(
            "[Unit]\nDescription=Chausar engine\nAfter=network-online.target\nWants=network-online.target\n\n\
             [Service]\nType=simple\nExecStart=\"{exe_s}\" --home \"{home_s}\" serve --addr {addr}\n\
             Environment=CHAUSAR_KEY=file\nRestart=on-failure\nRestartSec=5\nKillSignal=SIGTERM\nTimeoutStopSec=30\n\
             NoNewPrivileges=yes\nPrivateTmp=yes\nUMask=0077\n\n[Install]\nWantedBy={wanted}\n"
        );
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
            contents,
        });
    }
    if cfg!(windows) {
        let base = std::env::var_os("LOCALAPPDATA").map_or(user.join("AppData/Local"), PathBuf::from);
        let path = base.join("Chausar").join("chausar-task.xml");
        let contents = format!(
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
  <Actions><Exec><Command>{}</Command><Arguments>--home "{}" serve --addr {addr}</Arguments></Exec></Actions>
</Task>
"#,
            xml_escape(&exe_s),
            xml_escape(&home_s)
        );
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
            contents,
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
