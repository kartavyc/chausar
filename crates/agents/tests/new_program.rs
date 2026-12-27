//! An agent that asks for an AI whose program was installed a moment ago. The provider is a stand-in,
//! and the test runs in a process with a temporary home, so no shell profile here is read.
#![cfg(unix)]

use chausar_agents::Agents;
use chausar_kernel::Code;
use chausar_kernel::testkit::{self, eventually, kernel, owner};
use chausar_providers::backend::{Backend, Found, Health};
use chausar_providers::manage::{ProviderKind, Providers};
use chausar_providers::testkit::{Account, Scripted};
use serde_json::json;
use std::sync::Arc;

/// True in the fresh process. Outside it, runs `name` there.
fn isolated(name: &str) -> bool {
    if std::env::var_os("NEW_PROGRAM_FIXTURE").is_some() {
        return true;
    }
    let home = testkit::temp_home();
    std::fs::create_dir_all(home.root()).unwrap();
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", name, "--nocapture"])
        .env_clear()
        .env("NEW_PROGRAM_FIXTURE", "1")
        .env("HOME", home.root())
        .env("TMPDIR", home.root())
        .env("SHELL", "/bin/sh")
        .env("PATH", "/usr/bin:/bin")
        .current_dir(home.root())
        .status()
        .unwrap();
    let _ = std::fs::remove_dir_all(home.root());
    assert!(status.success());
    false
}

#[tokio::test]
async fn asking_for_a_missing_program_looks_for_it_again() {
    if !isolated("asking_for_a_missing_program_looks_for_it_again") {
        return;
    }
    let account = Account::new(Scripted::new([]), Health::new(Found::NotInstalled));
    let backend: Arc<dyn Backend> = account.clone();
    let providers = Providers::only(vec![("new", "New", ProviderKind::Program, backend)]);
    let k = kernel(vec![Box::new(providers), Box::new(Agents)]).await;
    eventually("the first look", || {
        let sql = "SELECT COUNT(*) FROM providers WHERE glanced_at IS NULL";
        k.db().read(|c| Ok(c.query_row(sql, [], |r| r.get::<_, i64>(0))?)).unwrap() == 0
    })
    .await;
    let c = owner(&k);
    let lead = c.call("agents.lead", json!({})).await.unwrap();
    let asking = testkit::agent(&k, lead["id"].as_str().unwrap());
    account.becomes(Health::new(Found::Unproven));

    let e = asking.call("agents.create", json!({"name": "Asha", "provider_id": "new"})).await.unwrap_err();
    assert_eq!(e.code, Code::ApprovalRequired, "{e:?}");
    assert_eq!(account.glances(), 1, "nothing is looked for before the owner's yes");
    let approval = e.data.unwrap()["approval_id"].clone();
    let yes = json!({"id": approval, "approve": true, "seen": testkit::seen(&approval)});
    c.call("approvals.answer", yes).await.unwrap();
    eventually("the approved request to look", || account.glances() == 2).await;
    assert_eq!(account.checks(), 0, "nothing was started");
    k.shutdown().await;
}
