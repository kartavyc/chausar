//! No npm process, install script, redirect or caller-supplied location. The bootstrap
//! hashes are from native-runtime.lock.json at OpenBot e2eeafc70, OpenCode 2.4.5.
//! Updates must match the official stable umbrella version and platform package.
use super::{CodexRelease as Release, Dispatch, Progress, bad, release};
use base64::{Engine, engine::general_purpose::STANDARD};
use chausar_kernel::{Error, Result};
use chausar_net::{Guard, Url};
use futures::StreamExt;
use serde_json::Value;
use sha2::Sha512;
use std::{path::Path, time::Duration};

const REGISTRY: &str = "https://registry.npmjs.org";
pub(super) const ARCH: &str = if cfg!(target_arch = "aarch64") { "arm64" } else { "x64" };
pub(super) fn name() -> String {
    format!("@opencode/cli-darwin-{ARCH}")
}

pub(super) fn pinned() -> Release {
    let (bytes, digest) = if ARCH == "arm64" {
        (117366346, "6d3574347b05616daca69153ea3b0e571893466582be60c29f50e7a651bc079a")
    } else {
        (117617645, "1d6a1adbefb1f7840a8fd97d0a33053c98ce17f8022b7d48c2a3bfbd9a328cfe")
    };
    Release { version: "2.4.5".into(), digest: digest.into(), bytes }
}

pub(super) fn binary() -> &'static str {
    if ARCH == "arm64" {
        "946d56e33f6887931a8b4a77169084ac9efe8da5865d3f4f5b71cfb9f38d726d"
    } else {
        "690621b5b553d86fe150cb80cfc71e772ca40fb07f88901dcff7785c087602f1"
    }
}

pub(super) fn allowed(r: &Release) -> bool {
    r.valid()
        && (r == &pinned()
            || (r.digest.len() == 128 && r.version.starts_with("2.") && r.newer_than(&pinned())))
}

fn url(version: &str) -> String {
    format!("{REGISTRY}/{}/-/cli-darwin-{ARCH}-{version}.tgz", name())
}

pub(super) fn network() -> Error {
    Error::unavailable("Could not reach OpenCode on npm. Check your connection and try again.")
}

pub(super) fn platform(v: &Value, version: &str, bytes: u64) -> Result<Release> {
    if v["name"] != name()
        || v["version"] != version
        || v["dist"]["tarball"] != url(version)
        || v.get("deprecated").is_some()
    {
        return Err(bad());
    }
    let sri = v["dist"]["integrity"].as_str().and_then(|v| v.strip_prefix("sha512-")).ok_or_else(bad)?;
    let digest = STANDARD.decode(sri).map_err(|_| bad())?;
    let r = Release { version: version.into(), bytes, digest: hex::encode(digest) };
    if !allowed(&r) {
        return Err(bad());
    }
    Ok(r)
}

#[cfg(test)]
type Fixture = Box<dyn Fn(&str, bool) -> Result<reqwest::Response> + Send + Sync>;

#[derive(Default)]
pub(in crate::codex::managed) struct Registry {
    #[cfg(test)]
    pub(super) fixture: Option<Fixture>,
}

impl Registry {
    async fn request(&self, address: String, head: bool, dispatch: Dispatch) -> Result<reqwest::Response> {
        #[cfg(test)]
        if let Some(fixture) = &self.fixture {
            return fixture(&address, head);
        }
        let resolve = async {
            let url = Url::parse(&address).map_err(|_| bad())?;
            let ips = chausar_net::resolve(&url, &Guard::default()).await.map_err(|_| network())?;
            let client = chausar_net::pinned(&url, &ips, Duration::from_secs(900))?;
            Ok(if head { client.head(url) } else { client.get(url) })
        };
        let response = dispatch
            .send(resolve, |req| async { req.send().await.map_err(|_| network()) })
            .await?
            .ok_or_else(super::stale)?;
        if response.status() != 200 {
            return Err(network());
        }
        Ok(response)
    }

    async fn metadata(&self, path: &str, dispatch: Dispatch) -> Result<Value> {
        let mut stream = self.request(format!("{REGISTRY}/{path}"), false, dispatch).await?.bytes_stream();
        let mut data = Vec::new();
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|_| network())?;
            if chunk.len() > 1024 * 1024 - data.len() {
                return Err(bad());
            }
            data.extend_from_slice(&chunk);
        }
        serde_json::from_slice(&data).map_err(|_| bad())
    }

    pub(super) async fn check(&self, dispatch: Dispatch) -> Result<Option<Release>> {
        tokio::time::timeout(Duration::from_secs(30), async {
            let latest = self.metadata("@opencode%2fcli/latest", dispatch.clone()).await?;
            let version = latest["version"].as_str().ok_or_else(bad)?;
            let mut candidate = pinned();
            candidate.version = version.into();
            if latest["name"] != "@opencode/cli"
                || latest.get("deprecated").is_some()
                || !version.starts_with("2.")
                || candidate.numbers().is_none()
            {
                return Err(bad());
            }
            if candidate == pinned() {
                return Ok(Some(candidate));
            }
            if !candidate.newer_than(&pinned()) {
                return Err(bad());
            }
            let record =
                self.metadata(&format!("@opencode%2fcli-darwin-{ARCH}/{version}"), dispatch.clone()).await?;
            let response = self.request(url(version), true, dispatch).await?;
            let bytes = response
                .headers()
                .get("content-length")
                .and_then(|n| n.to_str().ok()?.parse().ok())
                .ok_or_else(bad)?;
            platform(&record, version, bytes).map(Some)
        })
        .await
        .map_err(|_| network())?
    }

    pub(super) async fn download(&self, r: &Release, archive: &Path, job: &Progress) -> Result<()> {
        if !allowed(r) {
            return Err(bad());
        }
        let response = self.request(url(&r.version), false, job.dispatch.clone()).await?;
        if response.content_length().is_some_and(|n| n != r.bytes) {
            return Err(bad());
        }
        if r == &pinned() {
            release::receive(r, archive, job, response.bytes_stream()).await
        } else {
            release::receive_with::<Sha512, _, _>(r, archive, job, response.bytes_stream()).await
        }
    }
}
