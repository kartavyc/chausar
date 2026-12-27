//! Local Podman only. Callers never select a program, command, image, mount or runtime option.

use chausar_kernel::{Error, Result};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::io::AsyncReadExt;
use tokio::process::Command;

const OWNER_LABEL: &str = "io.chausar.sandbox";
const OUTPUT_LIMIT: u64 = 64 * 1024;
pub(super) const CPU: &str = "1";
pub(super) const MEMORY: &str = "512m";
pub(super) const PIDS: &str = "128";
pub(super) const WORK: &str = "256m";
pub(super) const TEMP: &str = "64m";

#[derive(Clone)]
pub(super) struct Config {
    pub(super) program: PathBuf,
    pub(super) home: PathBuf,
    pub(super) session: PathBuf,
    pub(super) machine: String,
    pub(super) image: Option<String>,
}

impl Config {
    pub(super) fn local() -> Option<Self> {
        if !cfg!(target_os = "linux") {
            return None;
        }
        fn absolute(var: &str) -> Option<PathBuf> {
            std::env::var_os(var).map(PathBuf::from).filter(|p| p.is_absolute())
        }
        let machine = std::fs::read_to_string("/etc/machine-id").ok()?.trim().to_owned();
        if machine.len() != 32 || !machine.bytes().all(lower_hex) {
            return None;
        }
        Some(Self {
            program: absolute("CHAUSAR_SANDBOX_PODMAN")?,
            home: absolute("HOME")?,
            session: absolute("XDG_RUNTIME_DIR")?,
            machine,
            image: std::env::var("CHAUSAR_SANDBOX_IMAGE")
                .ok()
                .filter(|s| s.strip_prefix("sha256:").is_some_and(image_id)),
        })
    }
    pub(super) fn approval_content(&self) -> String {
        digest(&[
            "rootless-podman-v1",
            self.program.to_string_lossy().as_ref(),
            self.home.to_string_lossy().as_ref(),
            &self.machine,
            self.image.as_deref().unwrap_or_default(),
            CPU,
            MEMORY,
            PIDS,
            WORK,
            TEMP,
        ])
    }
}

fn digest(parts: &[&str]) -> String {
    let mut h = Sha256::new();
    for part in parts {
        h.update(part.len().to_be_bytes());
        h.update(part.as_bytes());
    }
    hex::encode(h.finalize())
}

fn lower_hex(byte: u8) -> bool {
    byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)
}

fn image_id(id: &str) -> bool {
    id.len() == 64 && id.bytes().all(lower_hex)
}

pub(super) fn container_name(id: &str) -> String {
    format!("chausar-{id}")
}

pub(super) fn missing() -> Error {
    Error::missing("podman", "Local sandbox Podman is unavailable.")
        .recovery("Configure rootless Podman and a local sandbox image on the Linux engine host.")
}

fn unavailable(detail: impl std::fmt::Display) -> Error {
    Error::unavailable("The local sandbox runtime could not complete the operation.")
        .recovery("Check rootless Podman and its container storage on the Linux engine host.")
        .detail(detail)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Info {
    host: Host,
    store: Store,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Host {
    cgroup_version: Option<String>,
    cgroup_controllers: Option<Vec<String>>,
    security: Security,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Security {
    rootless: bool,
    seccomp_enabled: Option<bool>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Store {
    graph_root: String,
    run_root: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(super) struct Container {
    #[serde(alias = "ID")]
    pub(super) id: String,
    config: ContainerConfig,
    state: ContainerState,
    mounts: Option<Vec<Mount>>,
}

impl Container {
    pub(super) fn running(&self) -> bool {
        self.state.running
    }

    pub(super) fn check_mounts(&self) -> Result<()> {
        if self.mounts.iter().flatten().any(|mount| {
            mount.kind != "tmpfs" || !matches!(mount.destination.as_str(), "/workspace" | "/tmp")
        }) {
            return Err(unavailable("Podman added a mount outside the sandbox policy"));
        }
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Mount {
    #[serde(rename = "Type")]
    kind: String,
    destination: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct ContainerConfig {
    labels: Option<std::collections::BTreeMap<String, String>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct ContainerState {
    running: bool,
}

pub(super) struct Output {
    pub(super) code: Option<i32>,
    pub(super) stdout: Vec<u8>,
}

#[async_trait::async_trait]
pub(super) trait Runner: Send + Sync {
    async fn run(&self, config: &Config, hooks: &Path, args: &[&str]) -> Result<Output>;
}

pub(super) struct Local;

#[async_trait::async_trait]
impl Runner for Local {
    async fn run(&self, config: &Config, hooks: &Path, args: &[&str]) -> Result<Output> {
        let mut child = Command::new(&config.program)
            .env_clear()
            .env("PATH", "/usr/sbin:/usr/bin:/sbin:/bin")
            .env("HOME", &config.home)
            .env("XDG_RUNTIME_DIR", &config.session)
            .env("LANG", "C")
            .env("CONTAINERS_CONF", "/dev/null")
            .current_dir("/")
            .args(["--remote=false", "--default-mounts-file=/dev/null", "--hooks-dir"])
            .arg(hooks)
            .args(args)
            .stdin(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| missing().detail(e.kind()))?;
        tokio::time::timeout(Duration::from_secs(12), async {
            let mut stdout = Vec::new();
            if let Some(pipe) = child.stdout.take() {
                pipe.take(OUTPUT_LIMIT + 1).read_to_end(&mut stdout).await.map_err(unavailable)?;
            }
            if stdout.len() as u64 > OUTPUT_LIMIT {
                return Err(unavailable("Podman output exceeded its limit"));
            }
            let status = child.wait().await.map_err(unavailable)?;
            Ok(Output { code: status.code(), stdout })
        })
        .await
        .map_err(|_| unavailable("Podman command timed out"))?
    }
}

pub(super) struct Runtime {
    pub(super) config: Config,
    pub(super) runner: Box<dyn Runner>,
}

impl Runtime {
    async fn run(&self, home: &Path, args: &[&str]) -> Result<Output> {
        let hooks = home.join("sandbox-hooks");
        if let Err(e) = std::fs::create_dir(&hooks)
            && e.kind() != std::io::ErrorKind::AlreadyExists
        {
            return Err(unavailable(e.kind()));
        }
        let meta = std::fs::symlink_metadata(&hooks).map_err(|e| unavailable(e.kind()))?;
        if !meta.is_dir() || std::fs::read_dir(&hooks).map_err(|e| unavailable(e.kind()))?.next().is_some() {
            return Err(unavailable("sandbox hooks directory must be an empty directory"));
        }
        self.runner.run(&self.config, &hooks, args).await
    }

    async fn checked(&self, home: &Path, args: &[&str]) -> Result<Vec<u8>> {
        let out = self.run(home, args).await?;
        if out.code == Some(0) {
            Ok(out.stdout)
        } else {
            Err(unavailable(format_args!("Podman {} exited with {:?}", args[0], out.code)))
        }
    }

    pub(super) async fn store(&self, home: &Path, starting: bool) -> Result<String> {
        let out = self.checked(home, &["info", "--format=json"]).await?;
        let info: Info = serde_json::from_slice(&out).map_err(|_| unavailable("invalid Podman info"))?;
        if !info.host.security.rootless
            || !Path::new(&info.store.graph_root).is_absolute()
            || !Path::new(&info.store.run_root).is_absolute()
            || (starting
                && (info.host.security.seccomp_enabled != Some(true)
                    || info.host.cgroup_version.as_deref() != Some("v2")
                    || ["cpu", "memory", "pids"].iter().any(|controller| {
                        !info.host.cgroup_controllers.iter().flatten().any(|c| c.as_str() == *controller)
                    })))
        {
            return Err(Error::unavailable("Podman cannot provide the required sandbox isolation.")
                .recovery("Use local rootless Podman with seccomp and delegated CPU, memory and process limits on cgroup v2."));
        }
        // The run directory can be recreated on reboot. Bind ownership to persistent storage.
        Ok(digest(&[&self.config.machine, &info.store.graph_root]))
    }

    pub(super) async fn inspect(&self, home: &Path, sandbox: &str) -> Result<Option<Container>> {
        let name = container_name(sandbox);
        let found = self.run(home, &["container", "exists", &name]).await?;
        match found.code {
            Some(0) => {}
            Some(1) => return Ok(None),
            _ => return Err(unavailable("Podman could not check whether the container exists")),
        }
        let out = self.checked(home, &["container", "inspect", &name]).await?;
        let mut rows: Vec<Container> =
            serde_json::from_slice(&out).map_err(|_| unavailable("invalid Podman container inspection"))?;
        if rows.len() != 1
            || !image_id(&rows[0].id)
            || rows[0].config.labels.as_ref().and_then(|labels| labels.get(OWNER_LABEL)).map(String::as_str)
                != Some(sandbox)
        {
            return Err(unavailable("Podman container does not match the recorded sandbox"));
        }
        Ok(rows.pop())
    }

    pub(super) async fn create(&self, home: &Path, sandbox: &str, image: &str, seconds: u64) -> Result<()> {
        self.checked(
            home,
            &[
                "create",
                "--name",
                &container_name(sandbox),
                "--label",
                &format!("{OWNER_LABEL}={sandbox}"),
                "--pull=never",
                "--network=none",
                "--no-hosts",
                "--hostname=dev-sandbox",
                "--http-proxy=false",
                "--env-host=false",
                "--userns=nomap",
                "--user=1000:1000",
                "--pid=private",
                "--ipc=private",
                "--uts=private",
                "--cgroupns=private",
                "--cap-drop=ALL",
                "--security-opt=no-new-privileges",
                "--read-only",
                "--read-only-tmpfs=false",
                "--image-volume=ignore",
                "--workdir=/workspace",
                &format!("--tmpfs=/workspace:rw,nosuid,nodev,exec,mode=1777,size={WORK}"),
                &format!("--tmpfs=/tmp:rw,nosuid,nodev,noexec,mode=1777,size={TEMP}"),
                "--shm-size=16m",
                &format!("--cpus={CPU}"),
                &format!("--memory={MEMORY}"),
                &format!("--memory-swap={MEMORY}"),
                &format!("--pids-limit={PIDS}"),
                "--log-driver=none",
                "--no-healthcheck",
                "--restart=no",
                "--stop-timeout=1",
                &format!("--timeout={seconds}"),
                "--entrypoint=/usr/bin/sleep",
                "--",
                image,
                &seconds.to_string(),
            ],
        )
        .await?;
        Ok(())
    }

    pub(super) async fn start(&self, home: &Path, container: &Container) -> Result<()> {
        self.checked(home, &["start", &container.id]).await?;
        Ok(())
    }

    pub(super) async fn remove(&self, home: &Path, sandbox: &str) -> Result<()> {
        if let Some(found) = self.inspect(home, sandbox).await? {
            self.checked(home, &["rm", "--force", "--ignore", "--volumes", &found.id]).await?;
        }
        Ok(())
    }
}
