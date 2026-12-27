//! A program installed or updated while Chausar runs, noticed when an agent asks. Every program here
//! is a stand-in in a temporary home, and each test runs in a process that knows nothing else, so no
//! shell profile or installed program of this computer is read or started.
#![cfg(unix)]

#[path = "rediscover/stale.rs"]
mod stale;

use chausar_kernel::policy::{self, PolicyInput, Rule, Scope};
use chausar_kernel::testkit::{agent, eventually, kernel, owner};
use chausar_kernel::{Actor, Code, Ctx, Kernel, Role};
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
    let bin = home.join("provider-bin");
    fs::create_dir(&bin).unwrap();
    program(
        &shell,
        &format!(
            "echo started >> '{}'\nprintf '%s' '__chausar_path__{}__chausar_path__'",
            starts.display(),
            bin.display()
        ),
    );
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
async fn listing_models_finds_a_new_program_without_starting_it() {
    let Some(home) = isolated("listing_models_finds_a_new_program_without_starting_it") else { return };
    let binary = "studio-ai-recheck-fixture";
    let file = home.join("provider-bin").join(binary);
    let about = Program::custom("studio", "Studio AI", binary, &[]);
    let backend: Arc<dyn Backend> = Arc::new(Acp::new(about, None, home.join("studio")));
    let k = start(vec![("studio", "Studio AI", backend)]).await;
    let asking = agent(&k, "agt_asking");
    let cached = asking.clone().without_optional_fetches();
    assert_eq!(one(&cached, "studio").await["state"], "not_installed");

    let ran = home.join("ran");
    program(&file, &format!("echo started >> '{}'", ran.display()));
    assert_eq!(one(&cached, "studio").await["state"], "not_installed");
    let found = one(&asking, "studio").await;
    assert_eq!((&found["state"], &found["connected"]), (&json!("off"), &json!(false)));
    for _ in 0..5 {
        assert_eq!(asking.call("providers.recheck", json!({})).await.unwrap(), json!([]));
    }
    assert!(!ran.exists(), "looking must not start a program the owner has not chosen");
    assert_eq!(lines(&home.join("shell-starts")), 1, "asking again does not start the shell again");
    k.shutdown().await;
}

#[tokio::test]
async fn recheck_never_starts_a_connected_program_or_checks_a_disabled_one() {
    let Some(home) = isolated("recheck_never_starts_a_connected_program_or_checks_a_disabled_one") else {
        return;
    };
    let account = |found| Account::new(Scripted::new([answer("ready")]), health(found));
    let (new, chosen, disabled, scoped) = (
        account(Found::NotInstalled),
        account(Found::Proven),
        account(Found::NotInstalled),
        account(Found::NotInstalled),
    );
    let k = start(vec![
        ("new", "New", new.clone() as Arc<dyn Backend>),
        ("chosen", "Chosen", chosen.clone() as Arc<dyn Backend>),
        ("disabled", "Disabled", disabled.clone() as Arc<dyn Backend>),
        ("scoped", "Scoped", scoped.clone() as Arc<dyn Backend>),
    ])
    .await;
    let c = owner(&k);
    let asking = agent(&k, "agt_asking");
    assert_eq!(
        asking.call("providers.recheck", json!({"id":"new"})).await.unwrap(),
        json!([{"id":"new","status":"missing"}])
    );
    assert_eq!(lines(&home.join("shell-starts")), 0, "an empty path cache must not start a shell");

    c.call("providers.connect", json!({"id":"chosen"})).await.unwrap();
    chosen.becomes(health(Found::NotInstalled));
    c.call("providers.detect", json!({"id":"chosen"})).await.unwrap();
    c.call("providers.disconnect", json!({"id":"disabled"})).await.unwrap();
    new.becomes(health(Found::Unproven));
    chosen.becomes(health(Found::Proven));
    disabled.becomes(health(Found::Unproven));
    scoped.becomes(health(Found::Unproven));
    c.write(|tx| {
        tx.execute("UPDATE providers SET setup='{\"scoped\":true}' WHERE id='scoped'", [])?;
        Ok(())
    })
    .unwrap();
    let before = chosen.checks();

    let result = asking.call("providers.recheck", json!({})).await.unwrap();
    assert_eq!(result, json!([{"id":"new","status":"present"},{"id":"chosen","status":"present"}]));
    assert_eq!(one(&asking, "new").await["state"], "off");
    assert_eq!(one(&asking, "chosen").await["state"], "not_installed");
    assert_eq!(chosen.checks(), before);
    assert_eq!((new.checks(), disabled.checks(), disabled.glances()), (0, 0, 1));
    assert_eq!(scoped.glances(), 1);
    assert_eq!(asking.call("providers.recheck", json!({"id":"scoped"})).await.unwrap(), json!([]));

    let device = k.ctx(Actor::Person { device_id: "peer".into(), role: Role::Member }, c.workspace().ok());
    assert_eq!(device.call("providers.recheck", json!({})).await.unwrap_err().code, Code::Denied);
    k.shutdown().await;
}

#[tokio::test]
async fn a_model_list_notices_an_update_without_starting_the_program() {
    let name = "a_model_list_notices_an_update_without_starting_the_program";
    let Some(home) = isolated(name) else { return };
    let (file, ran) = (home.join("claude-stand-in"), home.join("ran"));
    let version = |v: &str| program(&file, &format!("echo \"$@\" >> '{}'\necho '{v}'", ran.display()));
    version("1.0.0");
    let claude = Claude::at(Some(Launch::new(&file, &[])), home.join("claude-home"));
    let k = start(vec![("claude", "Claude Code", Arc::new(claude) as Arc<dyn Backend>)]).await;
    owner(&k).call("providers.detect", json!({"id": "claude"})).await.unwrap();
    assert_eq!(lines(&ran), 1);

    let asking = agent(&k, "agt_asking");
    let cached = asking.clone().without_optional_fetches();
    let old = one(&cached, "claude").await;
    assert_eq!((&old["state"], &old["version"]), (&json!("unhealthy"), &json!("1.0.0")));
    assert_eq!(old["fix"]["kind"], "install", "a look keeps what the check found");

    version("2.1.300 (updated)");
    assert_eq!(one(&cached, "claude").await["state"], "unhealthy");
    let new = one(&asking, "claude").await;
    assert_eq!((&new["state"], &new["version"]), (&json!("off"), &Value::Null));
    assert_eq!(lines(&ran), 1, "only the owner's check started it");
    k.shutdown().await;
}

#[tokio::test]
async fn concurrent_model_lists_share_a_scan_and_explicit_recheck_is_immediate() {
    let brain = Scripted::new([]);
    let program = Account::new(brain.clone(), Health::new(Found::NotInstalled));
    let k = start(vec![("new", "New AI", program.clone() as Arc<dyn Backend>)]).await;
    let asking = agent(&k, "agt_asking");
    let ws = asking.workspace().unwrap();
    let viewer = k.ctx(Actor::Person { device_id: "viewer".into(), role: Role::Viewer }, Some(ws));
    assert_eq!(one(&viewer, "new").await["state"], "not_installed");
    assert_eq!(program.glances(), 1);

    for found in futures::future::join_all((0..16).map(|_| one(&asking, "new"))).await {
        assert_eq!(found["state"], "not_installed");
    }
    assert_eq!(program.glances(), 2);

    program.becomes(Health::new(Found::Unproven));
    assert_eq!(one(&asking, "new").await["state"], "not_installed");
    assert_eq!(
        asking.call("providers.recheck", json!({"id":"new"})).await.unwrap(),
        json!([{"id":"new","status":"present"}])
    );
    assert_eq!(one(&asking, "new").await["state"], "off");
    assert_eq!((program.glances(), program.checks()), (3, 0));
    assert!(brain.seen().is_empty());
    k.shutdown().await;
}

#[tokio::test]
async fn model_listing_uses_saved_presence_when_recheck_needs_permission() {
    let program = Account::new(Scripted::new([]), Health::new(Found::NotInstalled));
    let k = start(vec![("new", "New AI", program.clone() as Arc<dyn Backend>)]).await;
    let asking = agent(&k, "agt_asking");
    let ws = asking.workspace().unwrap();
    program.becomes(Health::new(Found::Unproven));

    let mut id = None;
    for rule in [Rule::Ask, Rule::Deny, Rule::Allow] {
        id = Some(
            k.db()
                .write(|tx| {
                    let input = PolicyInput {
                        title: "Program lookups".into(),
                        rule,
                        scope: Scope { tools: vec!["providers.recheck".into()], ..Default::default() },
                        limits: Default::default(),
                        enabled: true,
                    };
                    Ok(policy::save(tx, ws, id.as_deref(), input, "owner")?.id)
                })
                .unwrap(),
        );
        let state = if rule == Rule::Allow { "off" } else { "not_installed" };
        assert_eq!(one(&asking, "new").await["state"], state);
        assert_eq!(program.glances(), if rule == Rule::Allow { 2 } else { 1 });
    }
    assert_eq!(program.checks(), 0);
    let approvals = owner(&k).call("approvals.list", json!({})).await.unwrap();
    assert_eq!(approvals, json!([]));
    k.shutdown().await;
}
