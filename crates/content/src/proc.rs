//! Starting and ending helper programs. A helper must never outlive the work that asked for it,
//! however that work ends: finished, cancelled, out of time, dropped, or the whole engine killed
//! outright (a crash, a force quit, `kill -9`), which runs no code at all.
//!
//! On Unix each helper joins a process group of its own, led by a small watcher. The watcher holds
//! the read end of a pipe whose write end only the engine has. When the engine lets go of it, in any
//! way, the operating system closes the pipe, and the watcher kills its whole group: the helper and
//! anything the helper started. Letting go is also how a normal end, a cancel or a time-out ends the
//! group, so there is one way down. A helper that is killed first leaves the watcher to exit with it.
//!
//! Where there are no process groups (Windows) only the helper itself is killed when its handle is
//! dropped, and a killed engine leaves it running.

use crate::helper::Prepared;
use chausar_kernel::{Code, Error, Result};
use std::process::Stdio;
use std::time::Duration;
use tokio::process::Child;

/// Longest any helper may run unless its caller says otherwise.
pub const LIMIT: Duration = Duration::from_secs(20 * 60);
/// For a quick look at a file (`ffprobe`, `-version`).
pub const LOOK: Duration = Duration::from_secs(60);

/// A helper that is running. Dropping it ends the helper and everything it started.
pub struct Running {
    pub child: Child,
    #[cfg(unix)]
    watch: Option<Watch>,
}

#[cfg(unix)]
struct Watch {
    leader: Child,
    /// Closing this is the signal.
    pipe: Option<tokio::process::ChildStdin>,
}

#[cfg(unix)]
impl Watch {
    /// The leader of a new group, waiting on the pipe. `tag` shows in the process list.
    fn start() -> std::io::Result<Watch> {
        let mut c = tokio::process::Command::new("/bin/sh");
        c.args(["-c", "cat >/dev/null; kill -KILL -- -$$", "chausar-watch", &std::process::id().to_string()])
            .process_group(0)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            // Killing the leader first would leave the group alone; it is ended through the pipe.
            .kill_on_drop(false);
        let mut leader = c.spawn()?;
        let pipe = leader.stdin.take();
        Ok(Watch { leader, pipe })
    }
    fn group(&self) -> Option<i32> {
        self.leader.id().map(|p| p as i32)
    }
    fn release(&mut self) {
        self.pipe.take();
    }
}

#[cfg(unix)]
fn spawn(mut cmd: tokio::process::Command) -> std::io::Result<Running> {
    let mut watch = Watch::start()?;
    if let Some(group) = watch.group() {
        cmd.process_group(group);
    }
    match cmd.spawn() {
        Ok(child) => Ok(Running { child, watch: Some(watch) }),
        Err(e) => {
            watch.release();
            Err(e)
        }
    }
}
#[cfg(not(unix))]
fn spawn(mut cmd: tokio::process::Command) -> std::io::Result<Running> {
    cmd.spawn().map(|child| Running { child })
}

impl Running {
    /// Start the helper with no input, and its output and errors piped to the caller.
    pub fn start(p: &Prepared) -> Result<Running> {
        let gone =
            |e: std::io::Error| Error::missing("helper", "Could not start the helper program.").detail(e);
        let mut cmd = p.tokio();
        cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
        spawn(cmd).map_err(gone)
    }

    /// End the helper and its group now, and wait until they are gone.
    pub async fn stop(mut self) {
        let _ = self.child.start_kill();
        #[cfg(unix)]
        if let Some(w) = self.watch.as_mut() {
            w.release();
            let _ = w.leader.wait().await;
        }
        let _ = self.child.wait().await;
    }

    /// The helper has ended by itself: take the group down with it.
    pub fn finished(&mut self) {
        #[cfg(unix)]
        if let Some(w) = self.watch.as_mut() {
            w.release();
        }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        // `kill_on_drop` ends the helper at once; the group follows when the pipe closes.
        #[cfg(unix)]
        if let Some(w) = self.watch.as_mut() {
            w.release();
        }
    }
}

/// What to say when a helper ran out of time.
pub fn too_long(limit: Duration) -> Error {
    Error::new(Code::Timeout, "The video program took too long, so Chausar stopped it.")
        .recovery("Try a shorter video, or try again when the computer is less busy.")
        .detail(format!("no result after {} seconds", limit.as_secs()))
}

/// How long a render segment may take: a generous multiple of its length, never under the default.
pub fn render_limit(span_ms: i64) -> Duration {
    let secs = (span_ms.max(0) as u64 / 1000).saturating_mul(30);
    Duration::from_secs(secs).clamp(LIMIT, Duration::from_secs(6 * 3600))
}

/// Run a short helper to the end on this thread, giving up after `limit`. For a quick look at a tool.
pub fn output_blocking(p: &Prepared, limit: Duration) -> Option<std::process::Output> {
    use std::io::Read;
    let mut cmd = p.std();
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
    let mut child = cmd.spawn().ok()?;
    let mut out = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut v = Vec::new();
        let _ = out.read_to_end(&mut v);
        v
    });
    let end = std::time::Instant::now() + limit;
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) if std::time::Instant::now() < end => std::thread::sleep(Duration::from_millis(15)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = reader.join();
                return None;
            }
        }
    };
    Some(std::process::Output { status, stdout: reader.join().unwrap_or_default(), stderr: vec![] })
}
