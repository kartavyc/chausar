//! A child program that speaks JSON, one value per line, on its standard streams.

use crate::runtime::{DispatchGuard, PromptGuard};
use chausar_kernel::approval::native::{NativePermissionDelivery as Delivery, Reply};
use chausar_kernel::{Code, Error, Result};
use serde_json::Value;
use std::collections::VecDeque;
use std::future::poll_fn;
use std::ops::ControlFlow;
use std::path::PathBuf;
use std::pin::Pin;
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, ready};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::process::Command;
use tokio::sync::{mpsc, oneshot};
use tokio_util::sync::CancellationToken;

// What a program learns from Chausar's own environment, shared with every other program Chausar
// starts (MCP servers included).
pub use chausar_kernel::environment::{KNOWN, environment};

/// How to start a program.
#[derive(Debug, Clone, Default)]
pub struct Launch {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    pub cwd: Option<PathBuf>,
    /// `env` is all it knows. Otherwise it also gets the plain things in `KNOWN`.
    pub only_env: bool,
}
impl Launch {
    pub fn new(program: impl Into<PathBuf>, args: &[&str]) -> Self {
        Self {
            program: program.into(),
            args: args.iter().map(|a| a.to_string()).collect(),
            ..Self::default()
        }
    }
    /// A command with a working PATH and nothing of Chausar's own.
    pub fn command(&self) -> Command {
        let mut c = Command::new(&self.program);
        c.args(&self.args).env_clear();
        if !self.only_env {
            c.envs(environment());
        }
        c.env("PATH", crate::paths::joined());
        c.envs(self.env.iter().map(|(k, v)| (k, v)));
        if let Some(d) = &self.cwd {
            c.current_dir(d);
        }
        #[cfg(unix)]
        c.process_group(0);
        c
    }
    /// Run to the end and return what it printed. For `--version` and status commands.
    pub async fn output(&self, limit: Duration) -> Result<(bool, String)> {
        let mut c = self.command();
        c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
        let out = tokio::time::timeout(limit, c.output()).await.map_err(|_| {
            Error::unavailable("A program on this computer took too long to answer.")
                .detail(self.program.display())
        })??;
        let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
        if text.trim().is_empty() {
            text = String::from_utf8_lossy(&out.stderr).into_owned();
        }
        Ok((out.status.success(), text))
    }
}

struct Outgoing {
    line: String,
    guarded: Option<Guarded>,
}

struct Guarded {
    check: DispatchGuard,
    receipt: oneshot::Sender<Result<bool>>,
    permission: Option<Reply>,
}

fn poll_frame(
    input: &mut (impl AsyncWrite + Unpin),
    line: &[u8],
    written: &mut usize,
    cx: &mut Context<'_>,
) -> Poll<ControlFlow<bool>> {
    if *written < line.len() {
        // Hold back the last JSON byte with the newline so that even EOF cannot complete a prefix.
        let tail = line.len() - 2;
        let end = if *written < tail { (*written + 16 * 1024).min(tail) } else { line.len() };
        match ready!(Pin::new(&mut *input).poll_write(cx, &line[*written..end])) {
            Ok(0) | Err(_) => return Poll::Ready(ControlFlow::Break(false)),
            // Record the bytes even if the authorization transaction fails at commit.
            Ok(n) => *written += n,
        }
        if *written < line.len() {
            return Poll::Ready(ControlFlow::Continue(()));
        }
    }
    // Flush in the same attempt as the last write. Some platforms may need another poll.
    Pin::new(input).poll_flush(cx).map(|result| ControlFlow::Break(result.is_ok()))
}

async fn write_guarded(
    input: &mut (impl AsyncWrite + Unpin),
    line: &[u8],
    Guarded { check, mut receipt, mut permission }: Guarded,
    stop: &CancellationToken,
) -> bool {
    let mut written = 0;
    let sent = if receipt.is_closed() || stop.is_cancelled() {
        None
    } else if let Err(error) = permission.as_mut().map_or(Ok(()), Reply::begin) {
        Some(Err(error))
    } else {
        poll_fn(|cx| {
            loop {
                if receipt.poll_closed(cx).is_ready() || stop.is_cancelled() {
                    return Poll::Ready(None);
                }
                let mut attempt = Poll::Pending;
                if let Err(error) = check(&mut || {
                    if !receipt.is_closed() && !stop.is_cancelled() {
                        attempt = poll_frame(input, line, &mut written, cx);
                    }
                }) {
                    return Poll::Ready(Some(Err(error)));
                }
                if attempt.is_pending() && (receipt.is_closed() || stop.is_cancelled()) {
                    return Poll::Ready(None);
                }
                if let ControlFlow::Break(sent) = ready!(attempt) {
                    return Poll::Ready(Some(Ok(sent)));
                }
            }
        })
        .await
    };
    if let Some(permission) = permission {
        if matches!(&sent, Some(Ok(true))) {
            permission.finish(Delivery::Sent);
        } else if written == 0 {
            let cancelled =
                sent.is_none() || matches!(&sent, Some(Err(error)) if error.code == Code::Cancelled);
            permission.finish(if cancelled { Delivery::Cancelled } else { Delivery::Withheld });
        }
        // A partial frame or a failed flush leaves the write-ahead uncertainty in place.
    }
    let open = !stop.is_cancelled()
        && match &sent {
            Some(Ok(sent)) => *sent,
            Some(Err(_)) | None => written == 0,
        };
    if !open {
        // A prefix may already be visible to the child. Further messages would continue its frame.
        stop.cancel();
    }
    if let Some(sent) = sent {
        let _ = receipt.send(sent);
    }
    open
}

async fn write_lines(
    mut input: impl AsyncWrite + Unpin,
    mut lines: mpsc::Receiver<Outgoing>,
    stop: CancellationToken,
    gone: CancellationToken,
) {
    while let Some(Outgoing { mut line, guarded }) = lines.recv().await {
        line.push('\n');
        if let Some(guarded) = guarded {
            if !write_guarded(&mut input, line.as_bytes(), guarded, &stop).await {
                drop(lines);
                // Keep stdin open until the child exits. Some readers treat EOF as a delimiter.
                gone.cancelled().await;
                return;
            }
        } else if input.write_all(line.as_bytes()).await.is_err() || input.flush().await.is_err() {
            break;
        }
    }
    // Dropping `input` closes the program's stdin, which asks well-behaved ones to finish.
}

pub struct Process {
    /// Gone once we have said everything.
    stdin: Mutex<Option<mpsc::Sender<Outgoing>>>,
    #[cfg(unix)]
    id: Option<u32>,
    stop: CancellationToken,
    gone: CancellationToken,
    words: Arc<Mutex<VecDeque<String>>>,
}
impl Process {
    /// Start it. The receiver ends when the program's output does.
    pub fn start(launch: &Launch) -> Result<(Process, mpsc::Receiver<Value>)> {
        let mut child = launch
            .command()
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| match e.kind() {
                std::io::ErrorKind::NotFound => {
                    Error::missing("program", "That program is not on this computer.")
                        .detail(launch.program.display())
                }
                _ => e.into(),
            })?;
        let pipes = (child.stdin.take(), child.stdout.take(), child.stderr.take());
        let (Some(input), Some(output), Some(errors)) = pipes else {
            return Err(Error::internal("child started without pipes"));
        };
        let (stdin, lines) = mpsc::channel::<Outgoing>(256);
        let (out, values) = mpsc::channel::<Value>(1024);
        let (stop, gone) = (CancellationToken::new(), CancellationToken::new());
        let words = Arc::new(Mutex::new(VecDeque::new()));

        tokio::spawn(write_lines(input, lines, stop.clone(), gone.clone()));
        let heard = words.clone();
        tokio::spawn(async move {
            let mut r = BufReader::new(errors).lines();
            while let Ok(Some(l)) = r.next_line().await {
                let mut w = heard.lock().unwrap_or_else(|p| p.into_inner());
                w.push_back(l);
                if w.len() > 20 {
                    w.pop_front();
                }
            }
        });
        tokio::spawn(async move {
            let mut r = BufReader::new(output).lines();
            while let Ok(Some(l)) = r.next_line().await {
                match serde_json::from_str::<Value>(&l) {
                    Ok(v) if v.is_object() => {
                        if out.send(v).await.is_err() {
                            break;
                        }
                    }
                    _ if l.trim().is_empty() => {}
                    _ => tracing::debug!(len = l.len(), "ignored a line that is not a message"),
                }
            }
        });
        let (ask, done) = (stop.clone(), gone.clone());
        #[cfg(unix)]
        let group = child.id();
        #[cfg(unix)]
        if let Some(id) = group {
            crate::started::began_here(id);
        }
        tokio::spawn(async move {
            tokio::select! {
                _ = child.wait() => {}
                _ = ask.cancelled() => {
                    #[cfg(unix)]
                    signal(group, false);
                    if tokio::time::timeout(Duration::from_secs(2), child.wait()).await.is_err() {
                        let _ = child.start_kill();
                        let _ = child.wait().await;
                    }
                }
            }
            // Anything it started and left behind goes too.
            #[cfg(unix)]
            signal(group, true);
            #[cfg(unix)]
            if let Some(id) = group {
                crate::started::ended_here(id);
            }
            done.cancel();
        });
        Ok((
            Process {
                stdin: Mutex::new(Some(stdin)),
                #[cfg(unix)]
                id: group,
                stop,
                gone,
                words,
            },
            values,
        ))
    }
    /// Queue one message. `false` means the program is gone.
    pub async fn send(&self, v: &Value) -> bool {
        self.queue(v, None).await
    }

    pub(crate) async fn send_guarded(&self, v: &Value, guard: Option<&PromptGuard>) -> Result<bool> {
        let Some(guard) = guard else { return Ok(self.send(v).await) };
        let guard = guard.clone();
        self.send_dispatch_guarded(
            v,
            Arc::new(move |dispatch| {
                guard()?;
                dispatch();
                Ok(())
            }),
            None,
        )
        .await
    }

    pub(crate) async fn send_dispatch_guarded(
        &self,
        v: &Value,
        check: DispatchGuard,
        permission: Option<Reply>,
    ) -> Result<bool> {
        let (reply, sent) = oneshot::channel();
        if !self.queue(v, Some(Guarded { check, receipt: reply, permission })).await {
            return Ok(false);
        }
        sent.await.unwrap_or(Ok(false))
    }

    async fn queue(&self, v: &Value, guarded: Option<Guarded>) -> bool {
        let to = self.stdin.lock().unwrap_or_else(|p| p.into_inner()).clone();
        let Some(to) = to.filter(|_| !self.is_gone()) else { return false };
        to.send(Outgoing { line: v.to_string(), guarded }).await.is_ok()
    }
    /// Say nothing more and let it finish by itself. Stopped if it takes longer than `limit`.
    pub async fn finish(&self, limit: Duration) {
        self.stdin.lock().unwrap_or_else(|p| p.into_inner()).take();
        if tokio::time::timeout(limit, self.gone.cancelled()).await.is_err() {
            self.stop_and_wait().await;
        }
    }
    /// Ask it to stop and wait for the child to be reaped.
    pub(crate) async fn stop_and_wait(&self) {
        self.stop();
        self.gone.cancelled().await;
    }
    /// What Ctrl-C does: end the current work in an orderly way. Only on Unix; elsewhere it stops.
    pub fn interrupt(&self) {
        #[cfg(unix)]
        if let Some(pid) =
            self.id.and_then(|i| i32::try_from(i).ok()).and_then(rustix::process::Pid::from_raw)
            && !self.is_gone()
        {
            let _ = rustix::process::kill_process(pid, rustix::process::Signal::INT);
        }
        #[cfg(not(unix))]
        self.stop();
    }
    pub fn stop(&self) {
        self.stop.cancel();
    }
    pub fn is_gone(&self) -> bool {
        self.gone.is_cancelled()
    }
    /// After its output ended: wait a moment for it to be really gone. `false` if it is still alive.
    pub async fn ended(&self) -> bool {
        let gone = tokio::time::timeout(Duration::from_secs(1), self.gone.cancelled()).await.is_ok();
        tokio::time::sleep(Duration::from_millis(30)).await; // its last words travel separately
        gone
    }
    pub fn gone(&self) -> CancellationToken {
        self.gone.clone()
    }
    /// The last things it wrote to stderr, for the log only.
    pub fn last_words(&self) -> String {
        let w = self.words.lock().unwrap_or_else(|p| p.into_inner());
        crate::fault::scrub(&w.iter().cloned().collect::<Vec<_>>().join("\n"))
    }
}
impl Drop for Process {
    fn drop(&mut self) {
        self.stop.cancel();
    }
}

#[cfg(unix)]
fn signal(group: Option<u32>, hard: bool) {
    use rustix::process::{Pid, Signal, kill_process_group};
    let sig = if hard { Signal::KILL } else { Signal::TERM };
    if let Some(pid) = group.and_then(|g| i32::try_from(g).ok()).and_then(Pid::from_raw) {
        let _ = kill_process_group(pid, sig);
    }
}

#[cfg(test)]
mod prompt_tests;
