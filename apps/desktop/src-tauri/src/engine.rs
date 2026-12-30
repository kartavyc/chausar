//! The engine is a separate process (the `chausar` sidecar bundled next to this app). The shell
//! attaches to one already running for the home, or starts it detached, so work carries on when
//! windows close and even after the app quits (if the person chooses). A supervisor restarts it if
//! it dies and replaces it when its version differs from the bundled one.

mod listener;
pub(crate) mod local_engines;
mod quit;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Conn {
    pub url: String,
    /// The owner token. Given to the app's own pages through the `engine` command only; never put in
    /// a URL, a log or local storage.
    pub token: String,
    pub version: String,
    pub pid: u32,
}

pub enum Problem {
    /// Exit 4: the data file is damaged; a person must choose what to do.
    Damaged,
    Other(&'static str),
}

pub struct Engine {
    pub home: PathBuf,
    pub bin: PathBuf,
    /// The app's own pages, which the engine serves to a paired phone or browser.
    ui: Option<PathBuf>,
    /// Read once: the app on disk may be replaced by a later build while this one runs.
    version: OnceLock<String>,
    conn: Mutex<Option<Arc<Conn>>>,
    // A supervisor round must not restart the engine during a quit decision.
    lifecycle: Mutex<()>,
    pub(crate) saved_signins: crate::saved_signins::Sessions,
    /// Set when the person chose to stop the engine: the supervisor then leaves it stopped.
    pub stopping: std::sync::atomic::AtomicBool,
}

fn default_home() -> PathBuf {
    if let Some(h) = std::env::var_os("CHAUSAR_HOME") {
        return PathBuf::from(h);
    }
    let user = std::env::home_dir().unwrap_or_default();
    if cfg!(target_os = "macos") {
        user.join("Library/Application Support/Chausar")
    } else if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA").map_or(user.join("AppData/Local"), PathBuf::from).join("Chausar")
    } else {
        std::env::var_os("XDG_DATA_HOME").map_or(user.join(".local/share"), PathBuf::from).join("chausar")
    }
}
/// The sidecar sits next to the app's own executable (Tauri's `externalBin`).
fn sidecar() -> PathBuf {
    if let Some(p) = std::env::var_os("CHAUSAR_BIN") {
        return PathBuf::from(p);
    }
    let exe = std::env::current_exe().unwrap_or_default();
    let dir = exe.parent().map(PathBuf::from).unwrap_or_default();
    dir.join(if cfg!(windows) { "chausar.exe" } else { "chausar" })
}

/// Where Tauri puts `bundle.resources` for an app whose executable is in `dir`: in the bundle on
/// macOS, beside the executable on Windows, under `lib` on Linux.
fn pages(dir: &Path) -> Option<PathBuf> {
    ["../Resources/ui", "ui", "../lib/Chausar/ui"]
        .iter()
        .map(|p| dir.join(p))
        .find(|p| p.join("index.html").is_file())
        .and_then(|p| p.canonicalize().ok())
}

impl Engine {
    pub fn new() -> Self {
        let exe = std::env::current_exe().unwrap_or_default();
        Self {
            home: default_home(),
            bin: sidecar(),
            ui: exe.parent().and_then(pages),
            version: OnceLock::new(),
            conn: Mutex::new(None),
            lifecycle: Mutex::new(()),
            saved_signins: Default::default(),
            stopping: Default::default(),
        }
    }
    fn cmd(&self) -> Command {
        self.cmd_for(&self.home)
    }
    fn cmd_for(&self, home: &Path) -> Command {
        let mut c = crate::rendering::external(&self.bin);
        c.arg("--home").arg(home);
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut c, 0x0800_0000);
        c
    }
    pub fn bundled_version(&self) -> Option<String> {
        if let Some(version) = self.version.get() {
            return Some(version.clone());
        }
        // A transient launch failure must not seal an unknown version into this process.
        let out = crate::rendering::external(&self.bin).arg("--version").output().ok()?;
        if !out.status.success() {
            return None;
        }
        let version = String::from_utf8(out.stdout).ok()?.split_whitespace().nth(1)?.to_owned();
        Some(self.version.get_or_init(|| version).clone())
    }
    fn status(&self) -> Option<Value> {
        let out = self.cmd().args(["status", "--json"]).output().ok()?;
        serde_json::from_slice(&out.stdout).ok()
    }
    fn read_conn(&self) -> Option<Conn> {
        let s = self.status()?;
        if s["running"] != true {
            return None;
        }
        let e = &s["engine"];
        let token = std::fs::read_to_string(self.home.join("owner.token")).ok()?.trim().to_string();
        Some(Conn {
            url: e["url"].as_str()?.to_string(),
            token,
            version: e["version"].as_str().unwrap_or("").to_string(),
            pid: e["pid"].as_u64().unwrap_or(0) as u32,
        })
    }
    fn start(&self) -> Result<(), Problem> {
        let first = std::env::var("CHAUSAR_ADDR").unwrap_or_else(|_| "127.0.0.1:4680".into());
        for addr in [first.as_str(), "127.0.0.1:0"] {
            let mut c = self.cmd();
            c.args(["start", "--addr", addr]);
            if let Some(ui) = &self.ui {
                c.arg("--ui").arg(ui);
            }
            match quiet_status(&mut c).map_err(|_| Problem::Other("Could not open the engine."))?.code() {
                Some(0) => return Ok(()),
                Some(4) => return Err(Problem::Damaged),
                _ if addr.ends_with(":0") => return Err(Problem::Other("Could not start the engine.")),
                _ => {} // the usual port is taken: let the system choose one
            }
        }
        Ok(())
    }
    pub fn disconnect(&self) {
        self.stopping.store(true, std::sync::atomic::Ordering::SeqCst);
        self.saved_signins.disconnect();
        self.set_connection(None);
    }
    /// The engine we know still answers on its own address, as the same build. One local request,
    /// where asking `chausar status` would start a process every round.
    fn answers(&self, c: &Conn) -> bool {
        let agent =
            ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(2))).build().new_agent();
        let Ok(mut r) = agent.get(format!("{}/health", c.url)).call() else { return false };
        let Ok(h) = r.body_mut().read_json::<Value>() else { return false };
        h["ok"] == true && h["version"].as_str() == Some(c.version.as_str())
    }
    /// Attach, or start, or replace an engine of another version. Returns the connection when it
    /// changed.
    pub fn ensure(&self) -> Result<Option<Conn>, Problem> {
        let Ok(_round) = self.lifecycle.try_lock() else { return Ok(None) };
        if self.stopping.load(std::sync::atomic::Ordering::SeqCst) {
            return Ok(None);
        }
        // Its version was checked when we attached; while it answers, nothing else needs asking.
        if let Some(c) = self.conn() {
            if self.answers(&c) {
                return Ok(None);
            }
            // The supervisor also polls health after a failed restart. Forget the
            // previous address before any command can fail or block.
            self.set_connection(None);
        }
        let mut current = self.read_conn();
        let bundled = self.bundled_version();
        let mismatch = |c: &Conn| bundled.as_deref() != Some(c.version.as_str());
        if current.as_ref().is_some_and(mismatch) && bundled.is_some() {
            // The old engine may still be draining jobs. A failed stop is not permission
            // to start a second copy or use an incompatible one while we wait.
            let stop = self.cmd().args(["stop", "--wait", "30"]).output();
            if !stop.is_ok_and(|out| out.status.success()) {
                return Err(Problem::Other("Waiting for the previous version of Chausar to finish."));
            }
            current = None;
        }
        if current.is_none() && !self.stopping.load(std::sync::atomic::Ordering::SeqCst) {
            self.start()?;
            current = self.read_conn();
        }
        // The CLI may return success for an existing process, including one that won
        // a concurrent start. Check what is actually listening before sharing a token.
        if current.as_ref().is_some_and(|c| mismatch(c) || !self.answers(c)) {
            return Err(Problem::Other("Could not verify that the running version matches this app."));
        }
        let mut g = self.conn.lock().unwrap_or_else(|p| p.into_inner());
        if self.stopping.load(std::sync::atomic::Ordering::SeqCst) {
            self.saved_signins.retire();
            *g = None;
            return Ok(None);
        }
        if g.as_deref() != current.as_ref() {
            self.saved_signins.retire();
            *g = current.clone().map(Arc::new);
            return Ok(current);
        }
        Ok(None)
    }
    pub(crate) fn set_connection(&self, conn: Option<Conn>) {
        let mut current = self.conn.lock().unwrap_or_else(|p| p.into_inner());
        self.saved_signins.retire();
        *current = conn.map(Arc::new);
    }

    pub fn conn(&self) -> Option<Conn> {
        self.connection().as_deref().cloned()
    }

    pub(crate) fn connection(&self) -> Option<Arc<Conn>> {
        self.conn.lock().unwrap_or_else(|p| p.into_inner()).clone()
    }

    // A reattach can have identical connection details. Its lifetime still starts afresh.
    // Only short local work belongs under this lock.
    pub(crate) fn while_connected<T>(&self, conn: &Arc<Conn>, work: impl FnOnce() -> T) -> Option<T> {
        let current = self.conn.lock().unwrap_or_else(|p| p.into_inner());
        current
            .as_ref()
            .filter(|current| {
                Arc::ptr_eq(current, conn) && !self.stopping.load(std::sync::atomic::Ordering::SeqCst)
            })
            .map(|_| work())
    }
    pub fn call(&self, op: &str, input: Value) -> Option<Value> {
        self.call_in(op, input, None)
    }
    /// The same call in one workspace; `None` is the default one.
    pub fn call_in(&self, op: &str, input: Value, workspace: Option<&str>) -> Option<Value> {
        Self::request(&self.conn()?, op, input, workspace)
    }
    /// Use the connection that produced the reviewed row. Never follow a
    /// reconnect to another instance, even if the workspace name matches.
    pub(crate) fn call_on(
        &self,
        c: &Arc<Conn>,
        op: &str,
        input: Value,
        workspace: Option<&str>,
    ) -> Option<Value> {
        self.while_connected(c, || ())?;
        Self::request(c, op, input, workspace)
    }
    fn request(c: &Conn, op: &str, input: Value, workspace: Option<&str>) -> Option<Value> {
        let agent =
            ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(5))).build().new_agent();
        let mut req = agent
            .post(format!("{}/api/op/{op}", c.url))
            .header("authorization", format!("Bearer {}", c.token));
        if let Some(w) = workspace {
            req = req.header("x-chausar-workspace", w);
        }
        let mut r = req.send_json(input).ok()?;
        let v: Value = r.body_mut().read_json().ok()?;
        v.get("ok").cloned()
    }
    pub fn check_database(&self) -> Option<i32> {
        quiet_status(self.cmd().arg("database-check")).ok()?.code()
    }

    pub fn recover_database(&self, restore: bool) -> Option<i32> {
        let args = if restore { ["restore", "--latest"] } else { ["recover", "--fresh"] };
        quiet_status(self.cmd().args(args).arg("--if-damaged")).ok()?.code()
    }
}

// Startup and recovery can print private paths and arbitrary SQLite diagnostics.
// Only the sidecar's exit status is part of the native recovery interface.
fn quiet_status(cmd: &mut Command) -> std::io::Result<ExitStatus> {
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_engine_is_given_the_apps_own_pages() {
        let t = std::env::temp_dir().join(format!("chausar-pages-{}", std::process::id()));
        for (exe, ui) in
            [("a/Contents/MacOS", "a/Contents/Resources/ui"), ("b", "b/ui"), ("c/bin", "c/lib/Chausar/ui")]
        {
            std::fs::create_dir_all(t.join(exe)).unwrap();
            assert_eq!(pages(&t.join(exe)), None, "a folder that is not there is not served");
            std::fs::create_dir_all(t.join(ui)).unwrap();
            assert_eq!(pages(&t.join(exe)), None, "nor one without a page");
            std::fs::write(t.join(ui).join("index.html"), "x").unwrap();
            assert_eq!(pages(&t.join(exe)), Some(t.join(ui).canonicalize().unwrap()));
        }
        std::fs::remove_dir_all(&t).unwrap();
    }

    /// A stand-in engine: `/health` answers on a port of its own until it is dropped.
    #[cfg(unix)]
    struct Stub {
        url: String,
        done: std::sync::Arc<std::sync::atomic::AtomicBool>,
    }
    #[cfg(unix)]
    impl Stub {
        fn new(version: &'static str) -> Self {
            use std::io::{Read, Write};
            let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            l.set_nonblocking(true).unwrap();
            let url = format!("http://{}", l.local_addr().unwrap());
            let done = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            let d = done.clone();
            std::thread::spawn(move || {
                while !d.load(std::sync::atomic::Ordering::SeqCst) {
                    match l.accept() {
                        Ok((mut s, _)) => {
                            s.set_nonblocking(false).unwrap();
                            let mut buf = [0u8; 1024];
                            let _ = s.read(&mut buf);
                            let body = format!(r#"{{"ok":true,"version":"{version}"}}"#);
                            let _ = write!(
                                s,
                                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                                body.len()
                            );
                        }
                        Err(_) => std::thread::sleep(Duration::from_millis(5)),
                    }
                }
            });
            Self { url, done }
        }
    }
    #[cfg(unix)]
    impl Drop for Stub {
        fn drop(&mut self) {
            self.done.store(true, std::sync::atomic::Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(30)); // the listener closes with its thread
        }
    }

    /// A `chausar` that writes down every time it is started and says no engine is running.
    #[cfg(unix)]
    fn counting_bin(t: &Path) -> (PathBuf, PathBuf) {
        std::fs::create_dir_all(t).unwrap();
        let (bin, log) = (t.join("chausar"), t.join("started.log"));
        std::fs::write(
            &bin,
            format!(
                "#!/bin/sh\necho \"$3\" >> '{}'\ncase \"$3\" in status) echo '{{\"running\":false}}';; esac\n",
                log.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&bin, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        (bin, log)
    }

    #[cfg(unix)]
    #[test]
    fn an_engine_that_answers_is_not_asked_through_a_new_process() {
        let t = std::env::temp_dir().join(format!("chausar-quiet-{}", std::process::id()));
        let (bin, log) = counting_bin(&t);
        let stub = Stub::new("0.1.0+a");
        let e = Engine { bin, home: t.clone(), ..Engine::new() };
        let known = Conn { url: stub.url.clone(), token: "t".into(), version: "0.1.0+a".into(), pid: 1 };
        e.set_connection(Some(known.clone()));
        for _ in 0..20 {
            assert!(matches!(e.ensure(), Ok(None)));
        }
        assert!(!log.exists(), "no process was started while the engine answered");
        assert_eq!(e.conn(), Some(known));
        std::fs::remove_dir_all(&t).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn an_engine_that_stops_answering_or_is_another_build_is_noticed_in_the_same_round() {
        let t = std::env::temp_dir().join(format!("chausar-dead-{}", std::process::id()));
        let (bin, log) = counting_bin(&t);
        let e = Engine { bin, home: t.clone(), ..Engine::new() };
        let stub = Stub::new("0.1.0+a");
        e.set_connection(Some(Conn {
            url: stub.url.clone(),
            token: "t".into(),
            version: "0.1.0+a".into(),
            pid: 1,
        }));
        drop(stub);
        let _ = e.ensure();
        let asked = std::fs::read_to_string(&log).unwrap();
        assert!(asked.lines().any(|l| l == "status") && asked.lines().any(|l| l == "start"), "{asked}");
        assert_eq!(e.conn(), None, "the dead engine is forgotten");

        std::fs::remove_file(&log).unwrap();
        let other = Stub::new("0.1.0+b");
        e.set_connection(Some(Conn {
            url: other.url.clone(),
            token: "t".into(),
            version: "0.1.0+a".into(),
            pid: 1,
        }));
        let _ = e.ensure();
        assert!(
            std::fs::read_to_string(&log).unwrap().lines().any(|l| l == "status"),
            "another build is looked at"
        );
        std::fs::remove_dir_all(&t).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn damaged_start_waits_for_retry_without_switching_ports_or_running_recovery() {
        let home = std::env::temp_dir().join(format!("chausar-damaged-{}", std::process::id()));
        let (bin, log) = counting_bin(&home);
        std::fs::write(
            &bin,
            r#"#!/bin/sh
echo "$3" >> "$2/started.log"
echo "synthetic private detail: $2" >&2
exit 4
"#,
        )
        .unwrap();
        let engine = Engine { home: home.clone(), bin, ..Engine::new() };
        assert!(matches!(engine.start(), Err(Problem::Damaged)));
        assert_eq!(std::fs::read_to_string(&log).unwrap(), "start\n");
        assert!(matches!(engine.start(), Err(Problem::Damaged)));
        assert_eq!(std::fs::read_to_string(&log).unwrap(), "start\nstart\n");
        assert!(engine.conn().is_none());
        std::fs::remove_dir_all(home).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn the_native_check_never_runs_recovery_and_replacement_always_rechecks() {
        let home = std::env::temp_dir().join(format!("chausar-inspect-{}", std::process::id()));
        let (bin, log) = counting_bin(&home);
        std::fs::write(
            &bin,
            r#"#!/bin/sh
echo "$3 $4 $5" >> "$2/started.log"
echo "synthetic private content"
echo "synthetic private error" >&2
exit 3
"#,
        )
        .unwrap();
        let engine = Engine { home: home.clone(), bin, ..Engine::new() };
        assert_eq!(engine.check_database(), Some(3));
        assert_eq!(std::fs::read_to_string(&log).unwrap().trim(), "database-check");
        assert_eq!(engine.recover_database(true), Some(3));
        assert_eq!(engine.recover_database(false), Some(3));
        assert_eq!(
            std::fs::read_to_string(log).unwrap().lines().map(str::trim).collect::<Vec<_>>(),
            ["database-check", "restore --latest --if-damaged", "recover --fresh --if-damaged"]
        );
        std::fs::remove_dir_all(home).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_failed_restart_drops_the_unverified_address() {
        let home = std::env::temp_dir().join(format!("chausar-busy-{}", std::process::id()));
        let (bin, _) = counting_bin(&home);
        std::fs::write(&bin, "#!/bin/sh\nexit 1\n").unwrap();
        let engine = Engine { home: home.clone(), bin, ..Engine::new() };
        let other = Stub::new("other");
        engine.set_connection(Some(Conn {
            url: other.url.clone(),
            token: "t".into(),
            version: "expected".into(),
            pid: 1,
        }));
        assert!(matches!(engine.ensure(), Err(Problem::Other(_))));
        assert_eq!(engine.conn(), None);
        std::fs::remove_dir_all(home).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn neither_a_failed_stop_nor_a_successful_start_can_attach_the_wrong_version() {
        use std::os::unix::fs::PermissionsExt;
        let home = std::env::temp_dir().join(format!("chausar-handoff-{}", std::process::id()));
        std::fs::create_dir_all(&home).unwrap();
        let bin = home.join("chausar");
        let other = Stub::new("old");
        let expected = Stub::new("new");
        std::fs::write(home.join("owner.token"), "test").unwrap();
        std::fs::write(home.join("url"), &other.url).unwrap();
        std::fs::write(
            &bin,
            r#"#!/bin/sh
if [ "$1" = --version ]; then echo "chausar new"; exit 0; fi
cd "$2" || exit 1
echo "$3" >> commands
case "$3" in
    status)
        version=old
        if [ -f ready ]; then version=new; fi
        echo '{"running":true,"engine":{"version":"'"$version"'","url":"'"$(cat url)"'","pid":123}}'
        ;;
    stop) test -f can_stop ;;
    start) if [ -f can_update ]; then touch ready; fi ;;
esac
"#,
        )
        .unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        let engine = Engine { home: home.clone(), bin, ..Engine::new() };
        assert!(matches!(engine.ensure(), Err(Problem::Other(_))));
        assert!(engine.conn().is_none());
        assert_eq!(std::fs::read_to_string(home.join("commands")).unwrap(), "status\nstop\n");

        std::fs::write(home.join("can_stop"), "").unwrap();
        assert!(matches!(engine.ensure(), Err(Problem::Other(_))));
        assert!(engine.conn().is_none());

        std::fs::write(home.join("can_update"), "").unwrap();
        assert!(matches!(engine.ensure(), Err(Problem::Other(_))), "the old listener is still there");
        assert!(engine.conn().is_none());
        std::fs::write(home.join("url"), &expected.url).unwrap();
        assert!(matches!(engine.ensure(), Ok(Some(c)) if c.version == "new"));
        assert_eq!(engine.conn().unwrap().version, "new");
        std::fs::remove_dir_all(home).unwrap();
    }

    /// The supervisor's rounds as the app runs them with every window closed (`ensure`, then
    /// `system.health`, every 3 s), against a real engine. For docs/verification/desktop-idle.md:
    ///   CHAUSAR_BIN=<counting chausar> CHAUSAR_HOME=<throwaway> CHAUSAR_ADDR=127.0.0.1:<port>
    ///   ROUNDS=100 [ALWAYS_ASK=1] /usr/bin/time -l <test binary> --ignored --exact engine::tests::idle_rounds
    /// ALWAYS_ASK=1 forgets the engine before each round, which is what every round did before.
    #[test]
    #[ignore]
    fn idle_rounds() {
        let e = Engine::new();
        let rounds: u32 = std::env::var("ROUNDS").ok().and_then(|r| r.parse().ok()).unwrap_or(100);
        let always = std::env::var_os("ALWAYS_ASK").is_some();
        let cpu = |pid: u32| {
            let out = Command::new("ps").args(["-o", "time=", "-p", &pid.to_string()]).output().unwrap();
            String::from_utf8_lossy(&out.stdout).trim().to_string()
        };
        assert!(e.ensure().is_ok());
        let pid = e.conn().expect("an engine").pid;
        let started = cpu(pid);
        for _ in 0..rounds {
            if always {
                e.set_connection(None);
            }
            assert!(e.ensure().is_ok());
            assert!(e.call("system.health", serde_json::json!({})).is_some());
            std::thread::sleep(Duration::from_secs(3));
        }
        assert_eq!(e.conn().map(|c| c.pid), Some(pid), "the same engine all along");
        println!("engine {pid} cpu: {started} -> {}", cpu(pid));
    }

    #[cfg(unix)]
    #[test]
    fn a_build_that_replaces_the_one_on_disk_does_not_change_what_a_running_app_takes_for_its_own() {
        let t = std::env::temp_dir().join(format!("chausar-version-{}", std::process::id()));
        std::fs::create_dir_all(&t).unwrap();
        let bin = t.join("chausar");
        let build = |v: &str| {
            std::fs::write(&bin, format!("#!/bin/sh\necho chausar {v}\n")).unwrap();
            std::fs::set_permissions(&bin, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        };
        let running = Engine { bin: bin.clone(), ..Engine::new() };
        assert_eq!(running.bundled_version(), None, "the binary is not ready");
        build("0.1.0+old");
        assert_eq!(running.bundled_version().as_deref(), Some("0.1.0+old"));
        build("0.1.0+new");
        assert_eq!(running.bundled_version().as_deref(), Some("0.1.0+old"));
        let opened_again = Engine { bin, ..Engine::new() };
        assert_eq!(opened_again.bundled_version().as_deref(), Some("0.1.0+new"));
        std::fs::remove_dir_all(&t).unwrap();
    }
}
