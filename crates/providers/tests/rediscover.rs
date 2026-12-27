//! A program installed or updated while Chausar runs, noticed when an agent asks. Every program here
//! is a stand-in in a temporary home, and each test runs in a process that knows nothing else, so no
//! shell profile or installed program of this computer is read or started.
#![cfg(unix)]

use chausar_kernel::testkit::{agent, eventually, kernel, owner};
use chausar_kernel::{Actor, Ctx, Kernel};
use chausar_providers::acp::{Acp, catalog::Program};
use chausar_providers::backend::{Backend, Found, Health};
use chausar_providers::claude::Claude;
use chausar_providers::manage::{ProviderKind, Providers};
use chausar_providers::process::Launch;
use chausar_providers::testkit::{Account, Scripted, answer};
use serde_json::{Value, json};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// In the fresh process, its home. Outside it, runs `name` there and returns nothing.
fn isolated(name: &str) -> Option<PathBuf> {
    if let Some(home) = std::env::var_os("REDISCOVER_HOME") {
        return Some(home.into());
    }
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let shell = home.join("shell");
    let starts = home.join("shell-starts");
    program(&shell, &format!("echo started >> '{}'\nexec /bin/sh -c \"$4\"", starts.display()));
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", name, "--nocapture"])
        .env_clear()
        .env("REDISCOVER_HOME", home)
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
    None
}
fn program(file: &Path, script: &str) {
    fs::write(file, format!("#!/bin/sh\n{script}\n")).unwrap();
    fs::set_permissions(file, fs::Permissions::from_mode(0o755)).unwrap();
}
fn lines(file: &Path) -> usize {
    fs::read_to_string(file).unwrap_or_default().lines().count()
}
async fn start(all: Vec<(&str, &str, Arc<dyn Backend>)>) -> Kernel {
    let all = all.into_iter().map(|(id, name, b)| (id, name, ProviderKind::Program, b)).collect();
    let k = kernel(vec![Box::new(Providers::only(all))]).await;
    eventually("the first look", || {
        let sql = "SELECT COUNT(*) FROM providers WHERE glanced_at IS NULL";
        k.db().read(|c| Ok(c.query_row(sql, [], |r| r.get::<_, i64>(0))?)).unwrap() == 0
    })
    .await;
    k
}
async fn one(c: &Ctx, id: &str) -> Value {
    let all = c.call("providers.list", json!({})).await.unwrap();
    all.as_array().unwrap().iter().find(|p| p["id"] == id).unwrap().clone()
}
fn health(found: Found) -> Health {
    let mut h = Health::new(found);
    h.account = matches!(found, Found::Proven).then(|| "jo@example.com".into());
    h
}

#[tokio::test]
async fn an_agent_listing_finds_a_new_program_without_starting_it() {
    let Some(home) = isolated("an_agent_listing_finds_a_new_program_without_starting_it") else { return };
    let file = home.join("studio-ai");
    let about = Program::custom("studio", "Studio AI", file.to_str().unwrap(), &[]);
    let backend: Arc<dyn Backend> = Arc::new(Acp::new(about, None, home.join("studio")));
    let k = start(vec![("studio", "Studio AI", backend)]).await;
    let asking = agent(&k, "agt_asking");
    assert_eq!(one(&asking, "studio").await["state"], "not_installed");

    let ran = home.join("ran");
    program(&file, &format!("echo started >> '{}'", ran.display()));
    // The owner's screens have their own button, so their list only reads.
    assert_eq!(one(&owner(&k), "studio").await["state"], "not_installed");

    let found = one(&asking, "studio").await;
    assert_eq!((&found["state"], &found["connected"]), (&json!("off"), &json!(false)));
    for _ in 0..5 {
        one(&asking, "studio").await;
    }
    assert!(!ran.exists(), "looking must not start a program the owner has not chosen");
    assert_eq!(lines(&home.join("shell-starts")), 1, "asking again does not start the shell again");
    k.shutdown().await;
}

#[tokio::test]
async fn only_what_is_missing_is_looked_at_and_only_a_connected_one_is_started() {
    let name = "only_what_is_missing_is_looked_at_and_only_a_connected_one_is_started";
    if isolated(name).is_none() {
        return;
    }
    let account = |found| Account::new(Scripted::new([answer("ready")]), health(found));
    let (new, chosen, there) = (account(Found::NotInstalled), account(Found::Proven), account(Found::Proven));
    let k = start(vec![
        ("new", "New", new.clone() as Arc<dyn Backend>),
        ("chosen", "Chosen", chosen.clone() as Arc<dyn Backend>),
        ("there", "There", there.clone() as Arc<dyn Backend>),
    ])
    .await;
    let c = owner(&k);
    c.call("providers.connect", json!({"id": "chosen"})).await.unwrap();
    chosen.becomes(health(Found::NotInstalled));
    c.call("providers.detect", json!({"id": "chosen"})).await.unwrap();
    new.becomes(health(Found::Unproven));
    chosen.becomes(health(Found::Proven));
    let before = chosen.checks();

    let workflow =
        Actor::Workflow { workflow_id: "wf".into(), run_id: "run".into(), step: None, reach: None };
    let asking = k.ctx(workflow, Some(c.workspace().unwrap()));
    assert_eq!(one(&asking, "new").await["state"], "off");
    assert_eq!((new.checks(), new.glances()), (0, 2));
    assert_eq!((chosen.checks(), there.glances()), (before, 1), "just checked, and nothing was missing");

    k.clock().advance(10_000);
    assert_eq!(one(&asking, "chosen").await["state"], "ready");
    assert_eq!(chosen.checks(), before + 1);
    assert_eq!((new.glances(), there.glances(), there.checks()), (2, 1, 0));

    // Switched off by the owner: not looked at, however it stands.
    chosen.becomes(health(Found::NotInstalled));
    c.call("providers.detect", json!({"id": "chosen"})).await.unwrap();
    c.call("providers.disconnect", json!({"id": "chosen"})).await.unwrap();
    let before = (chosen.checks(), chosen.glances());
    k.clock().advance(10_000);
    one(&asking, "chosen").await;
    assert_eq!((chosen.checks(), chosen.glances()), before);
    k.shutdown().await;
}

#[tokio::test]
async fn an_update_to_a_program_found_too_old_is_noticed_without_starting_it() {
    let name = "an_update_to_a_program_found_too_old_is_noticed_without_starting_it";
    let Some(home) = isolated(name) else { return };
    let (file, ran) = (home.join("claude-stand-in"), home.join("ran"));
    let version = |v: &str| program(&file, &format!("echo \"$@\" >> '{}'\necho '{v}'", ran.display()));
    version("1.0.0");
    let claude = Claude::at(Some(Launch::new(&file, &[])), home.join("claude-home"));
    let k = start(vec![("claude", "Claude Code", Arc::new(claude) as Arc<dyn Backend>)]).await;
    owner(&k).call("providers.detect", json!({"id": "claude"})).await.unwrap();
    assert_eq!(lines(&ran), 1);

    let asking = agent(&k, "agt_asking");
    let old = one(&asking, "claude").await;
    assert_eq!((&old["state"], &old["version"]), (&json!("unhealthy"), &json!("1.0.0")));
    assert_eq!(old["fix"]["kind"], "install", "a look keeps what the check found");

    version("2.1.300 (updated)");
    let new = one(&asking, "claude").await;
    assert_eq!((&new["state"], &new["version"]), (&json!("off"), &Value::Null));
    assert_eq!(lines(&ran), 1, "only the owner's check started it");
    k.shutdown().await;
}
