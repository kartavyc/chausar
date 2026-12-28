//! The support bundle uses local snapshots. The standalone doctor and status commands can
//! contact the engine or check credentials, so their output is not used here.

use crate::{backup, daemon, logging};
use chausar_kernel::{Clock, Ms};
use runtime::Runtime;
use serde::Serialize;
use serde_json::json;
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

mod runtime;

pub fn diagnostics(home: &Path, out: Option<PathBuf>) -> anyhow::Result<PathBuf> {
    let now = Clock::System.now();
    let path =
        out.unwrap_or_else(|| home.join("diagnostics").join(format!("chausar-diagnostics-{now}.tar.gz")));
    let (running, stopped_lock) = engine_lock(home);
    let runtime = Runtime::collect(home, now, stopped_lock.is_some());
    drop(stopped_lock);
    let status = json!({
        "running": running,
        "damage_recorded": home.join(backup::DAMAGED).is_file(),
    });
    let checks = json!({
        "home_present": home.is_dir(),
        "database": runtime.database,
        "disk_free_bytes": daemon::free_space(home),
        "owner_token_private": super::private(&home.join("owner.token")),
        "key_file_private": super::private(&home.join("engine.key")),
        "backups_directory_present": home.join("backups").is_dir(),
    });
    let about = json!({
        "version": crate::VERSION,
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "made_at": now,
    });
    let logs = LogSummary::collect(home);

    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent)?;
    }
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let file = options.open(&path)?;
    let mut tar = tar::Builder::new(flate2::write::GzEncoder::new(file, flate2::Compression::default()));
    append_json(&mut tar, "doctor.json", now, &checks)?;
    append_json(&mut tar, "status.json", now, &status)?;
    append_json(&mut tar, "about.json", now, &about)?;
    append_json(&mut tar, "runtime.json", now, &runtime)?;
    append_json(&mut tar, "logs/summary.json", now, &logs)?;
    tar.into_inner()?.finish()?;
    Ok(path)
}

fn append_json(
    tar: &mut tar::Builder<impl io::Write>,
    name: &str,
    now: Ms,
    value: &impl Serialize,
) -> anyhow::Result<()> {
    let bytes = serde_json::to_vec_pretty(value)?;
    let mut header = tar::Header::new_gnu();
    header.set_size(bytes.len() as u64);
    header.set_mode(0o600);
    header.set_mtime((now / 1000) as u64);
    header.set_cksum();
    tar.append_data(&mut header, name, bytes.as_slice())?;
    Ok(())
}

/// Test the existing lock without creating it or clearing stale engine metadata.
fn engine_lock(home: &Path) -> (Option<bool>, Option<File>) {
    let path = home.join(daemon::LOCK);
    let file = match path.symlink_metadata() {
        Ok(meta) if meta.is_file() => File::open(path),
        Err(e) if e.kind() == io::ErrorKind::NotFound => return (Some(false), None),
        _ => return (None, None),
    };
    let Ok(file) = file else { return (None, None) };
    match file.try_lock_shared() {
        Ok(()) => (Some(false), Some(file)),
        Err(TryLockError::WouldBlock) => (Some(true), None),
        Err(TryLockError::Error(_)) => (None, None),
    }
}

const LOG_TAIL_BYTES: u64 = 64 * 1024;

#[derive(Default, Serialize)]
struct LogSummary {
    files_sampled: usize,
    truncated_files: usize,
    trace: usize,
    debug: usize,
    info: usize,
    warn: usize,
    error: usize,
}

impl LogSummary {
    fn collect(home: &Path) -> Self {
        let mut summary = Self::default();
        let logs = home.join("logs");
        if !logs.symlink_metadata().is_ok_and(|meta| meta.is_dir()) {
            return summary;
        }
        for name in std::iter::once("engine.log".to_string())
            .chain((1..=logging::KEEP).map(|i| format!("engine.log.{i}")))
        {
            let Ok((bytes, truncated)) = log_tail(&logs.join(name)) else { continue };
            summary.files_sampled += 1;
            summary.truncated_files += usize::from(truncated);
            // Read the fixed tracing prefix. The rest of every line stays out of the bundle.
            for line in bytes.split_inclusive(|byte| *byte == b'\n').skip(usize::from(truncated)) {
                if !line.ends_with(b"\n") {
                    continue;
                }
                let mut fields =
                    line.split(|byte| byte.is_ascii_whitespace()).filter(|field| !field.is_empty());
                let Some(time) = fields.next() else { continue };
                if time.get(4) != Some(&b'-') || time.get(10) != Some(&b'T') || !time.ends_with(b"Z") {
                    continue;
                }
                match fields.next() {
                    Some(b"TRACE") => summary.trace += 1,
                    Some(b"DEBUG") => summary.debug += 1,
                    Some(b"INFO") => summary.info += 1,
                    Some(b"WARN") => summary.warn += 1,
                    Some(b"ERROR") => summary.error += 1,
                    _ => {}
                }
            }
        }
        summary
    }
}

fn log_tail(path: &Path) -> io::Result<(Vec<u8>, bool)> {
    let meta = path.symlink_metadata()?;
    if !meta.is_file() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let mut file = File::open(path)?;
    let start = file.metadata()?.len().saturating_sub(LOG_TAIL_BYTES);
    file.seek(SeekFrom::Start(start))?;
    let mut bytes = Vec::new();
    file.take(LOG_TAIL_BYTES).read_to_end(&mut bytes)?;
    Ok((bytes, start != 0))
}

#[cfg(test)]
mod tests;
