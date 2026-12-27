use serde_json::json;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

struct TempHome(PathBuf);

impl Drop for TempHome {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn start(home: &Path, args: &[&str]) -> Output {
    engine(home, "start", args)
}

fn engine(home: &Path, command: &str, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_chausar"))
        .env_clear()
        .env("CHAUSAR_KEY", "file")
        .env("CODEX_HOME", home.join("codex-empty"))
        .arg("--home")
        .arg(home)
        .arg(command)
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn start_with_openai_compat_reports_the_existing_daemons_setting() {
    let home = TempHome(chausar_kernel::testkit::temp_home().root().to_owned());
    fs::create_dir_all(&home.0).unwrap();
    // Stand in for an existing daemon without starting an engine or listening on a port.
    let lock = File::create(home.0.join("engine.lock")).unwrap();
    lock.try_lock().unwrap();
    let info_path = home.0.join("engine.json");
    let mut info = json!({
        "pid": 0,
        "url": "http://127.0.0.1:0",
        "addr": "127.0.0.1:0",
        "version": "test",
        "started_at": 0,
        "home": home.0,
        "remote": false
    });

    fs::write(&info_path, info.to_string()).unwrap();
    let plain = start(&home.0, &[]);
    assert!(plain.status.success(), "{plain:?}");
    assert!(!String::from_utf8_lossy(&plain.stdout).contains("OpenAI-compatible API"));

    for (setting, message) in [
        (None, "has not reported whether"),
        (Some(false), "The OpenAI-compatible API is off."),
        (Some(true), "The OpenAI-compatible API is enabled."),
    ] {
        if let Some(enabled) = setting {
            info["openai_compat"] = json!(enabled);
        }
        let metadata = info.to_string();
        fs::write(&info_path, &metadata).unwrap();
        let out = start(&home.0, &["--openai-compat"]);
        if setting == Some(true) {
            assert!(out.status.success(), "{out:?}");
            assert!(String::from_utf8_lossy(&out.stdout).contains(message), "{out:?}");
        } else {
            assert_eq!(out.status.code(), Some(1), "{out:?}");
            assert!(out.stdout.is_empty(), "{out:?}");
            let stderr = String::from_utf8_lossy(&out.stderr);
            assert!(stderr.contains(message), "{stderr}");
            assert!(stderr.contains("`chausar stop`"), "{stderr}");
            assert!(stderr.contains("`chausar start --openai-compat`"), "{stderr}");
        }
        assert_eq!(fs::read_to_string(&info_path).unwrap(), metadata);
        assert!(!home.0.join("logs").exists(), "{out:?}");
    }
    // The locked home also prevents a broken validation path from opening any listener.
    for command in ["serve", "start"] {
        for addr in ["0.0.0.0:4680", "[::]:4680", "192.0.2.1:4680"] {
            let out = engine(&home.0, command, &["--allow-remote", "--addr", addr, "--openai-compat"]);
            assert_eq!(out.status.code(), Some(1), "{out:?}");
            assert!(String::from_utf8_lossy(&out.stderr).contains("loopback"), "{out:?}");
            assert!(out.stdout.is_empty(), "{out:?}");
        }
    }
    for (addr, remote, ok) in [
        ("[::1]:4680", false, true),
        ("127.0.0.1:4680", true, false),
        ("0.0.0.0:4680", false, false),
        ("bad", false, false),
    ] {
        info["addr"] = json!(addr);
        info["remote"] = json!(remote);
        fs::write(&info_path, info.to_string()).unwrap();
        let out = start(&home.0, &["--openai-compat"]);
        assert_eq!(out.status.success(), ok, "{out:?}");
        if !ok {
            assert!(String::from_utf8_lossy(&out.stderr).contains("loopback"), "{out:?}");
            assert!(out.stdout.is_empty(), "{out:?}");
        }
    }
    assert!(!home.0.join("logs").exists());
    drop(lock);
}
