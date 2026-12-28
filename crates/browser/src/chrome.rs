//! Finding and starting Chrome or Chromium with Chausar's own profile folder. Never the person's
//! own profile: Chrome refuses remote control of the default profile, and we would not want it.

use crate::cdp::{Cdp, Line};
use crate::language::Language;
use chausar_kernel::{Error, Result};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

/// Where Chrome-family browsers usually live. `CHAUSAR_CHROME` overrides.
pub fn find() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("CHAUSAR_CHROME").map(PathBuf::from).filter(|p| p.exists()) {
        return Some(p);
    }
    let mut c: Vec<PathBuf> = Vec::new();
    if cfg!(target_os = "macos") {
        for app in
            ["Google Chrome", "Chromium", "Google Chrome for Testing", "Microsoft Edge", "Brave Browser"]
        {
            c.push(PathBuf::from(format!("/Applications/{app}.app/Contents/MacOS/{app}")));
            if let Some(h) = std::env::home_dir() {
                c.push(h.join(format!("Applications/{app}.app/Contents/MacOS/{app}")));
            }
        }
    } else if cfg!(windows) {
        for base in [
            std::env::var_os("PROGRAMFILES"),
            std::env::var_os("PROGRAMFILES(X86)"),
            std::env::var_os("LOCALAPPDATA"),
        ]
        .into_iter()
        .flatten()
        {
            let b = PathBuf::from(base);
            c.push(b.join("Google/Chrome/Application/chrome.exe"));
            c.push(b.join("Chromium/Application/chrome.exe"));
            c.push(b.join("Microsoft/Edge/Application/msedge.exe"));
        }
    } else {
        for dir in std::env::var_os("PATH")
            .map(|p| std::env::split_paths(&p).collect::<Vec<_>>())
            .unwrap_or_default()
        {
            for n in
                ["google-chrome", "google-chrome-stable", "chromium", "chromium-browser", "microsoft-edge"]
            {
                c.push(dir.join(n));
            }
        }
    }
    c.into_iter().find(|p| p.is_file())
}

/// A running browser process with its protocol connection. Ends the process when dropped.
pub struct Chrome {
    pub cdp: Arc<dyn Cdp>,
    child: tokio::process::Child,
    pub pid: Option<u32>,
    /// Ends the browser when this process is gone, however that came about.
    #[cfg(unix)]
    watch: Option<tokio::process::Child>,
}
impl Drop for Chrome {
    fn drop(&mut self) {
        self.end_helpers();
        let _ = self.child.start_kill();
    }
}

impl Chrome {
    pub(crate) async fn wait_for_exit(&mut self) -> Result<()> {
        match tokio::time::timeout(Duration::from_secs(3), self.child.wait()).await {
            Ok(exit) => {
                exit?;
            }
            Err(_) => {
                self.end_helpers();
                self.child.kill().await?;
            }
        }
        Ok(())
    }

    fn end_helpers(&mut self) {
        // Chrome runs in its own process group: end its helpers too, not only the main process.
        #[cfg(unix)]
        if let Some(mut w) = self.watch.take() {
            let _ = w.start_kill();
        }
        #[cfg(unix)]
        if let Some(pid) = self.pid.take() {
            let _ = chausar_confine::env::apply(&mut std::process::Command::new("kill"))
                .args(["-KILL", "--", &format!("-{pid}")])
                .stderr(Stdio::null())
                .status();
        }
    }
}

pub struct Launch<'a> {
    pub exe: &'a Path,
    pub profile_dir: &'a Path,
    pub headless: bool,
    pub width: u32,
    pub height: u32,
}

/// Chrome ends by itself when its pipes are closed, but in its own time, and until then its pages go on
/// with nobody to ask. This waits for the same moment and ends it at once.
#[cfg(unix)]
fn watch(pid: u32) -> Option<tokio::process::Child> {
    let mut c = tokio::process::Command::new("/bin/sh");
    c.env_clear().envs(chausar_confine::env::clean());
    c.args(["-c", r#"read -r _; kill -KILL -- "-$1""#, "watch", &pid.to_string()])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .kill_on_drop(true);
    c.spawn().ok()
}

/// What starts the browser. A shell first puts the two pipes where Chrome looks for them (3 and 4)
/// and then becomes it.
#[cfg(unix)]
fn command(l: &Launch) -> tokio::process::Command {
    let mut c = tokio::process::Command::new("/bin/sh");
    c.args(["-c", r#"exec "$@" 3<&0 4>&1 </dev/null >/dev/null"#, "chrome"]).arg(l.exe);
    c.arg("--remote-debugging-pipe").stdin(Stdio::piped()).stdout(Stdio::piped()).process_group(0);
    c
}
#[cfg(not(unix))]
fn command(l: &Launch) -> tokio::process::Command {
    let mut c = tokio::process::Command::new(l.exe);
    c.arg("--remote-debugging-port=0").stdin(Stdio::null()).stdout(Stdio::null());
    c
}

#[cfg(unix)]
async fn connect(child: &mut tokio::process::Child, _: &Path) -> Result<Arc<dyn Cdp>> {
    let (Some(to), Some(from)) = (child.stdin.take(), child.stdout.take()) else {
        return Err(Error::internal("the browser has no pipes"));
    };
    Ok(Line::pipe(to, from))
}
/// Chrome writes its port once it is listening.
#[cfg(not(unix))]
async fn connect(_: &mut tokio::process::Child, profile: &Path) -> Result<Arc<dyn Cdp>> {
    for _ in 0..400 {
        if let Ok(s) = std::fs::read_to_string(profile.join("DevToolsActivePort"))
            && let Some((port, path)) = s.split_once('\n')
        {
            return Ok(Line::port(&format!("ws://127.0.0.1:{}{}", port.trim(), path.trim())).await?);
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    Err(Error::unavailable("Chrome did not answer."))
}

/// End a browser an earlier Chausar left on this profile. Only Chausar opens its profiles, so nobody
/// else is using it, and a new one could not start beside it.
#[cfg(unix)]
async fn end_the_last(profile: &Path) {
    // Chrome notes who holds a profile as "computer-process".
    let Ok(held) = std::fs::read_link(profile.join("SingletonLock")) else { return };
    let Some(pid) = held.to_str().and_then(|h| h.rsplit('-').next()).filter(|p| p.parse::<u32>().is_ok())
    else {
        return;
    };
    let run = |name: &str| {
        let mut c = std::process::Command::new(name);
        chausar_confine::env::apply(&mut c);
        c
    };
    let what = run("ps").args(["-ww", "-o", "command=", "-p", pid]).output();
    let dir = format!("--user-data-dir={} ", profile.display());
    if what.is_ok_and(|o| String::from_utf8_lossy(&o.stdout).contains(&dir)) {
        let _ = run("kill").args(["-KILL", "--", &format!("-{pid}")]).stderr(Stdio::null()).status();
        let _ = run("kill").args(["-KILL", pid]).stderr(Stdio::null()).status();
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

pub async fn launch(l: Launch<'_>) -> Result<Chrome> {
    launch_with_network(l, None, None).await
}

pub(crate) async fn launch_with_network(
    l: Launch<'_>,
    endpoint: Option<&str>,
    language: Option<Language>,
) -> Result<Chrome> {
    let endpoint = endpoint.map(crate::network::verified).transpose()?;
    std::fs::create_dir_all(l.profile_dir)?;
    let _ = std::fs::remove_file(l.profile_dir.join("DevToolsActivePort"));
    #[cfg(unix)]
    end_the_last(l.profile_dir).await;
    let mut cmd = command(&l);
    // Nothing of Chausar's own environment (keys, tokens) reaches the browser.
    cmd.env_clear().envs(chausar_confine::env::clean());
    cmd.arg(format!("--user-data-dir={}", l.profile_dir.display()))
        .arg("--no-first-run")
        .arg("--no-default-browser-check")
        .arg("--disable-background-networking")
        .arg("--disable-sync")
        // Background fetch sends from outside every page, where the gate (gate.rs) is not asked, and
        // the browser's own sign-in box is not one of the kinds it can be asked about.
        .arg("--disable-features=Translate,MediaRouter,OptimizationHints,BackgroundFetch,FedCm")
        .arg("--password-store=basic")
        .arg("--use-mock-keychain")
        .arg(format!("--window-size={},{}", l.width, l.height))
        .stderr(Stdio::null())
        .kill_on_drop(true);
    if let Some(proxy) = endpoint {
        // One fixed proxy, no direct alternative. Also cover local web addresses
        // that Chromium otherwise routes directly. Never accept flags from data.
        cmd.arg(format!("--proxy-server={proxy}"))
            .arg("--proxy-bypass-list=<-loopback>")
            .arg("--disable-quic")
            .arg("--disable-extensions")
            .arg("--force-webrtc-ip-handling-policy=disable_non_proxied_udp");
    }
    if l.headless {
        cmd.arg("--headless=new");
    }
    if language.map(|choice| choice.prepare(&mut cmd, l.profile_dir)).transpose()?.unwrap_or(true) {
        cmd.arg("about:blank");
    }
    let mut child = cmd.spawn().map_err(|e| Error::unavailable("Chrome could not be started.").detail(e))?;
    let pid = child.id();
    let cdp = connect(&mut child, l.profile_dir).await?;
    let chrome = Chrome {
        cdp,
        child,
        pid,
        #[cfg(unix)]
        watch: pid.and_then(watch),
    };
    let hello = chrome.cdp.call(None, "Browser.getVersion", serde_json::json!({})).await;
    hello.map_err(|e| {
        Error::unavailable("Chrome started but did not answer.").recovery("Try again.").detail(e)
    })?;
    Ok(chrome)
}
