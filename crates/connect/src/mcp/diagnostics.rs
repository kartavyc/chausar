//! Project stderr onto a fixed set of hints. Even a line without a known key may
//! contain a login URL, an encoded secret, a command line, or private file data.

use chausar_kernel::{Code, Error};
use serde_json::json;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::task::JoinHandle;

#[derive(Clone, Copy)]
pub(super) enum Failure {
    Missing,
    Spawn,
    Permission,
    Integrity,
    Exited,
    Handshake,
    Silent,
    Tools,
    ToolsSilent,
    Routing,
    Previous,
}

impl Failure {
    const ALL: [Self; 11] = [
        Self::Missing,
        Self::Spawn,
        Self::Permission,
        Self::Integrity,
        Self::Exited,
        Self::Handshake,
        Self::Silent,
        Self::Tools,
        Self::ToolsSilent,
        Self::Routing,
        Self::Previous,
    ];

    pub(super) fn known(message: &str) -> bool {
        Self::ALL.iter().any(|reason| reason.error().message == message)
    }

    pub(super) fn error(self) -> Error {
        let code = match self {
            Self::Missing => Code::Missing,
            Self::Silent | Self::ToolsSilent => Code::Timeout,
            Self::Routing => Code::InvalidInput,
            _ => Code::Unavailable,
        };
        let error = Error::new(
            code,
            match self {
                Self::Missing => "The tool server program could not be found.",
                Self::Integrity => "The installed tool server program is missing or has changed.",
                Self::Permission => "This computer denied permission to start the tool server.",
                Self::Spawn => "The tool server program could not be started.",
                Self::Exited => "The tool server closed its connection before answering.",
                Self::Handshake => "The tool server did not complete the MCP startup exchange.",
                Self::Silent => "The tool server did not answer the MCP startup request within 30 seconds.",
                Self::Tools => "The tool server connected but could not list its tools.",
                Self::ToolsSilent => "The tool server connected but did not list its tools in time.",
                Self::Routing => "This tool declares invalid routing headers.",
                Self::Previous => "The tool server failed its last check.",
            },
        )
        .recovery(match self {
            Self::Integrity => "Review the tool server and its replacement program again.",
            Self::Permission => "Check whether you can run this program and open its working folder.",
            Self::Missing | Self::Spawn => "Check the installation, program permissions and working folder.",
            Self::Exited | Self::Handshake | Self::Silent => {
                "Check that the program is set up as an MCP server using standard input and output."
            }
            Self::Tools | Self::ToolsSilent | Self::Routing | Self::Previous => {
                "Check the tool server's setup and try again in Connections."
            }
        });
        if matches!(self, Self::Missing) { error.data(json!({"need": "program"})) } else { error }
    }
}

pub(super) fn forbidden() -> Error {
    Error::new(Code::Denied, "The tool server refused access to this account.")
        .recovery("Check which account has access with the server owner, then retry the check.")
}

// Only recognized diagnostics may cross the storage boundary, including on
// reads from older engines. A server response is never a diagnosis.
pub(super) fn remote_message(title: &str, message: &str) -> String {
    if [
        format!("Could not reach {title}."),
        format!("{title} did not start within 30 seconds."),
        format!("{title} needs you to sign in."),
        format!("The sign-in to {title} has expired."),
        format!("{title} could not refresh the sign-in."),
        forbidden().message,
        Failure::Tools.error().message,
        Failure::ToolsSilent.error().message,
        Failure::Routing.error().message,
        "Use Streamable HTTP for tools that require routing headers.".to_owned(),
    ]
    .iter()
    .any(|known| known == message)
    {
        message.to_owned()
    } else {
        Failure::Previous.error().message
    }
}

struct Hint {
    markers: &'static [&'static [u8]],
    message: &'static str,
}

const HINTS: &[Hint] = &[
    Hint {
        markers: &[b"ModuleNotFoundError:", b"ERR_MODULE_NOT_FOUND", b"Cannot find module"],
        message: "The program reported a missing dependency.",
    },
    Hint {
        markers: &[b"PermissionError:", b"EACCES", b"Permission denied"],
        message: "The program reported a permission problem.",
    },
    Hint {
        markers: &[b"FileNotFoundError:", b"ENOENT", b"No such file or directory"],
        message: "The program reported a missing file.",
    },
    Hint {
        markers: &[b"EADDRINUSE", b"Address already in use"],
        message: "The program reported that an address is already in use.",
    },
];

#[derive(Default)]
struct Summary {
    wrote: bool,
    hints: [bool; HINTS.len()],
}

#[derive(Default)]
pub(super) struct Output {
    summary: Arc<Mutex<Option<Summary>>>,
    reader: Option<JoinHandle<()>>,
}

impl Output {
    pub(super) fn read(&mut self, mut stderr: impl AsyncRead + Unpin + Send + 'static) {
        const CHUNK: usize = 4096;
        const OVERLAP: usize = 32;
        const SCAN_LIMIT: usize = 64 * 1024;
        *self.summary.lock().unwrap_or_else(|p| p.into_inner()) = Some(Summary::default());
        let summary = self.summary.clone();
        self.reader = Some(tokio::spawn(async move {
            // Keep enough overlap for a marker split across reads. A server can
            // write arbitrary bytes, including a stream without any newlines.
            let mut bytes = [0; CHUNK + OVERLAP];
            let mut kept = 0;
            let mut remaining = SCAN_LIMIT;
            while let Ok(n @ 1..) = stderr.read(&mut bytes[kept..kept + CHUNK]).await {
                if remaining == 0 {
                    continue;
                }
                let scanned = n.min(remaining);
                remaining -= scanned;
                let len = kept + scanned;
                let mut captured = summary.lock().unwrap_or_else(|p| p.into_inner());
                let Some(summary) = captured.as_mut() else {
                    remaining = 0;
                    continue;
                };
                summary.wrote = true;
                for (hint, seen) in HINTS.iter().zip(&mut summary.hints) {
                    if !*seen {
                        *seen = hint
                            .markers
                            .iter()
                            .any(|marker| bytes[..len].windows(marker.len()).any(|piece| piece == *marker));
                    }
                }
                kept = len.min(OVERLAP);
                bytes.copy_within(len - kept..len, 0);
            }
        }));
    }

    pub(super) fn summary(&self) -> Vec<String> {
        let captured = self.summary.lock().unwrap_or_else(|p| p.into_inner());
        let Some(summary) = captured.as_ref() else { return Vec::new() };
        let mut lines: Vec<_> = HINTS
            .iter()
            .zip(summary.hints)
            .filter(|(_, seen)| *seen)
            .map(|(hint, _)| hint.message.to_string())
            .collect();
        if lines.is_empty() {
            lines.push(if summary.wrote {
                "The program wrote to its error output.".into()
            } else {
                "The program produced no error output during startup.".into()
            });
        }
        lines
    }

    pub(super) fn ready(&mut self) {
        // The pipe must still be drained. Later writes do not describe startup.
        *self.summary.lock().unwrap_or_else(|p| p.into_inner()) = None;
    }

    pub(super) async fn settle(&mut self) {
        if self.summary.lock().unwrap_or_else(|p| p.into_inner()).is_none() {
            return;
        }
        if let Some(reader) = &mut self.reader {
            // A process that just closed stdout may still be finishing a write.
            // A descendant may keep the pipe open, so wait only briefly.
            let _ = tokio::time::timeout(Duration::from_millis(200), reader).await;
        }
    }
}

impl Drop for Output {
    fn drop(&mut self) {
        if let Some(reader) = &self.reader {
            reader.abort();
        }
    }
}
