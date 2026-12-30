//! Foreground sidecars only. Never attach to, signal or stop an engine discovered on disk.
use super::super::listener::{Listener, read};
use super::{Engine, Result};
use serde_json::{Value, json};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

pub(super) fn isolated(engine: &Engine, home: &Path) -> Command {
    let mut cmd = engine.cmd_for(home);
    cmd.env_clear()
        .current_dir(home)
        .env("CHAUSAR_HOME", home)
        .env("HOME", home)
        .env("USERPROFILE", home)
        .env("CODEX_HOME", home.join("codex"))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    // Integration fixtures may live outside the system temp directory. Their
    // throwaway children must never ask the OS credential store for a key.
    #[cfg(test)]
    cmd.env("CHAUSAR_KEY", "file");
    #[cfg(unix)]
    cmd.env("PATH", "/usr/bin:/bin");
    #[cfg(windows)]
    if let Some(root) = std::env::var_os("SystemRoot") {
        cmd.env("SystemRoot", root).env("LOCALAPPDATA", home).env("APPDATA", home);
    }
    cmd
}

fn command(engine: &Engine, home: &Path) -> Command {
    let mut cmd = isolated(engine, home);
    cmd.args(["serve", "--addr", "127.0.0.1:0"]);
    if let Some(ui) = &engine.ui {
        cmd.arg("--ui").arg(ui);
    }
    cmd
}

struct Owned(Child);

impl Drop for Owned {
    fn drop(&mut self) {
        if !matches!(self.0.try_wait(), Ok(Some(_))) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

pub(super) struct Process {
    child: Owned,
    listener: Listener,
    owner: String,
}

impl Process {
    pub(super) fn start(engine: &Engine, home: &Path, closing: &AtomicBool) -> Result<Self> {
        let version = engine.bundled_version().ok_or("start")?;
        // A crashed engine can leave a record behind, and the OS can reuse its PID.
        let previous = Listener::read(home);
        let mut child = Owned(command(engine, home).spawn().map_err(|_| "start")?);
        let deadline = Instant::now() + Duration::from_secs(20);
        while !closing.load(Ordering::Acquire) && Instant::now() < deadline {
            if let Some(exit) = child.0.try_wait().map_err(|_| "start")? {
                if exit.code() == Some(4) {
                    return Err("damaged");
                }
                break;
            }
            if let Some(listener) = Listener::read(home)
                && previous.as_ref() != Some(&listener)
                && listener.addr.is_ipv4()
                && listener.matches(home, child.0.id(), &version)
                && let Some(token) = read(home, "owner.token").and_then(|b| String::from_utf8(b).ok())
                && token.trim().len() >= 32
            {
                let mut process = Self { child, listener, owner: token.trim().into() };
                let me = process.post("/api/op/people.me", json!({})).ok_or("start")?;
                return (me["host_owner"] == true && !process.exited()).then_some(process).ok_or("start");
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        Err("start")
    }

    pub(super) fn exited(&mut self) -> bool {
        matches!(self.child.0.try_wait(), Ok(Some(_)))
    }

    pub(super) fn origin(&self) -> &str {
        &self.listener.url
    }

    pub(super) fn post(&mut self, path: &'static str, body: Value) -> Option<Value> {
        if Listener::read(&self.listener.home).as_ref() != Some(&self.listener) || self.exited() {
            return None;
        }
        self.listener.post(&self.owner, path, body, || matches!(self.child.0.try_wait(), Ok(None)))
    }

    pub(super) fn stop(&mut self) -> Result<()> {
        if !self.exited() && self.post("/api/shutdown", json!({})) != Some(Value::Bool(true)) {
            return Err("stop");
        }
        let deadline = Instant::now() + Duration::from_secs(10);
        while !self.exited() {
            if Instant::now() >= deadline {
                return Err("stop");
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
