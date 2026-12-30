//! Only the stable OpenAI Codex release and its exact Mac package.
//! The GUI can repeat a version and digest for review, never supply a URL or file.
use super::{Progress, bad, checks::Dispatch};
use chausar_kernel::{Code, Error, Result};
use chausar_net::{Guard, Url};
use futures::StreamExt;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{path::Path, time::Duration};
use tokio::io::AsyncWriteExt;

const API: &str = "https://api.github.com/repos/openai/codex/releases/latest";
const MAX: u64 = 512 * 1024 * 1024;
pub(super) const TARGET: &str =
    if cfg!(target_arch = "aarch64") { "aarch64-apple-darwin" } else { "x86_64-apple-darwin" };

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
pub(crate) struct CodexRelease {
    pub version: String,
    // Preserve the existing Codex wire and library format. OpenCode exposes its own digest field.
    #[serde(rename = "sha256")]
    pub digest: String,
    pub bytes: u64,
}

pub(super) fn digest(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

impl CodexRelease {
    pub(super) fn numbers(&self) -> Option<[u32; 3]> {
        let mut parts = self.version.split('.');
        let mut component = || {
            let part = parts.next()?;
            let number = part.parse::<u32>().ok()?;
            (number.to_string() == part).then_some(number)
        };
        let version = [component()?, component()?, component()?];
        parts.next().is_none().then_some(version)
    }

    pub fn valid(&self) -> bool {
        self.numbers().is_some()
            && (digest(&self.digest)
                || (self.digest.len() == 128
                    && self.digest.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())))
            && (1..=MAX).contains(&self.bytes)
    }

    pub(super) fn newer_than(&self, other: &Self) -> bool {
        matches!((self.numbers(), other.numbers()), (Some(new), Some(old)) if new > old)
    }

    fn url(&self) -> String {
        format!(
            "https://github.com/openai/codex/releases/download/rust-v{}/codex-package-{TARGET}.tar.gz",
            self.version
        )
    }
}

pub(super) fn network() -> Error {
    Error::unavailable("Could not reach the official Codex release on GitHub. Try again later.")
}

fn parse(bytes: &[u8]) -> Result<CodexRelease> {
    let v: serde_json::Value = serde_json::from_slice(bytes).map_err(|_| bad())?;
    let asset = format!("codex-package-{TARGET}.tar.gz");
    let mut choices = v["assets"].as_array().ok_or_else(bad)?.iter().filter(|a| a["name"] == asset);
    let entry = choices.next().ok_or_else(bad)?;
    let release = CodexRelease {
        version: v["tag_name"].as_str().and_then(|v| v.strip_prefix("rust-v")).ok_or_else(bad)?.into(),
        digest: entry["digest"].as_str().and_then(|s| s.strip_prefix("sha256:")).ok_or_else(bad)?.into(),
        bytes: entry["size"].as_u64().ok_or_else(bad)?,
    };
    if v["draft"] != false
        || v["prerelease"] != false
        || choices.next().is_some()
        || !release.valid()
        || !digest(&release.digest)
        || entry["browser_download_url"] != release.url()
    {
        return Err(bad());
    }
    Ok(release)
}

async fn resolve_request(url: Url, timeout: Duration) -> Result<reqwest::RequestBuilder> {
    let hosts = chausar_net::resolve(&url, &Guard::default()).await.map_err(|_| network())?;
    Ok(chausar_net::pinned(&url, &hosts, timeout)?.get(url))
}

async fn request(url: Url, job: &Progress) -> Result<reqwest::Response> {
    let resolve = resolve_request(url, Duration::from_secs(900));
    job.dispatch
        .clone()
        .send(resolve, |request| async {
            if job.stop.is_cancelled() {
                return Err(Error::new(Code::Cancelled, "Download cancelled."));
            }
            request.send().await.map_err(|_| network())
        })
        .await?
        .ok_or_else(super::stale)
}

fn redirected(location: &str) -> Result<Url> {
    let url = Url::parse(location).map_err(|_| bad())?;
    if url.scheme() != "https"
        || url.host_str() != Some("release-assets.githubusercontent.com")
        || url.port().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
        || !url.path().starts_with("/github-production-release-asset/")
    {
        return Err(bad());
    }
    Ok(url)
}

pub(super) async fn check(dispatch: Dispatch) -> Result<Option<CodexRelease>> {
    tokio::time::timeout(Duration::from_secs(30), fetch_metadata(dispatch)).await.map_err(|_| network())?
}

async fn fetch_metadata(dispatch: Dispatch) -> Result<Option<CodexRelease>> {
    let resolve = resolve_request(Url::parse(API).map_err(Error::internal)?, Duration::from_secs(20));
    let Some(response) =
        dispatch.send(resolve, |request| async { request.send().await.map_err(|_| network()) }).await?
    else {
        return Ok(None);
    };
    if response.status() != 200 {
        return Err(network());
    }
    let mut bytes = vec![];
    let mut chunks = response.bytes_stream();
    while let Some(chunk) = chunks.next().await {
        bytes.extend_from_slice(&chunk.map_err(|_| network())?);
        if bytes.len() > 4 * 1024 * 1024 {
            return Err(bad());
        }
    }
    parse(&bytes).map(Some)
}

pub(super) async fn download(release: &CodexRelease, archive: &Path, job: &Progress) -> Result<()> {
    if !release.valid() || !digest(&release.digest) {
        return Err(bad());
    }
    let mut response = request(Url::parse(&release.url()).map_err(Error::internal)?, job).await?;
    if response.status().is_redirection() {
        let url =
            redirected(response.headers().get("location").and_then(|v| v.to_str().ok()).ok_or_else(bad)?)?;
        response = request(url, job).await?;
    }
    if response.status() != 200 || response.content_length().is_some_and(|n| n != release.bytes) {
        return Err(network());
    }
    receive(release, archive, job, response.bytes_stream()).await
}

pub(super) async fn receive<B: AsRef<[u8]>, E>(
    release: &CodexRelease,
    archive: &Path,
    job: &Progress,
    stream: impl futures::Stream<Item = std::result::Result<B, E>> + Unpin,
) -> Result<()> {
    receive_with::<Sha256, _, _>(release, archive, job, stream).await
}

pub(super) async fn receive_with<H: Digest, B: AsRef<[u8]>, E>(
    release: &CodexRelease,
    archive: &Path,
    job: &Progress,
    mut stream: impl futures::Stream<Item = std::result::Result<B, E>> + Unpin,
) -> Result<()> {
    let mut out = tokio::fs::OpenOptions::new().create_new(true).write(true).open(archive).await?;
    let mut hash = H::new();
    let mut bytes = 0;
    while let Some(chunk) = stream.next().await {
        if job.stop.is_cancelled() {
            return Err(Error::new(Code::Cancelled, "Download cancelled."));
        }
        let chunk = chunk.map_err(|_| network())?;
        let data = chunk.as_ref();
        bytes += data.len() as u64;
        if bytes > release.bytes {
            return Err(bad());
        }
        hash.update(data);
        out.write_all(data).await?;
        job.received.store(bytes, std::sync::atomic::Ordering::Relaxed);
    }
    out.flush().await?;
    if bytes != release.bytes || hex::encode(hash.finalize()) != release.digest {
        return Err(bad());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn only_the_matching_tag_target_and_publisher_digest_count() {
        let r = CodexRelease { version: "0.180.0".into(), bytes: 123, digest: "ab".repeat(32) };
        let data = json!({"draft":false,"prerelease":false,"tag_name":"rust-v0.180.0","assets":[{
            "name":format!("codex-package-{TARGET}.tar.gz"),"size":123,"digest":format!("sha256:{}",r.digest),
            "browser_download_url":r.url()
        }]});
        assert_eq!(parse(&serde_json::to_vec(&data).unwrap()).unwrap(), r);
        for (key, value) in [
            ("/draft", json!(true)),
            ("/prerelease", json!(true)),
            ("/assets/0/size", json!(MAX + 1)),
            ("/assets/0/digest", json!(null)),
            ("/assets/0/name", json!("other.tar.gz")),
            ("/tag_name", json!("rust-v0.180.1")),
            ("/assets/0/browser_download_url", json!("https://example.test")),
        ] {
            let mut changed = data.clone();
            *changed.pointer_mut(key).unwrap() = value;
            assert!(parse(&serde_json::to_vec(&changed).unwrap()).is_err());
        }
        assert!(
            redirected(
                "https://release-assets.githubusercontent.com/github-production-release-asset/1/file?t=a"
            )
            .is_ok()
        );
        assert!(redirected("https://example.test/file").is_err());
        assert!(
            redirected("http://release-assets.githubusercontent.com/github-production-release-asset/file")
                .is_err()
        );
    }
}
