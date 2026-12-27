//! The programs this engine started, written down, so that an engine killed outright leaves nothing
//! running. The next start ends exactly those still alive, each known by its process id and the time
//! it began (an id alone is reused), never by name. One that ended by itself is crossed out.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// Where this process writes them. One engine per home; tests that run several share the last one,
/// and an entry whose engine is still alive is never touched.
static RECORD: Mutex<Option<PathBuf>> = Mutex::new(None);

#[derive(Serialize, Deserialize, Clone, PartialEq)]
struct Entry {
    engine: u32,
    engine_began: String,
    pid: u32,
    began: String,
}

/// Write them in `file` from now on, after ending what an engine that is gone left there. Returns
/// how many were ended.
pub fn keep_in(file: &Path) -> usize {
    let mut record = RECORD.lock().unwrap_or_else(|p| p.into_inner());
    let mut ended = 0;
    let mut kept = vec![];
    for e in read(file) {
        if began(e.engine).is_some_and(|b| b == e.engine_began) {
            kept.push(e); // its engine still runs
        } else if began(e.pid).is_some_and(|b| b == e.began) {
            end(e.pid);
            ended += 1;
        }
    }
    if ended > 0 {
        tracing::info!(ended, "ended programs that a stopped engine had left running");
    }
    write(file, &kept);
    *record = Some(file.to_path_buf());
    ended
}

/// Note a program this engine just started.
pub(crate) fn began_here(pid: u32) {
    let record = RECORD.lock().unwrap_or_else(|p| p.into_inner());
    static ENGINE: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    let engine_began = ENGINE.get_or_init(|| began(std::process::id())).clone();
    let (Some(file), Some(at), Some(engine_began)) = (record.as_ref(), began(pid), engine_began) else {
        return;
    };
    let mut all = read(file);
    all.push(Entry { engine: std::process::id(), engine_began, pid, began: at });
    write(file, &all);
}

/// Cross out a program that has ended.
pub(crate) fn ended_here(pid: u32) {
    let record = RECORD.lock().unwrap_or_else(|p| p.into_inner());
    let Some(file) = record.as_ref() else { return };
    let mut all = read(file);
    let before = all.len();
    all.retain(|e| !(e.pid == pid && e.engine == std::process::id()));
    if all.len() != before {
        write(file, &all);
    }
}

fn read(file: &Path) -> Vec<Entry> {
    let text = std::fs::read_to_string(file).unwrap_or_default();
    text.lines().filter_map(|l| serde_json::from_str(l).ok()).collect()
}
fn write(file: &Path, all: &[Entry]) {
    let text: String = all.iter().filter_map(|e| serde_json::to_string(e).ok()).map(|l| l + "\n").collect();
    let tmp = file.with_extension("tmp");
    if std::fs::write(&tmp, text).and_then(|_| std::fs::rename(&tmp, file)).is_err() {
        tracing::warn!(file = %file.display(), "could not write down the programs started");
    }
}

/// When a process began, as the system says. `None` once it is gone.
#[cfg(target_os = "linux")]
fn began(pid: u32) -> Option<String> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // The name in brackets may hold spaces; the start time is the 20th field after it.
    stat.rsplit_once(')')?.1.split_whitespace().nth(19).map(str::to_string)
}
#[cfg(all(unix, not(target_os = "linux")))]
fn began(pid: u32) -> Option<String> {
    let out = std::process::Command::new("/bin/ps")
        .args(["-o", "lstart=", "-p", &pid.to_string()])
        .env_clear()
        .env("LC_ALL", "C")
        .output()
        .ok()?;
    let t = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (out.status.success() && !t.is_empty()).then_some(t)
}
#[cfg(not(unix))]
fn began(_: u32) -> Option<String> {
    None // Windows ends a job's children with it.
}

#[cfg(unix)]
fn end(pid: u32) {
    use rustix::process::{Pid, Signal, kill_process, kill_process_group};
    if let Some(p) = i32::try_from(pid).ok().and_then(Pid::from_raw) {
        // Each was started as the leader of its own group, with whatever it started in turn.
        let _ = kill_process_group(p, Signal::KILL);
        let _ = kill_process(p, Signal::KILL);
    }
}
#[cfg(not(unix))]
fn end(_: u32) {}
