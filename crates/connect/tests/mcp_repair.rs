//! Only an explicit host review can replace a failed launch. All files and servers are synthetic.
mod common;

use chausar_kernel::{Actor, Autonomy, Code, Ctx, Reach, hold, testkit};
use common::{in_db, kernel};
use serde_json::{Value, json};
use std::{fs, path::Path};

async fn missing(c: &Ctx, env: Value) -> Value {
    let server = c
        .call(
            "mcp.add",
            json!({"name":"Fixture","transport":{
                "kind":"stdio","command":"fixture-missing-server","args":["--never-forward"],"env":env
            }}),
        )
        .await
        .unwrap();
    let id = server["id"].clone();
    assert_eq!(c.call("mcp.test", json!({"id":id})).await.unwrap_err().code, Code::Missing);
    id
}

async fn reviewed(c: &Ctx, id: &Value, path: &Path) -> Value {
    let result = c.call("mcp.review_program", json!({"id":id,"path":path})).await.unwrap();
    assert_eq!(result["sha256"].as_str().unwrap().len(), 64);
    json!({"id":id,"review":result["review"],"agreed":true})
}

// A review fixture only. Never executed.
fn sample(dir: &Path) -> std::path::PathBuf {
    let path = dir.canonicalize().unwrap().join("fixture-program");
    let mut bytes = vec![0; 64];
    let header = if cfg!(target_os = "macos") {
        [0xcf, 0xfa, 0xed, 0xfe]
    } else if cfg!(windows) {
        *b"MZ00"
    } else {
        *b"\x7fELF"
    };
    bytes[..4].copy_from_slice(&header);
    fs::write(&path, bytes).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
    }
    path
}

#[tokio::test]
async fn bad_paths_changed_bytes_and_replayed_or_revoked_confirmations_do_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let k = kernel(None).await;
    let c = testkit::owner(&k);
    let id = missing(&c, json!({})).await;
    let path = sample(dir.path());
    let original = fs::read(&path).unwrap();
    let script = path.with_file_name("fixture-script");
    fs::copy(&path, &script).unwrap();
    fs::write(&script, b"#!/bin/sh\n# A script is not a standalone native server.\n").unwrap();
    for bad in [
        json!(""),
        json!("npx fixture@latest"),
        json!("https://example.invalid/tool"),
        json!(dir.path()),
        json!(script),
        json!(path.with_file_name("absent")),
        json!(path.with_file_name("chausar.sqlite")),
    ] {
        let error = c.call("mcp.review_program", json!({"id":id,"path":bad})).await.unwrap_err();
        assert_eq!(error.code, Code::InvalidInput);
        assert!(!error.message.contains("fixture-script"));
    }
    let req = reviewed(&c, &id, &path).await;
    k.clock().advance(301_000);
    assert_eq!(c.call("mcp.install_program", req).await.unwrap_err().code, Code::Conflict);
    let req = reviewed(&c, &id, &path).await;
    let mut no = req.clone();
    no["agreed"] = json!(false);
    assert!(c.call("mcp.install_program", no).await.is_err());
    let mut bytes = original.clone();
    bytes[32] = 1;
    fs::write(&path, bytes).unwrap();
    assert_eq!(c.call("mcp.install_program", req.clone()).await.unwrap_err().code, Code::Conflict);
    fs::write(&path, &original).unwrap();
    assert_eq!(c.call("mcp.install_program", req).await.unwrap_err().code, Code::Conflict);
    let req = reviewed(&c, &id, &path).await;
    for enabled in [false, true] {
        c.call("mcp.set_enabled", json!({"id":id,"enabled":enabled})).await.unwrap();
    }
    assert!(c.call("mcp.install_program", req).await.is_err());
    let req = reviewed(&c, &id, &path).await;
    k.db().write(|tx| hold::put(tx, c.workspace()?, hold::Why::Arrived)).unwrap();
    k.db().write(|tx| hold::lift(tx, c.workspace()?)).unwrap();
    assert!(c.call("mcp.install_program", req).await.is_err());
    let req = reviewed(&c, &id, &path).await;
    c.call("mcp.remove", json!({"id":id})).await.unwrap();
    assert!(c.call("mcp.install_program", req).await.is_err());
    assert_eq!(fs::read_dir(k.home().dir("programs").unwrap()).unwrap().count(), 0);
    k.shutdown().await;
}

#[tokio::test]
async fn only_the_unpaired_host_owner_in_the_reviewed_workspace_can_install() {
    let dir = tempfile::tempdir().unwrap();
    let path = sample(dir.path());
    let k = kernel(None).await;
    let c = testkit::owner(&k);
    let id = missing(&c, json!({})).await;
    let req = reviewed(&c, &id, &path).await;
    let other = c.call("workspaces.create", json!({"name":"Other","kind":"business"})).await.unwrap();
    let mut actors = vec![
        c.clone().with_paired(true),
        c.clone().with_local_script(),
        c.clone().with_remote_origin(true),
        c.clone().with_actor(Actor::system("fixture")),
        testkit::agent(&k, "fixture"),
        k.ctx(Actor::Owner, other["id"].as_str()),
    ];
    for autonomy in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        actors.push(c.clone().with_actor(Actor::Workflow {
            workflow_id: "fixture".into(),
            run_id: "run_fixture".into(),
            step: None,
            reach: Some(Reach { autonomy, agents: vec![], tools: None, author: None }),
        }));
    }
    for actor in actors {
        assert!(actor.call("mcp.review_program", json!({"id":id,"path":path})).await.is_err());
        assert!(actor.call("mcp.install_program", req.clone()).await.is_err());
    }
    assert_eq!(c.call("approvals.list", json!({})).await.unwrap(), json!([]));
    assert_eq!(
        c.call("mcp.list", json!({})).await.unwrap()[0]["transport"]["command"],
        "fixture-missing-server"
    );
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn fresh_check_discovers_blocked_tools_and_never_hands_over_old_keys_or_runs_a_changed_copy() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir
        .path()
        .canonicalize()
        .unwrap()
        .join(format!("synthetic-mcp-fixture{}", std::env::consts::EXE_SUFFIX));
    // A dependency-free, local test executable. No shell, package manager or network.
    assert!(
        std::process::Command::new("rustc")
            .arg("--edition=2024")
            .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/standalone_mcp.rs"))
            .arg("-o")
            .arg(&source)
            .status()
            .unwrap()
            .success()
    );
    let original = fs::read(&source).unwrap();
    let k = kernel(None).await;
    let c = testkit::owner(&k);
    let script = dir.path().join("broken.py");
    fs::write(&script, "import absent_chausar_fixture_dependency\n").unwrap();
    let added = c
        .call(
            "mcp.add",
            json!({"name":"Broken fixture","transport":{
                "kind":"stdio","command":"python3","args":[script],"cwd":dir.path()
            }}),
        )
        .await
        .unwrap();
    let id = added["id"].clone();
    assert!(c.call("mcp.test", json!({"id":id})).await.is_err());
    assert_eq!(
        c.call("mcp.output", json!({"id":id})).await.unwrap(),
        json!(["The program reported a missing dependency."])
    );
    let req = reviewed(&c, &id, &source).await;
    assert!(!k.home().root().join("programs").exists());
    let server = c.call("mcp.install_program", req.clone()).await.unwrap();
    assert_eq!(server["state"], "ready");
    assert_eq!(server["tools"], json!([]));
    assert_eq!(server["withheld"][0]["name"], "lookup");
    assert_eq!(server["withheld"][0]["classified"], false);
    assert_eq!(server["transport"]["args"], json!([]));
    assert_eq!(server["transport"]["cwd"], Value::Null);
    assert_eq!(server["last_error"], Value::Null);
    assert!(c.call("mcp.install_program", req).await.is_err());
    assert!(!in_db(&k, "synthetic-mcp-fixture"));
    let copy = Path::new(server["transport"]["command"].as_str().unwrap());
    assert_ne!(copy, source);
    assert_eq!(fs::read(copy).unwrap(), original);
    for enabled in [false, true] {
        c.call("mcp.set_enabled", json!({"id":id,"enabled":enabled})).await.unwrap();
    }
    fs::remove_file(copy).unwrap();
    let replacement = sample(dir.path());
    fs::copy(replacement, copy).unwrap();
    let error = c.call("mcp.test", json!({"id":id})).await.unwrap_err();
    assert_eq!(error.message, "The installed tool server program is missing or has changed.");
    let keyed = missing(&c, json!({"FIXTURE_KEY":"synthetic-value"})).await;
    let req = reviewed(&c, &keyed, &source).await;
    assert!(c.call("mcp.install_program", req).await.is_err());
    let servers = c.call("mcp.list", json!({})).await.unwrap();
    let waiting = servers.as_array().unwrap().iter().find(|s| s["id"] == keyed).unwrap();
    assert!(waiting["asking"]["seen"].is_string());
    assert_eq!(waiting["state"], "failed");
    assert_eq!(fs::read(&source).unwrap(), original);
    k.shutdown().await;
}
