//! A private, single-file installation. No package manager, script or archive path
//! is executed. Only a fully checked file can become a provider.
use super::{
    bad,
    catalog::{AcpBinary, LIMIT, relative},
    unavailable,
};
use chausar_kernel::Result;
use chausar_net::{Guard, Url};
use flate2::read::GzDecoder;
use futures::StreamExt;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::io::AsyncWriteExt;

const REGISTRY: &str = "https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json";
const MAX: u64 = 512 * 1024 * 1024;

async fn request(url: Url, seconds: u64) -> Result<reqwest::Response> {
    let hosts = chausar_net::resolve(&url, &Guard::default()).await.map_err(|_| unavailable())?;
    chausar_net::pinned(&url, &hosts, Duration::from_secs(seconds))?
        .get(url)
        .send()
        .await
        .map_err(|_| unavailable())
}

pub(super) async fn catalog() -> Result<Vec<u8>> {
    let response = request(Url::parse(REGISTRY).map_err(|_| bad())?, 20).await?;
    if response.status() != 200 {
        return Err(unavailable());
    }
    let mut bytes = vec![];
    let mut chunks = response.bytes_stream();
    while let Some(chunk) = chunks.next().await {
        let chunk = chunk.map_err(|_| unavailable())?;
        if chunk.len() > LIMIT - bytes.len() {
            return Err(bad());
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

pub(super) fn redirected(location: &str) -> Result<Url> {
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

pub(super) struct Staged {
    root: PathBuf,
    keep: bool,
}

impl Drop for Staged {
    fn drop(&mut self) {
        if !self.keep {
            let _ = fs::remove_dir_all(&self.root);
        }
    }
}

impl Staged {
    pub(super) fn create(root: PathBuf) -> Result<Self> {
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.create(&root)?;
        Ok(Self { root, keep: false })
    }

    pub(super) fn program(&self) -> PathBuf {
        self.root.join(if cfg!(windows) { "agent.exe" } else { "agent" })
    }

    pub(super) fn keep(mut self) {
        self.keep = true;
    }

    pub(super) async fn download(self, binary: AcpBinary) -> Result<(Self, String)> {
        let mut response = request(Url::parse(&binary.archive).map_err(|_| bad())?, 180).await?;
        if response.status().is_redirection() {
            let url = redirected(
                response.headers().get("location").and_then(|v| v.to_str().ok()).ok_or_else(bad)?,
            )?;
            response = request(url, 180).await?;
        }
        if response.status() != 200 || response.content_length().is_some_and(|n| n > MAX) {
            return Err(unavailable());
        }
        let archive = self.root.join("download");
        let mut file = tokio::fs::OpenOptions::new().create_new(true).write(true).open(&archive).await?;
        let mut hash = Sha256::new();
        let mut size = 0;
        let mut chunks = response.bytes_stream();
        while let Some(chunk) = chunks.next().await {
            let data = chunk.map_err(|_| unavailable())?;
            size += data.len() as u64;
            if size > MAX {
                return Err(bad());
            }
            hash.update(&data);
            file.write_all(&data).await?;
        }
        file.flush().await?;
        drop(file);
        let digest = hex::encode(hash.finalize());
        tokio::task::spawn_blocking(move || {
            let expected = self.prepare(&binary, &archive, &digest)?;
            Ok((self, expected))
        })
        .await?
    }

    pub(super) fn prepare(&self, binary: &AcpBinary, archive: &Path, digest: &str) -> Result<String> {
        if digest != binary.sha256 {
            return Err(bad());
        }
        let mut file = fs::OpenOptions::new().create_new(true).write(true).open(self.program())?;
        let mut input = fs::File::open(archive)?;
        if binary.archive.ends_with(".tar.gz") || binary.archive.ends_with(".tgz") {
            extract(&mut input, &binary.command, &mut file).map_err(|_| bad())?;
        } else {
            io::copy(&mut input, &mut file)?;
        }
        file.flush()?;
        let hash = fingerprint(&self.program())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            file.set_permissions(fs::Permissions::from_mode(0o500))?;
        }
        file.sync_all()?;
        drop(input);
        fs::remove_file(archive)?;
        Ok(hash)
    }
}

fn extract(input: impl Read, command: &str, out: &mut impl Write) -> Result<()> {
    let mut tar = tar::Archive::new(GzDecoder::new(input).take(MAX + 1024 * 1024));
    let mut found = false;
    let mut left = MAX;
    for (index, entry) in tar.entries()?.enumerate() {
        let mut entry = entry?;
        if index >= 128 || entry.size() > left {
            return Err(bad());
        }
        left -= entry.size();
        let name = entry.path()?;
        let name = name.to_str().ok_or_else(bad)?;
        if entry.header().entry_type().is_dir() {
            if !matches!(name, "." | "./") && relative(name.trim_end_matches('/')).is_none() {
                return Err(bad());
            }
            continue;
        }
        if !entry.header().entry_type().is_file() {
            return Err(bad());
        }
        if relative(name).ok_or_else(bad)? == command {
            if found || entry.size() == 0 || io::copy(&mut entry, out)? != entry.size() {
                return Err(bad());
            }
            found = true;
        }
    }
    found.then_some(()).ok_or_else(bad)
}

pub(super) fn fingerprint(path: &Path) -> Result<String> {
    let meta = path.symlink_metadata()?;
    if !meta.is_file() || !(32..=MAX).contains(&meta.len()) {
        return Err(bad());
    }
    let mut file = fs::File::open(path)?.take(MAX + 1);
    let mut header = [0; 4];
    file.read_exact(&mut header)?;
    let native = if cfg!(target_os = "macos") {
        matches!(header, [0xcf, 0xfa, 0xed, 0xfe] | [0xca, 0xfe, 0xba, 0xbe] | [0xca, 0xfe, 0xba, 0xbf])
    } else if cfg!(windows) {
        header.starts_with(b"MZ")
    } else {
        header == *b"\x7fELF"
    };
    if !native {
        return Err(bad());
    }
    let mut hash = Sha256::new();
    hash.update(header);
    let mut buffer = [0; 16384];
    loop {
        let n = file.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        hash.update(&buffer[..n]);
    }
    if file.limit() != MAX + 1 - meta.len() {
        return Err(bad());
    }
    Ok(hex::encode(hash.finalize()))
}
