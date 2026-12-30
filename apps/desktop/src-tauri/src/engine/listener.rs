//! Requests to a verified private server use one socket, without DNS, proxy, redirects or retries.
use http_body_util::{BodyExt, Full, Limited};
use hyper::{Request, body::Bytes, client::conn::http1};
use hyper_util::rt::TokioIo;
use serde::Deserialize;
use serde_json::Value;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Deserialize, PartialEq)]
pub(super) struct Listener {
    pub(super) pid: u32,
    pub(super) addr: SocketAddr,
    pub(super) url: String,
    pub(super) version: String,
    pub(super) home: PathBuf,
    pub(super) started_at: i64,
    pub(super) remote: bool,
    pub(super) openai_compat: bool,
    pub(super) mcp_client: bool,
}

pub(super) fn read(home: &Path, file: &str) -> Option<Vec<u8>> {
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
    pub(super) fn read(home: &Path) -> Option<Self> {
        serde_json::from_slice(&read(home, "engine.json")?).ok()
    }

    pub(super) fn matches(&self, home: &Path, pid: u32, version: &str) -> bool {
        self.pid == pid
            && self.home == home
            && self.version == version
            && !self.remote
            && !self.openai_compat
            && !self.mcp_client
            && (self.addr.ip() == Ipv4Addr::LOCALHOST || self.addr.ip() == Ipv6Addr::LOCALHOST)
            && self.addr.port() != 0
            && self.url == format!("http://{}", self.addr)
    }

    // After connecting, recheck the launch and caller's ownership before sending credentials.
    pub(super) fn post(
        &self,
        owner: &str,
        path: &'static str,
        body: Value,
        current: impl FnOnce() -> bool,
    ) -> Option<Value> {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().ok()?;
        runtime.block_on(async {
            let seconds = if path == "/api/op/backups.make" { 120 } else { 3 };
            tokio::time::timeout(Duration::from_secs(seconds), async {
                let socket = tokio::net::TcpStream::connect(self.addr).await.ok()?;
                let (mut http, connection) = http1::handshake(TokioIo::new(socket)).await.ok()?;
                let _driver = tokio::spawn(connection);
                if Self::read(&self.home).as_ref() != Some(self) || !current() {
                    return None;
                }
                let request = Request::post(path)
                    .header("host", self.addr.to_string())
                    .header("authorization", format!("Bearer {}", owner))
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
}
