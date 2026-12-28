//! Foreground sidecars only. Never attach to, signal or stop an engine discovered on disk.
use super::{Engine, Result};
use http_body_util::{BodyExt, Full, Limited};
use hyper::{Request, body::Bytes, client::conn::http1};
use hyper_util::rt::TokioIo;
use serde::Deserialize;
use serde_json::{Value, json};
use std::net::{Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

fn command(engine: &Engine, home: &Path) -> Command {
    let mut cmd = engine.cmd_for(home);
    cmd.env_clear()
        .current_dir(home)
        .env("CHAUSAR_HOME", home)
        .env("HOME", home)
        .env("USERPROFILE", home)
        .env("CODEX_HOME", home.join("codex"))
        .args(["serve", "--addr", "127.0.0.1:0"])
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
    if let Some(ui) = &engine.ui {
        cmd.arg("--ui").arg(ui);
    }
    cmd
}

#[derive(Deserialize, PartialEq)]
struct Listener {
    pid: u32,
    addr: SocketAddr,
    url: String,
    version: String,
    home: PathBuf,
    started_at: i64,
    remote: bool,
    openai_compat: bool,
    mcp_client: bool,
}

fn read(home: &Path, file: &str) -> Option<Vec<u8>> {
    use std::io::Read;
    let path = home.join(file);
    if !path.symlink_metadata().ok()?.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path).ok()?.take(16385).read_to_end(&mut bytes).ok()?;
    (bytes.len() <= 16384).then_some(bytes)
}

impl Listener {
    fn read(home: &Path) -> Option<Self> {
        serde_json::from_slice(&read(home, "engine.json")?).ok()
    }

    fn matches(&self, home: &Path, pid: u32, version: &str) -> bool {
        self.pid == pid
            && self.home == home
            && self.version == version
            && !self.remote
            && !self.openai_compat
            && !self.mcp_client
            && self.addr.ip() == Ipv4Addr::LOCALHOST
            && self.addr.port() != 0
            && self.url == format!("http://{}", self.addr)
    }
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
            if child.0.try_wait().map_err(|_| "start")?.is_some() {
                break;
            }
            if let Some(listener) = Listener::read(home)
                && previous.as_ref() != Some(&listener)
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

    // Connect first, then check the child and its launch record before sending credentials.
    // One connected socket, no DNS, proxy, redirect, reconnect or automatic retry.
    pub(super) fn post(&mut self, path: &'static str, body: Value) -> Option<Value> {
        if Listener::read(&self.listener.home).as_ref() != Some(&self.listener) || self.exited() {
            return None;
        }
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().ok()?;
        runtime.block_on(async {
            tokio::time::timeout(Duration::from_secs(3), async {
                let socket = tokio::net::TcpStream::connect(self.listener.addr).await.ok()?;
                let (mut http, connection) = http1::handshake(TokioIo::new(socket)).await.ok()?;
                let _driver = tokio::spawn(connection);
                if Listener::read(&self.listener.home).as_ref() != Some(&self.listener)
                    || !matches!(self.child.0.try_wait(), Ok(None))
                {
                    return None;
                }
                let request = Request::post(path)
                    .header("host", self.listener.addr.to_string())
                    .header("authorization", format!("Bearer {}", self.owner))
                    .header("content-type", "application/json")
                    .body(Full::new(Bytes::from(serde_json::to_vec(&body).ok()?)))
                    .ok()?;
                let response = http.send_request(request).await.ok()?;
                if !response.status().is_success() {
                    return None;
                }
                let bytes = Limited::new(response.into_body(), 512 * 1024).collect().await.ok()?.to_bytes();
                serde_json::from_slice::<Value>(&bytes).ok()?.get_mut("ok").map(Value::take)
            })
            .await
            .ok()?
        })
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
