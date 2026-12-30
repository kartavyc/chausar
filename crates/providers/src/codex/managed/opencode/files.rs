//! Only materialize the executable, at a fixed path. Never extract a link,
//! package script, configuration file or path chosen by the archive.
use super::{CodexRelease, CopyRecord, bad, npm};
use crate::{private::Private, process::Launch, rpc::Peer};
use chausar_kernel::Result;
use flate2::read::GzDecoder;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{self, Read},
    path::{Path, PathBuf},
    time::Duration,
};

const MAX: u64 = 512 * 1024 * 1024;
const EXE: &str = "opencode";

pub(in crate::codex::managed) fn unpack(
    archive: &Path,
    folder: &Path,
    release: CodexRelease,
) -> Result<CopyRecord> {
    if !npm::allowed(&release) {
        return Err(bad());
    }
    fs::create_dir(folder)?;
    let tar = GzDecoder::new(File::open(archive)?);
    let mut tar = tar::Archive::new(tar.take(MAX + 1024 * 1024));
    let mut manifest = false;
    let mut size = 0;
    for (index, item) in tar.entries()?.enumerate() {
        let mut entry = item?;
        if index >= 32 || !entry.header().entry_type().is_file() || entry.size() > MAX - size {
            return Err(bad());
        }
        size += entry.size();
        match entry.path_bytes().as_ref() {
            b"package/package.json" if !manifest && entry.size() <= 64 * 1024 => {
                let v: Value = serde_json::from_reader(&mut entry).map_err(|_| bad())?;
                if v["name"] != npm::name() || v["version"] != release.version {
                    return Err(bad());
                }
                manifest = true;
            }
            b"package/bin/opencode" if entry.size() > 0 => {
                let mut file = File::options().write(true).create_new(true).open(folder.join(EXE))?;
                if io::copy(&mut entry, &mut file)? != entry.size() {
                    return Err(bad());
                }
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    file.set_permissions(fs::Permissions::from_mode(0o700))?;
                }
                file.sync_all()?;
            }
            b"package/README.md" | b"package/LICENSE" if entry.size() <= 64 * 1024 => {}
            _ => return Err(bad()),
        }
    }
    if !manifest {
        return Err(bad());
    }
    let hash = hash(folder)?;
    if release == npm::pinned() && hash != npm::binary() {
        return Err(bad());
    }
    Ok(CopyRecord { release, hashes: [(EXE.to_string(), hash)].into() })
}

fn file(folder: &Path) -> Result<PathBuf> {
    if !folder.symlink_metadata()?.is_dir() || fs::read_dir(folder)?.count() != 1 {
        return Err(bad());
    }
    let path = folder.join(EXE);
    let meta = path.symlink_metadata()?;
    if !meta.is_file() || !(1..=MAX).contains(&meta.len()) {
        return Err(bad());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if meta.nlink() != 1 || meta.mode() & 0o7777 != 0o700 {
            return Err(bad());
        }
    }
    Ok(path)
}

fn hash(folder: &Path) -> Result<String> {
    let mut h = Sha256::new();
    let mut input = File::open(file(folder)?)?.take(MAX + 1);
    let mut block = vec![0; 128 * 1024];
    loop {
        let n = input.read(&mut block)?;
        if n == 0 {
            break;
        }
        h.update(&block[..n]);
    }
    Ok(hex::encode(h.finalize()))
}

pub(in crate::codex::managed) fn present(folder: &Path, record: &CopyRecord) -> Result<()> {
    if !npm::allowed(&record.release)
        || record.hashes.len() != 1
        || !record.hashes.contains_key(EXE)
        || (record.release == npm::pinned() && record.hashes[EXE] != npm::binary())
    {
        return Err(bad());
    }
    file(folder).map(|_| ()).map_err(|_| bad())
}

pub(in crate::codex::managed) async fn verify(folder: PathBuf, record: CopyRecord) -> Result<PathBuf> {
    tokio::task::spawn_blocking(move || {
        present(&folder, &record)?;
        if hash(&folder).map_err(|_| bad())? != record.hashes[EXE] {
            return Err(bad());
        }
        Ok(folder.join(EXE))
    })
    .await?
}

pub(crate) fn managed_launch(program: PathBuf, place: &Path) -> Result<Launch> {
    let home = place.join("home");
    for folder in [place, home.as_path()] {
        if folder.symlink_metadata().is_ok_and(|m| !m.is_dir()) {
            return Err(bad());
        }
        crate::private::only_ours(folder)?;
    }
    Ok(launch(program, &home.canonicalize()?))
}

fn launch(program: PathBuf, home: &Path) -> Launch {
    let mut l = Launch::new(program, &["acp"]);
    l.only_env = true;
    for (name, sub) in [
        ("HOME", ""),
        ("XDG_DATA_HOME", "data"),
        ("XDG_CONFIG_HOME", "config"),
        ("XDG_CACHE_HOME", "cache"),
        ("XDG_STATE_HOME", "state"),
    ] {
        l.env.push((name.into(), home.join(sub).display().to_string()));
    }
    l.env.push(("OPENCODE_DISABLE_AUTOUPDATE".into(), "1".into()));
    l
}

// Only explicit activation may run the program. No models, accounts or sessions.
pub(super) async fn probe(path: PathBuf, version: &str) -> Result<()> {
    let home = Private::new()?;
    let mut l = launch(path, home.path());
    l.cwd = Some(home.path().to_owned());
    l.env.extend([
        ("TMPDIR".into(), home.path().display().to_string()),
        ("PATH".into(), "/usr/bin:/bin".into()),
        ("OPENCODE_DISABLE_MODELS_FETCH".into(), "1".into()),
    ]);
    let limit = Duration::from_secs(15);
    l.args = vec!["--version".into()];
    let (ok, out) = l.output(limit).await?;
    if !ok || out.trim() != version {
        return Err(bad());
    }
    l.args = vec!["acp".into()];
    let (peer, _news) = Peer::start(&l, true)?;
    let hello = peer.call("initialize", json!({"protocolVersion":1,"clientCapabilities":{}}), limit).await;
    peer.stop_and_wait().await;
    if !hello.is_ok_and(|v| v["protocolVersion"] == 1 && v["agentCapabilities"].is_object()) {
        return Err(bad());
    }
    Ok(())
}
