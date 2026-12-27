//! Discovery in a fresh process so neither the shell nor its cache can come from another test.
#![cfg(unix)]

use chausar_kernel::testkit::{eventually, kernel, owner};
use chausar_providers::manage::Providers;
use serde_json::json;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::time::{Duration, Instant};

#[tokio::test]
async fn slow_shell() {
    if std::env::var_os("DISCOVERY_FIXTURE").is_none() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let shell = home.join("shell");
        fs::write(&shell, "#!/bin/sh\necho started >> \"$HOME/starts\"\nexec /bin/sleep 10\n").unwrap();
        fs::set_permissions(&shell, fs::Permissions::from_mode(0o755)).unwrap();
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "slow_shell", "--nocapture"])
            .env_clear()
            .env("DISCOVERY_FIXTURE", "1")
            .env("HOME", home)
            .env("TMPDIR", home)
            .env("CODEX_HOME", home.join("codex"))
            .env("CHAUSAR_HOME", home.join("chausar"))
            .env("SHELL", shell)
            .env("PATH", "/usr/bin:/bin")
            .current_dir(home)
            .status()
            .unwrap();
        assert!(status.success());
        return;
    }

    // These two programs always require agreement. Discovery can only look for them.
    let k = kernel(vec![Box::new(Providers::known(&["openai", "hermes", "opencode"]))]).await;
    let ctx = owner(&k);
    eventually("the shell to start", || std::path::Path::new("starts").exists()).await;
    let start = Instant::now();
    let api = ctx.call("providers.detect", json!({"id": "openai"}));
    let scan = ctx.call("providers.detect", json!({}));
    let (api, scan) = tokio::join!(
        async {
            let list = api.await.unwrap();
            let key = list.as_array().unwrap().iter().find(|p| p["id"] == "openai").unwrap();
            assert_eq!(key["fix"]["kind"], "enter_key");
            start.elapsed()
        },
        async { scan.await.unwrap() }
    );
    eprintln!("Key check {api:?}, full scan {:?}", start.elapsed());
    assert!(api < Duration::from_secs(1));
    assert!(start.elapsed() < Duration::from_secs(5));
    assert_eq!(fs::read_to_string("starts").unwrap(), "started\n");
    assert!(scan.as_array().unwrap().iter().all(|p| p["connected"] == false && p["answered_at"].is_null()));
    // The owner might install outside the usual folders and press Check again.
    // A later shell failure must not lose a working path or run the program.
    fs::create_dir("extra").unwrap();
    fs::write("extra/hermes", "#!/bin/sh\ntouch \"${0%/*}/ran\"\n").unwrap();
    fs::set_permissions("extra/hermes", fs::Permissions::from_mode(0o755)).unwrap();
    for script in ["#!/bin/sh\necho __chausar_path__\"$HOME/extra\"__chausar_path__\n", "#!/bin/sh\nexit 1\n"]
    {
        fs::write("shell", script).unwrap();
        let list = ctx.call("providers.detect", json!({"id": "hermes"})).await.unwrap();
        let tool = list.as_array().unwrap().iter().find(|p| p["id"] == "hermes").unwrap();
        assert_eq!(tool["state"], "off");
        assert!(tool["before_connect"].is_string());
        assert!(!std::path::Path::new("ran").exists());
    }
    k.shutdown().await;
}
