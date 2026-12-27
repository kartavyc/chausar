//! One build calls itself by one name everywhere: `--version`, `/health`, `system.health`, the
//! version a started engine reports and `chausar status`. A desktop app replaces an engine whose
//! version differs from its own, and `deploy/install.sh` counts an upgrade healthy only when
//! `/health` says the new binary's version, so a second spelling anywhere means an engine started
//! again and again, or every upgrade rolled back.

use std::process::Command;

fn chausar(home: &std::path::Path, args: &[&str]) -> String {
    let codex = home.join("codex-empty");
    std::fs::create_dir_all(&codex).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_chausar"))
        .arg("--home")
        .arg(home)
        .args(args)
        .env("CHAUSAR_KEY", "file")
        .env("CODEX_HOME", &codex)
        .env_remove("CHAUSAR_ADDR")
        .output()
        .unwrap();
    assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn every_place_says_the_same_version() {
    let want = chausar_kernel::VERSION;
    let home = std::env::temp_dir().join(format!("chausar-version-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let url = format!("http://127.0.0.1:{port}");

    assert_eq!(chausar(&home, &["--version"]).trim(), format!("chausar {want}"));
    let started = chausar(&home, &["start", "--addr", &format!("127.0.0.1:{port}")]);
    let result = std::panic::catch_unwind(|| {
        assert!(started.contains(&format!("version {want})")), "start: {started}");
        let health = Command::new("curl").args(["-fsS", &format!("{url}/health")]).output().unwrap();
        let health: serde_json::Value = serde_json::from_slice(&health.stdout).unwrap();
        assert_eq!(health["version"], want, "/health");
        let status: serde_json::Value = serde_json::from_str(&chausar(&home, &["status", "--json"])).unwrap();
        assert_eq!(status["engine"]["version"], want, "status: {status}");
        let system = chausar(&home, &["call", "--url", &url, "system.health"]);
        let system: serde_json::Value = serde_json::from_str(&system).unwrap();
        assert_eq!(system["version"], want, "system.health");
    });
    chausar(&home, &["stop"]);
    let _ = std::fs::remove_dir_all(&home);
    result.unwrap();
    // Where versions decide whether data fits, the build after `+` does not count.
    assert_eq!(chausar_kernel::plain_version("0.1.0+a2a72e6"), "0.1.0");
    assert_eq!(chausar_kernel::plain_version(want), env!("CARGO_PKG_VERSION"));
}
