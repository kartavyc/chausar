//! Wire protocol for the engine operator's remote computer driver.

use super::{Metering, Scope, unavailable};
use chausar_kernel::{Error, Ms, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::{path::PathBuf, process::Stdio, sync::Arc, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::Command,
    sync::Mutex,
};

const WIRE_LIMIT: u64 = 512 * 1024;
pub(super) const FILE_LIMIT: usize = 128 * 1024;

/// A unique durable disk and compute identity. Its owner never changes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Target {
    pub id: String,
    pub workspace_id: String,
    pub scope: Scope,
    pub agent_id: Option<String>,
}

impl Target {
    pub fn disk_id(&self) -> String {
        format!("{}-disk", self.id)
    }

    fn safe(&self) -> bool {
        self.id.starts_with("rcm_")
            && component(&self.id)
            && component(&self.workspace_id)
            && match self.scope {
                Scope::Private => self.agent_id.as_deref().is_some_and(component),
                Scope::Shared => self.agent_id.is_none(),
            }
    }
}

pub(super) fn component(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && !value.starts_with('.')
        && value.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// Root-relative file location. The engine derives the directory from membership.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Location {
    pub directory: String,
    pub path: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "operation", rename_all = "snake_case")]
pub enum Request {
    Start {
        target: Target,
        generation: u64,
        require_existing_disk: bool,
    },
    Stop {
        target: Target,
        generation: u64,
    },
    Inspect {
        target: Target,
    },
    InspectRecovery {
        target: Target,
    },
    Recover {
        target: Target,
        generation: u64,
        recovery_id: String,
        condition: RecoveryCondition,
        action: RecoveryAction,
    },
    EnsureLayout {
        target: Target,
        generation: u64,
        agent_id: String,
    },
    ListFiles {
        target: Target,
        generation: u64,
        location: Location,
    },
    ReadFile {
        target: Target,
        generation: u64,
        location: Location,
    },
    WriteFile {
        target: Target,
        generation: u64,
        location: Location,
        base64: String,
        key: String,
    },
}

impl Request {
    fn target(&self) -> &Target {
        match self {
            Self::Start { target, .. }
            | Self::Stop { target, .. }
            | Self::Inspect { target }
            | Self::InspectRecovery { target }
            | Self::Recover { target, .. }
            | Self::EnsureLayout { target, .. }
            | Self::ListFiles { target, .. }
            | Self::ReadFile { target, .. }
            | Self::WriteFile { target, .. } => target,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Missing,
    Stopped,
    Running,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Status {
    pub phase: Phase,
    /// The most recent applied lifecycle generation, including a stop for an absent machine.
    pub generation: u64,
    pub disk_id: Option<String>,
    pub disk_used_bytes: Option<i64>,
    pub disk_free_bytes: Option<i64>,
    pub active_work: Option<bool>,
    /// Passive observers and background processes have separate bounded grace periods.
    pub passive_view: Option<bool>,
    pub background_work: Option<bool>,
    /// A deliberate, time-limited keep-awake request, in Unix milliseconds.
    pub awake_until: Option<i64>,
}

impl Status {
    pub(super) fn checked(self, target: &Target) -> Result<Self> {
        let disk_ok = match self.phase {
            Phase::Missing => self.disk_id.is_none(),
            Phase::Running | Phase::Stopped => self.disk_id.as_deref() == Some(target.disk_id().as_str()),
        };
        let usage_ok = match (self.disk_used_bytes, self.disk_free_bytes) {
            (None, None) => true,
            (Some(used), Some(free)) => used >= 0 && free >= 0 && self.disk_id.is_some(),
            _ => false,
        };
        if disk_ok && usage_ok { Ok(self) } else { Err(unavailable()) }
    }
}

/// One complete snapshot, held by the provider under the target's immutable owner.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot {
    pub id: String,
    pub saved_at: Ms,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RecoveryAction {
    Repair,
    Restore,
}

/// The provider must compare these values atomically before making any changes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecoveryCondition {
    pub generation: u64,
    pub phase: Phase,
    /// Opaque, stable identity of this disk incarnation, absent only for a missing disk.
    pub disk_revision: Option<String>,
    pub snapshot: Option<Snapshot>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RecoveryStatus {
    pub target: Target,
    pub status: Status,
    pub disk_revision: Option<String>,
    pub repair_supported: bool,
    pub restore_supported: bool,
    pub latest_snapshot: Option<Snapshot>,
    /// Durable proof of the recovery applied at `status.generation`.
    pub applied_recovery_id: Option<String>,
}

impl RecoveryStatus {
    pub(super) fn checked(mut self, target: &Target) -> Result<Self> {
        if self.target != *target
            || self.disk_revision.is_some() != self.status.disk_id.is_some()
            || self.disk_revision.as_deref().is_some_and(|revision| !component(revision))
            || self.latest_snapshot.as_ref().is_some_and(|snapshot| {
                !self.restore_supported || !component(&snapshot.id) || snapshot.saved_at <= 0
            })
            || self.applied_recovery_id.as_deref().is_some_and(|id| !component(id))
        {
            return Err(unavailable());
        }
        self.status = self.status.checked(target)?;
        Ok(self)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "result", rename_all = "snake_case")]
pub enum Response {
    Status { status: Status },
    Recovery { recovery: RecoveryStatus },
    Unsupported,
    RecoveryConflict,
    Ready,
    Files { names: Vec<String> },
    File { base64: String },
    Written,
    NotFound,
}

impl Response {
    pub(super) fn status(self, target: &Target) -> Result<Status> {
        match self {
            Self::Status { status } => status.checked(target),
            _ => Err(unavailable()),
        }
    }
}

/// Configured and trusted by the engine operator. A driver must enforce scoped
/// filesystem access and monotonic lifecycle fencing on the remote side.
#[async_trait::async_trait]
pub trait Provider: Send + Sync {
    fn identity(&self) -> &str;
    fn metering(&self) -> Metering {
        Metering::Unknown
    }
    fn supports_recovery(&self) -> bool {
        false
    }
    async fn call(&self, request: Request) -> Result<Response>;
}

pub struct Backend {
    driver: Arc<dyn Provider>,
    pub(super) gate: Mutex<()>,
}

impl Backend {
    pub fn new(driver: Arc<dyn Provider>) -> Self {
        Self { driver, gate: Mutex::new(()) }
    }

    pub fn identity(&self) -> &str {
        self.driver.identity()
    }

    pub fn metering(&self) -> Metering {
        self.driver.metering()
    }

    pub(super) fn supports_recovery(&self) -> bool {
        self.driver.supports_recovery()
    }

    pub async fn call(&self, request: Request) -> Result<Response> {
        if !request.target().safe() {
            return Err(Error::internal("invalid remote computer target"));
        }
        self.driver.call(request).await
    }
}

pub(super) struct CommandProvider {
    program: PathBuf,
    identity: String,
    metering: Metering,
    recovery: bool,
}

impl CommandProvider {
    pub(super) fn configured() -> Option<Self> {
        let program = PathBuf::from(std::env::var_os("CHAUSAR_REMOTE_COMPUTER_DRIVER")?);
        let identity = std::env::var("CHAUSAR_REMOTE_COMPUTER_BACKEND").ok()?;
        let metering = match std::env::var("CHAUSAR_REMOTE_COMPUTER_METERING").as_deref() {
            Ok("running") => Metering::Running,
            Ok("always") => Metering::Always,
            _ => Metering::Unknown,
        };
        let recovery = std::env::var("CHAUSAR_REMOTE_COMPUTER_RECOVERY").as_deref() == Ok("1");
        (program.is_absolute() && component(&identity)).then_some(Self {
            program,
            identity,
            metering,
            recovery,
        })
    }
}

#[async_trait::async_trait]
impl Provider for CommandProvider {
    fn identity(&self) -> &str {
        &self.identity
    }

    fn metering(&self) -> Metering {
        self.metering
    }

    fn supports_recovery(&self) -> bool {
        self.recovery
    }

    async fn call(&self, request: Request) -> Result<Response> {
        let input = serde_json::to_vec(&serde_json::json!({"version": 1, "request": request}))?;
        let mut child = Command::new(&self.program)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .current_dir(self.program.parent().ok_or_else(unavailable)?)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .map_err(|_| unavailable())?;
        let mut stdin = child.stdin.take().ok_or_else(unavailable)?;
        let stdout = child.stdout.take().ok_or_else(unavailable)?;
        let output = tokio::time::timeout(Duration::from_secs(25), async {
            let write = async {
                stdin.write_all(&input).await.map_err(|_| unavailable())?;
                stdin.shutdown().await.map_err(|_| unavailable())?;
                drop(stdin);
                Ok::<_, Error>(())
            };
            let read = async {
                let mut output = Vec::new();
                stdout.take(WIRE_LIMIT + 1).read_to_end(&mut output).await.map_err(|_| unavailable())?;
                if output.len() as u64 > WIRE_LIMIT {
                    return Err(unavailable());
                }
                Ok(output)
            };
            let (status, ((), output)) =
                tokio::try_join!(async { child.wait().await.map_err(|_| unavailable()) }, async {
                    tokio::try_join!(write, read)
                },)?;
            if !status.success() {
                return Err(unavailable());
            }
            Ok::<_, Error>(output)
        })
        .await
        .map_err(|_| unavailable())??;
        serde_json::from_slice(&output).map_err(|_| unavailable())
    }
}
