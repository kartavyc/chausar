//! `chausar status`, `logs`, `doctor` and `diagnostics`: looking after an engine from outside it.

use crate::backup;
use crate::daemon::{self, EngineInfo};
use crate::logging::redact;
use crate::sealer::{EngineSealer, Store};
use anyhow::Context;
use chausar_kernel::Sealer;
use serde::Serialize;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub async fn health(url: &str) -> anyhow::Result<Value> {
    let r =
        reqwest::Client::new().get(format!("{url}/health")).timeout(Duration::from_secs(3)).send().await?;
    Ok(r.error_for_status()?.json().await?)
}

/// Where to reach the engine for a client command: an address given on the command line (or in
/// CHAUSAR_URL) wins; otherwise the engine that holds this home says where it listens in
/// engine.json. There is no guessing at a default port: another home's engine would refuse this
/// home's token, and a plain "not running" is clearer than a connection error.
pub fn engine_url(home: &Path, explicit: Option<&str>) -> anyhow::Result<String> {
    if let Some(u) = explicit.map(str::trim).filter(|u| !u.is_empty()) {
        let u = u.trim_end_matches('/');
        return Ok(if u.contains("://") { u.to_string() } else { format!("http://{u}") });
    }
    match daemon::running(home) {
        Some(e) if !e.url.is_empty() => Ok(e.url),
        Some(_) => Err(anyhow::anyhow!(
            "An engine holds {} but has not said where it listens yet. Try again in a moment, or pass --url.",
            home.display()
        )),
        None => Err(anyhow::anyhow!(
            "No Chausar engine is running for {}. Start it with `chausar start`, or pass --url to reach another one.",
            home.display()
        )),
    }
}

/// Call an operation on the engine that owns this home, with its owner token.
pub async fn call(home: &Path, url: &str, op: &str, input: Value) -> anyhow::Result<Value> {
    chausar_kernel::saved_signins::check_indirect(op, &input)?;
    let token = std::fs::read_to_string(home.join("owner.token")).context("no owner token in this home")?;
    let body: Value = reqwest::Client::new()
        .post(format!("{url}/api/op/{op}"))
        .bearer_auth(token.trim())
        .json(&input)
        .timeout(Duration::from_secs(30))
        .send()
        .await?
        .json()
        .await?;
    match body.get("ok") {
        Some(v) => Ok(v.clone()),
        None => Err(anyhow::anyhow!("{}", body.get("error").unwrap_or(&body))),
    }
}

#[cfg(test)]
#[tokio::test]
async fn saved_signins_calls_are_refused_before_reading_an_owner_token() {
    let input = serde_json::json!({"password":"synthetic-marker"});
    for (op, input) in [
        ("browser.saved_signins_create", input.clone()),
        ("tools.call", serde_json::json!({"name":"browser.saved_signins_update", "input":input})),
    ] {
        let err = call(Path::new("no-test-engine-home"), "invalid", op, input).await.unwrap_err();
        assert_eq!(err.downcast::<chausar_kernel::Error>().unwrap().code, chausar_kernel::Code::Denied);
    }
}

#[derive(Serialize)]
pub struct Status {
    pub running: bool,
    pub home: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub engine: Option<EngineInfo>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub health: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub damaged: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub latest_backup: Option<backup::BackupInfo>,
}
pub async fn status(home: &Path) -> Status {
    let engine = daemon::running(home);
    let health = match &engine {
        Some(e) if !e.url.is_empty() => match call(home, &e.url, "system.health", json!({})).await {
            Ok(h) => Some(h),
            Err(err) => Some(json!({ "error": err.to_string() })),
        },
        _ => None,
    };
    Status {
        running: engine.is_some(),
        home: home.display().to_string(),
        engine,
        health,
        damaged: std::fs::read(home.join(backup::DAMAGED)).ok().and_then(|b| serde_json::from_slice(&b).ok()),
        latest_backup: backup::latest(home),
    }
}

pub fn tail(path: &Path, lines: usize) -> anyhow::Result<String> {
    let text = std::fs::read_to_string(path)?;
    let all: Vec<&str> = text.lines().collect();
    Ok(all[all.len().saturating_sub(lines)..].join("\n"))
}
/// Print the last lines of the engine log, then (with `follow`) new lines as they arrive,
/// carrying on across rotation.
pub async fn logs(home: &Path, lines: usize, follow: bool) -> anyhow::Result<()> {
    let path = home.join("logs").join("engine.log");
    if !path.exists() {
        println!("No log yet in {}", path.display());
        return Ok(());
    }
    println!("{}", redact(&tail(&path, lines)?));
    if !follow {
        return Ok(());
    }
    let mut pos = std::fs::metadata(&path)?.len();
    loop {
        tokio::time::sleep(Duration::from_millis(300)).await;
        let len = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        if len < pos {
            pos = 0; // rotated
        }
        if len > pos {
            use std::io::{Read, Seek, SeekFrom};
            let mut f = std::fs::File::open(&path)?;
            f.seek(SeekFrom::Start(pos))?;
            let mut s = String::new();
            f.read_to_string(&mut s)?;
            print!("{}", redact(&s));
            pos = len;
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    Ok,
    Warn,
    Fail,
}
#[derive(Debug, Serialize)]
pub struct Check {
    pub name: &'static str,
    pub level: Level,
    pub found: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fix: Option<String>,
}
fn check(name: &'static str, level: Level, found: impl Into<String>, fix: Option<&str>) -> Check {
    Check { name, level, found: found.into(), fix: fix.map(str::to_string) }
}

#[cfg(unix)]
fn private(path: &Path) -> Option<bool> {
    use std::os::unix::fs::PermissionsExt;
    Some(std::fs::metadata(path).ok()?.permissions().mode() & 0o077 == 0)
}
#[cfg(not(unix))]
fn private(path: &Path) -> Option<bool> {
    path.exists().then_some(true)
}

pub async fn doctor(home: &Path) -> Vec<Check> {
    let mut out = Vec::new();
    // Home folder.
    let probe = home.join(format!(".doctor-{}", std::process::id()));
    out.push(match std::fs::create_dir_all(home).and_then(|_| std::fs::write(&probe, b"x")) {
        Ok(()) => {
            let _ = std::fs::remove_file(&probe);
            check("home", Level::Ok, format!("{} is writable", home.display()), None)
        }
        Err(e) => check(
            "home",
            Level::Fail,
            format!("cannot write to {}: {e}", home.display()),
            Some("Check the folder's permissions, or choose another with --home."),
        ),
    });
    // Engine.
    let engine = daemon::running(home);
    match &engine {
        Some(e) => {
            let h = health(&e.url).await;
            out.push(match h {
                Ok(_) => {
                    let v = &e.version;
                    let same = v == crate::VERSION;
                    check(
                        "engine",
                        if same { Level::Ok } else { Level::Warn },
                        format!("running, process {}, {} , version {v}", e.pid, e.url),
                        (!same).then_some(
                            "Restart the engine so it matches this version: chausar stop && chausar start",
                        ),
                    )
                }
                Err(err) => check(
                    "engine",
                    Level::Fail,
                    format!("holds the home (process {}) but does not answer at {}: {err}", e.pid, e.url),
                    Some("Stop it with `chausar stop` (or end that process) and start it again."),
                ),
            });
        }
        None => out.push(check("engine", Level::Warn, "not running", Some("Start it with `chausar start`."))),
    }
    // Database.
    out.push(match backup::check_database(home) {
        Ok(()) if home.join(backup::DB).exists() => {
            check("database", Level::Ok, "intact (quick check)", None)
        }
        Ok(()) => check("database", Level::Ok, "not created yet", None),
        Err(d) => check(
            "database",
            Level::Fail,
            d.problem,
            Some("Run `chausar restore --latest`, or `chausar recover --fresh`."),
        ),
    });
    // Disk.
    out.push(match daemon::free_space(home) {
        Some(f) if f < daemon::LOW_DISK => check(
            "disk",
            Level::Fail,
            format!("{} MB free", f / 1_000_000),
            Some("Free some space: Chausar stops saving work when the disk is full."),
        ),
        Some(f) if f < 4 * daemon::LOW_DISK => {
            check("disk", Level::Warn, format!("{} MB free", f / 1_000_000), Some("Free some space soon."))
        }
        Some(f) => check("disk", Level::Ok, format!("{} GB free", f / 1_000_000_000), None),
        None => check("disk", Level::Warn, "could not measure free space", None),
    });
    // Key.
    let sealer = EngineSealer::new(home, None);
    let store = sealer.store();
    out.push(match sealer.seal(b"doctor").and_then(|s| sealer.open(&s)) {
        Ok(_) => check(
            "key",
            Level::Ok,
            format!(
                "secrets can be locked and unlocked ({})",
                if store == Store::File { "key file" } else { "system keychain" }
            ),
            None,
        ),
        Err(e) => check(
            "key",
            Level::Fail,
            format!("{e}: {}", e.detail.clone().unwrap_or_default()),
            e.recovery.as_deref(),
        ),
    });
    for (name, file) in [("token file", "owner.token"), ("key file", "engine.key")] {
        let p = home.join(file);
        if p.exists() {
            out.push(match private(&p) {
                Some(true) => check(name, Level::Ok, "readable only by you", None),
                _ => check(
                    name,
                    Level::Fail,
                    format!("{} can be read by others", p.display()),
                    Some("Run: chmod 600 on that file."),
                ),
            });
        }
    }
    // Backups.
    out.push(match backup::latest(home) {
        Some(b) => {
            let age = (chausar_kernel::Clock::System.now() - b.created_at) / chausar_kernel::HOUR;
            check(
                "backup",
                if age > 48 { Level::Warn } else { Level::Ok },
                format!("latest {} hours ago at {}", age, b.dir.display()),
                (age > 48).then_some("Run `chausar backup`."),
            )
        }
        None => check("backup", Level::Warn, "no backups yet", Some("Run `chausar backup`.")),
    });
    out
}

/// A bundle to attach to a bug report: doctor, status, versions and redacted logs. Never the
/// database, the token, the key or the backups.
pub async fn diagnostics(home: &Path, out: Option<PathBuf>) -> anyhow::Result<PathBuf> {
    let at = chausar_kernel::Clock::System.now();
    let path =
        out.unwrap_or_else(|| home.join("diagnostics").join(format!("chausar-diagnostics-{at}.tar.gz")));
    if let Some(p) = path.parent() {
        std::fs::create_dir_all(p)?;
    }
    let file = std::fs::File::create(&path)?;
    let mut tar = tar::Builder::new(flate2::write::GzEncoder::new(file, flate2::Compression::default()));
    let mut add = |name: &str, bytes: &[u8]| -> anyhow::Result<()> {
        let mut h = tar::Header::new_gnu();
        h.set_size(bytes.len() as u64);
        h.set_mode(0o600);
        h.set_mtime((at / 1000) as u64);
        h.set_cksum();
        tar.append_data(&mut h, name, bytes)?;
        Ok(())
    };
    add("doctor.json", &serde_json::to_vec_pretty(&doctor(home).await)?)?;
    add("status.json", redact(&serde_json::to_string_pretty(&status(home).await)?).as_bytes())?;
    add(
        "about.json",
        &serde_json::to_vec_pretty(&json!({
            "version": crate::VERSION,
            "os": std::env::consts::OS,
            "arch": std::env::consts::ARCH,
            "made_at": at,
        }))?,
    )?;
    if let Ok(k) = std::fs::read(home.join("key.json")) {
        add("key.json", &k)?; // store kind and check value only
    }
    let logs = home.join("logs");
    for entry in std::fs::read_dir(&logs).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if let Ok(text) = std::fs::read_to_string(entry.path()) {
            add(&format!("logs/{name}"), redact(&text).as_bytes())?;
        }
    }
    tar.into_inner()?.finish()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn engine_url_follows_the_home_then_the_flag() {
        let dir = std::env::temp_dir().join(format!("chausar-url-{}", chausar_kernel::new_id("t")));
        let home = &Dir(dir);
        // Nothing running: a plain message, not a connection error to some default port.
        let e = engine_url(home.path(), None).unwrap_err().to_string();
        assert!(e.contains("No Chausar engine is running"), "{e}");

        // An engine holds the home and wrote where it listens.
        let held = match daemon::lock(home.path()).unwrap() {
            daemon::Locked::Mine(l) => l,
            daemon::Locked::Theirs(_) => panic!("home already held"),
        };
        let e = engine_url(home.path(), None).unwrap_err().to_string();
        assert!(e.contains("has not said where it listens"), "{e}");
        let info = EngineInfo {
            pid: std::process::id(),
            url: "http://127.0.0.1:48871".into(),
            addr: "127.0.0.1:48871".into(),
            version: "test".into(),
            started_at: 0,
            home: home.path().display().to_string(),
            remote: false,
            openai_compat: None,
            mcp_client: None,
        };
        daemon::write_info(home.path(), &info).unwrap();
        assert_eq!(engine_url(home.path(), None).unwrap(), "http://127.0.0.1:48871");

        // An explicit address wins, with or without a scheme.
        assert_eq!(engine_url(home.path(), Some("127.0.0.1:9")).unwrap(), "http://127.0.0.1:9");
        assert_eq!(engine_url(home.path(), Some("https://x.example/")).unwrap(), "https://x.example");
        drop(held);
    }

    struct Dir(PathBuf);
    impl Dir {
        fn path(&self) -> &Path {
            &self.0
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}
