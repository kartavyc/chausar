//! OpenAI package layout https://github.com/openai/codex/blob/main/scripts/codex_package/README.md
//! Only regular files at known, fixed paths are installed. Never run an installer script.
use super::{
    bad,
    release::{CodexRelease, TARGET},
};
use crate::{
    codex::{IN_A_FILE, server::Server},
    private::Private,
    process::Launch,
};
use chausar_kernel::{Error, Result};
use flate2::read::GzDecoder;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::sync::watch;

const MANIFEST: &str = "codex-package.json";
const MAIN: &str = "bin/codex";
const HOST: &str = "bin/codex-code-mode-host";
const EXEC: &str = "bin/codex-exec-server";
const RG: &str = "codex-path/rg";
const DIRS: &[&str] = &["bin", "codex-resources", "codex-path"];
const MAX: u64 = 1024 * 1024 * 1024;
const JSON_LIMIT: u64 = 64 * 1024;

pub(super) fn dir(path: &Path) -> Result<()> {
    if !path.symlink_metadata()?.is_dir() {
        return Err(bad());
    }
    Ok(())
}

pub(super) fn json_bytes(path: &Path) -> Result<Vec<u8>> {
    let meta = path.symlink_metadata()?;
    if !meta.is_file() || meta.len() > JSON_LIMIT {
        return Err(bad());
    }
    Ok(fs::read(path)?)
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct CopyRecord {
    pub release: CodexRelease,
    pub(super) hashes: BTreeMap<String, String>,
}

pub(super) fn unpack(archive: &Path, folder: &Path, release: CodexRelease) -> Result<CopyRecord> {
    fs::create_dir(folder)?;
    for dir in DIRS {
        fs::create_dir(folder.join(dir))?;
    }
    let decoder = GzDecoder::new(fs::File::open(archive)?);
    let mut tar = tar::Archive::new(decoder.take(MAX + 1024 * 1024));
    let mut size = 0;
    for (count, entry) in tar.entries()?.enumerate() {
        let mut entry = entry?;
        let name = entry.path()?;
        let name = name.to_str().ok_or_else(bad)?;
        let name = name.strip_prefix("./").unwrap_or(name);
        if count > 16 {
            return Err(bad());
        }
        if entry.header().entry_type().is_dir() {
            if !DIRS.contains(&name.trim_end_matches('/')) && !matches!(name, "" | ".") {
                return Err(bad());
            }
            continue;
        }
        if !matches!(name, MANIFEST | MAIN | HOST | EXEC | RG)
            || !entry.header().entry_type().is_file()
            || entry.size() == 0
            || entry.size() > MAX - size
            || (name == MANIFEST && entry.size() > JSON_LIMIT)
        {
            return Err(bad());
        }
        size += entry.size();
        #[cfg(unix)]
        let executable = name != MANIFEST;
        let mut f = fs::OpenOptions::new().create_new(true).write(true).open(folder.join(name))?;
        if io::copy(&mut entry, &mut f)? != entry.size() {
            return Err(bad());
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            f.set_permissions(fs::Permissions::from_mode(if executable { 0o700 } else { 0o600 }))?;
        }
        f.sync_all()?;
    }
    let hashes = inspect(folder, &release)?;
    Ok(CopyRecord { release, hashes })
}

fn inspect(folder: &Path, release: &CodexRelease) -> Result<BTreeMap<String, String>> {
    dir(folder)?;
    if !release.valid() {
        return Err(bad());
    }
    let m: Value = serde_json::from_slice(&json_bytes(&folder.join(MANIFEST))?).map_err(|_| bad())?;
    if m["layoutVersion"] != 1
        || m["target"] != TARGET
        || m["variant"] != "codex"
        || m["version"] != release.version
        || m["entrypoint"] != MAIN
        || m["pathDir"] != "codex-path"
        || m["resourcesDir"] != "codex-resources"
    {
        return Err(bad());
    }
    let mut required = vec![MANIFEST, MAIN, HOST, RG];
    // Older packages predate the standalone executor.
    if let Some(exec) = m.get("execServer") {
        if exec != EXEC {
            return Err(bad());
        }
        required.push(EXEC);
    }
    let mut hashes = BTreeMap::new();
    let mut total = 0;
    for sub in ["", "bin", "codex-path", "codex-resources"] {
        let path = folder.join(sub);
        dir(&path)?;
        for entry in fs::read_dir(path)? {
            let entry = entry?;
            let ty = entry.file_type()?;
            let name = Path::new(sub).join(entry.file_name());
            let name = name.to_str().ok_or_else(bad)?;
            if ty.is_dir() && DIRS.contains(&name) {
                continue;
            }
            if !ty.is_file() || !required.contains(&name) {
                return Err(bad());
            }
            check_file(name, &entry.metadata()?, &mut total)?;
            let mut sha = Sha256::new();
            let mut file = fs::File::open(entry.path())?;
            let mut block = vec![0_u8; 128 * 1024];
            loop {
                let n = file.read(&mut block)?;
                if n == 0 {
                    break;
                }
                sha.update(&block[..n]);
            }
            hashes.insert(name.to_string(), hex::encode(sha.finalize()));
        }
    }
    if hashes.len() != required.len() {
        return Err(bad());
    }
    Ok(hashes)
}

/// Discovery does not execute or hash a package. It can still tell when
/// a helper was removed or lost its executable permission after installation.
pub(super) fn present(folder: &Path, record: &CopyRecord) -> Result<()> {
    dir(folder)?;
    for sub in DIRS {
        dir(&folder.join(sub))?;
    }
    for required in [MAIN, HOST, RG, MANIFEST] {
        if !record.hashes.contains_key(required) {
            return Err(bad());
        }
    }
    let mut total = 0;
    for name in record.hashes.keys() {
        if !matches!(name.as_str(), MAIN | HOST | EXEC | RG | MANIFEST) {
            return Err(bad());
        }
        check_file(name, &folder.join(name).symlink_metadata()?, &mut total)?;
    }
    Ok(())
}

fn check_file(_name: &str, meta: &fs::Metadata, total: &mut u64) -> Result<()> {
    if !meta.is_file() || meta.len() == 0 || meta.len() > MAX - *total {
        return Err(bad());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if meta.nlink() != 1 || (_name != MANIFEST && meta.mode() & 0o100 == 0) {
            return Err(bad());
        }
    }
    *total += meta.len();
    Ok(())
}

pub(super) async fn verify(folder: PathBuf, record: CopyRecord) -> Result<PathBuf> {
    tokio::task::spawn_blocking(move || {
        if inspect(&folder, &record.release).map_err(|_| bad())? != record.hashes {
            return Err(bad());
        }
        Ok(folder.join(MAIN))
    })
    .await?
}

/// No real sign-in, model, prompts or workspace. Check the program's own report
/// and the app-server handshake that Chausar actually uses.
pub(super) async fn probe(program: PathBuf, version: &str) -> Result<()> {
    let home = Private::new()?;
    let mut l = Launch::new(program, &["--version"]);
    l.only_env = true;
    l.cwd = Some(home.path().to_path_buf());
    for key in ["HOME", "CODEX_HOME", "TMPDIR"] {
        l.env.push((key.into(), home.path().display().to_string()));
    }
    l.env.push(("PATH".into(), "/usr/bin:/bin".into()));
    let (ok, out) = l.output(Duration::from_secs(10)).await?;
    let line = out.trim();
    if !ok || line.strip_prefix("codex-cli ").unwrap_or(line) != version {
        return Err(bad());
    }
    l.args = [
        "app-server",
        "-c",
        IN_A_FILE,
        "-c",
        "check_for_update_on_startup=false",
        "-c",
        "analytics.enabled=false",
    ]
    .map(str::to_owned)
    .into();
    let s = Server::start(&l, watch::Sender::new(0), false).await?;
    let config = s.peer.call("config/read", json!({"includeLayers":false}), Duration::from_secs(10)).await;
    s.peer.stop();
    if s.version.as_deref() != Some(version)
        || !config.is_ok_and(|c| c["config"]["cli_auth_credentials_store"] == "file")
    {
        return Err(Error::unavailable(
            "This Codex release could not start with Chausar. Keep your current version.",
        ));
    }
    Ok(())
}
