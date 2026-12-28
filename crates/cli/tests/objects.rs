//! `chausar objects` through the binary, on a real engine's data: a file written through
//! `files.write`, backed up, its stored bytes lost, then found and brought back.

use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn chausar(home: &Path, args: &[&str]) -> Output {
    let codex = home.join("codex-empty");
    std::fs::create_dir_all(&codex).unwrap();
    Command::new(env!("CARGO_BIN_EXE_chausar"))
        .arg("--home")
        .arg(home)
        .args(args)
        .env("CHAUSAR_KEY", "file")
        .env("CODEX_HOME", &codex)
        .env_remove("CHAUSAR_ADDR")
        .output()
        .unwrap()
}
/// The exit status and everything printed.
fn said(home: &Path, args: &[&str]) -> (i32, String) {
    let out = chausar(home, args);
    let text = [out.stdout, out.stderr].concat();
    (out.status.code().unwrap_or(-1), String::from_utf8_lossy(&text).into_owned())
}
fn ok(home: &Path, args: &[&str]) -> String {
    let (code, text) = said(home, args);
    assert_eq!(code, 0, "{args:?}: {text}");
    text
}

#[test]
fn a_lost_stored_object_is_found_and_brought_back_from_a_backup() {
    let base = std::env::temp_dir().join(format!("chausar-objects-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let home: PathBuf = base.join("home");
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let (addr, url) = (format!("127.0.0.1:{port}"), format!("http://127.0.0.1:{port}"));
    let result = std::panic::catch_unwind(|| {
        ok(&home, &["start", "--addr", &addr]);
        let call = |op: &str, input: Value, ws: Option<&str>| -> Value {
            let input = input.to_string();
            let mut args = vec!["call", "--url", &url, op, &input];
            if let Some(ws) = ws {
                args.extend(["--workspace", ws]);
            }
            let out = chausar(&home, &args);
            assert!(out.status.success(), "{op}: {}", String::from_utf8_lossy(&out.stderr));
            serde_json::from_slice(&out.stdout).unwrap()
        };
        let made = call("workspaces.create", json!({ "name": "Studio", "kind": "business" }), None);
        let ws = made["id"].as_str().unwrap();
        call("files.write", json!({ "path": "notes.txt", "text": "kept words" }), Some(ws));
        ok(&home, &["backup"]);

        let sha = hex::encode(Sha256::digest(b"kept words"));
        let rel = format!("blobs/{}/{sha}", &sha[..2]);
        assert!(ok(&home, &["objects", "check"]).contains("are whole"));
        std::fs::remove_file(home.join(&rel)).unwrap();
        let (code, text) = said(&home, &["objects", "check"]);
        assert!(code == 1 && text.contains(&rel), "{code}: {text}");

        // A preview is fine while the engine runs; writing is not.
        assert!(ok(&home, &["objects", "recover", "--latest"]).contains(&rel));
        let (code, text) = said(&home, &["objects", "recover", "--latest", "--apply"]);
        assert!(code != 0 && text.contains("engine is running"), "{code}: {text}");
        assert!(!home.join(&rel).exists());

        ok(&home, &["stop"]);
        ok(&home, &["objects", "recover", "--latest", "--apply"]);
        assert_eq!(std::fs::read(home.join(&rel)).unwrap(), b"kept words");
        ok(&home, &["objects", "check"]);
    });
    let _ = chausar(&home, &["stop"]);
    let _ = std::fs::remove_dir_all(&base);
    result.unwrap();
}
