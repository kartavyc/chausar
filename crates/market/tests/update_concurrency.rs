//! Exercise the real operations with dashboard saves paused at deterministic points.

use chausar_kernel::{Clock, Code, Ctx, Error, Kernel, Module, Op, Setup, testkit};
use chausar_market::{Market, load};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::Notify;

struct SaveGate {
    title: &'static str,
    entered: Notify,
    release: Notify,
}

impl SaveGate {
    async fn entered(&self) {
        tokio::time::timeout(Duration::from_secs(10), self.entered.notified())
            .await
            .expect("the expected dashboard save was reached");
    }
}

#[derive(Default)]
struct DashboardState {
    gate: Option<Arc<SaveGate>>,
}

#[derive(Clone, Default)]
struct Dashboards(Arc<Mutex<DashboardState>>);

impl Dashboards {
    fn gate(&self, title: &'static str) -> Arc<SaveGate> {
        let gate = Arc::new(SaveGate { title, entered: Notify::new(), release: Notify::new() });
        self.0.lock().unwrap().gate = Some(gate.clone());
        gate
    }

    fn title(&self, c: &Ctx) -> String {
        c.read(|db| {
            let (count, title): (i64, String) = db.query_row(
                "SELECT count(*), min(json_extract(body,'$.title')) FROM dashboards WHERE workspace_id=?",
                [c.workspace()?],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )?;
            assert_eq!(count, 1);
            Ok(title)
        })
        .unwrap()
    }
}

impl Module for Dashboards {
    fn name(&self) -> &'static str {
        "dashboards"
    }

    fn register(&self, s: &mut Setup) {
        let state = self.0.clone();
        s.ops.add(Op::write("dashboards.save", "Save a dashboard"), move |c: Ctx, mut input: Value| {
            let state = state.clone();
            async move {
                let gate = {
                    let mut state = state.lock().unwrap();
                    if state.gate.as_ref().is_some_and(|gate| input["title"] == gate.title) {
                        state.gate.take()
                    } else {
                        None
                    }
                };
                if let Some(gate) = gate {
                    gate.entered.notify_one();
                    gate.release.notified().await;
                }
                if input["title"] == "Rejected dashboard" {
                    return Err(Error::invalid("Synthetic dashboard save failure."));
                }
                let id = input["id"]
                    .as_str()
                    .map(str::to_owned)
                    .unwrap_or_else(|| chausar_kernel::new_id("dashboard"));
                input["id"] = json!(id);
                // Use a real operation write so the journal sees the same commit boundary
                // and part witness that production dashboard saves provide.
                c.write(|tx| {
                    tx.execute(
                        "CREATE TABLE IF NOT EXISTS dashboards(
                        id TEXT PRIMARY KEY,workspace_id TEXT NOT NULL,body TEXT NOT NULL)",
                        [],
                    )?;
                    tx.execute(
                        "INSERT INTO dashboards(id,workspace_id,body) VALUES(?1,?2,?3)
                        ON CONFLICT(id) DO UPDATE SET body=excluded.body",
                        rusqlite::params![id, c.workspace()?, input.to_string()],
                    )?;
                    Ok(())
                })?;
                Ok(input)
            }
        });
        s.ops.add(Op::read("dashboards.get", "Read a dashboard"), |c: Ctx, input: Value| async move {
            let id = input["id"].as_str().unwrap();
            c.read(|db| {
                let body: String = db.query_row(
                    "SELECT body FROM dashboards WHERE id=? AND workspace_id=?",
                    rusqlite::params![id, c.workspace()?],
                    |r| r.get(0),
                )?;
                Ok(serde_json::from_str::<Value>(&body)?)
            })
        });
    }
}

fn modules(dashboards: &Dashboards) -> Vec<Box<dyn Module>> {
    vec![
        Box::new(chausar_business::Business),
        Box::new(chausar_agents::Agents),
        Box::new(chausar_workflows::Workflows),
        Box::new(chausar_outreach::Outreach),
        Box::new(dashboards.clone()),
        Box::new(Market::new(Vec::new)),
    ]
}

fn files(version: &str, dashboard: &str, reject: bool) -> BTreeMap<String, String> {
    let mut files =
        load::read_dir(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/tidy-books")).unwrap();
    let manifest = files.get_mut("playbook.yaml").unwrap();
    *manifest = manifest.replace("version: 1.0.0", &format!("version: {version}"));
    let measure = files.get_mut("measure.yaml").unwrap();
    *measure = measure.replace(
        "dashboards: []",
        &format!("dashboards:\n  - id: main\n    title: {dashboard}\n    pages: []"),
    );
    if reject {
        *measure = measure.replace(
            "improvement: []",
            "  - id: reject\n    title: Rejected dashboard\n    pages: []\nimprovement: []",
        );
    }
    files
}

async fn install(c: &Ctx) -> Value {
    let files = files("1.0.0", "First dashboard", false);
    let answers = json!({"business_name": "Test", "monthly_fee": "3000", "setup_fee": "1000",
        "hourly_rate": "800", "success_share": "5", "tax_rate": "18", "desk_mailbox": "con_desk",
        "part_months": "full"});
    let p = c.call("playbooks.preview", json!({"files": files, "answers": answers})).await.unwrap();
    let installed = c
        .call(
            "playbooks.install",
            json!({"files": files, "answers": answers, "fingerprint": p["fingerprint"]}),
        )
        .await
        .unwrap();
    assert_eq!(installed["state"], "installed", "{installed:#}");
    installed["installation"].clone()
}

async fn reviewed(c: &Ctx, id: &Value, version: &str, dashboard: &str, reject: bool) -> Value {
    let files = files(version, dashboard, reject);
    let view = c
        .call("playbooks.update", json!({"installation": id, "files": files, "dry_run": true}))
        .await
        .unwrap();
    assert_eq!(view["outcome"], "would_update", "{view:#}");
    assert_eq!(view["refusals"], json!([]), "{view:#}");
    json!({"installation": id, "files": files, "fingerprint": view["fingerprint"]})
}

fn second_kernel(k: &Kernel, dashboards: &Dashboards) -> Kernel {
    testkit::open(k.home().clone(), Clock::manual(testkit::START), modules(dashboards))
}

#[tokio::test]
async fn another_engine_cannot_update_or_roll_back_during_a_save() {
    let dashboards = Dashboards::default();
    let k = testkit::kernel(modules(&dashboards)).await;
    let owner = testkit::owner(&k);
    let id = install(&owner).await;
    let other = second_kernel(&k, &dashboards);
    let window = testkit::owner(&other);
    let rollback = json!({"installation": id});
    let update = reviewed(&owner, &id, "1.1.0", "Second dashboard", false).await;
    let later = reviewed(&window, &id, "1.2.0", "Third dashboard", false).await;

    let gate = dashboards.gate("Second dashboard");
    let writing = tokio::spawn(async move { owner.call("playbooks.update", update).await });
    gate.entered().await;
    let losing_update = window.call("playbooks.update", later.clone()).await.unwrap_err();
    let losing_rollback = window.call("playbooks.rollback", rollback.clone()).await.unwrap_err();
    gate.release.notify_one();
    assert_eq!(losing_update.code, Code::Conflict);
    assert_eq!(losing_rollback.code, Code::Conflict);
    assert_eq!(writing.await.unwrap().unwrap()["outcome"], "updated");
    assert_eq!(dashboards.title(&window), "Second dashboard");
    assert_eq!(window.call("playbooks.update", later).await.unwrap_err().code, Code::Conflict);

    let gate = dashboards.gate("First dashboard");
    let going_back = tokio::spawn(async move { window.call("playbooks.rollback", rollback).await });
    gate.entered().await;
    let owner = testkit::owner(&k);
    let losing_rollback = owner.call("playbooks.rollback", json!({"installation": id})).await.unwrap_err();
    gate.release.notify_one();
    assert_eq!(losing_rollback.code, Code::Conflict);
    assert_eq!(going_back.await.unwrap().unwrap()["to_version"], "1.0.0");
    assert_eq!(dashboards.title(&owner), "First dashboard");
    drop(other);
    k.shutdown().await;
}

#[tokio::test]
async fn a_partial_update_retains_evidence_and_excludes_competing_writes_even_after_restart() {
    let dashboards = Dashboards::default();
    let k = testkit::kernel(modules(&dashboards)).await;
    let owner = testkit::owner(&k);
    let id = install(&owner).await;
    let update = reviewed(&owner, &id, "1.1.0", "Second dashboard", false).await;
    assert_eq!(owner.call("playbooks.update", update).await.unwrap()["outcome"], "updated");
    let other = second_kernel(&k, &dashboards);
    let window = testkit::owner(&other);
    let fails = reviewed(&owner, &id, "1.2.0", "Temporary dashboard", true).await;
    let next = reviewed(&window, &id, "1.3.0", "Second dashboard", false).await;

    let gate = dashboards.gate("Rejected dashboard");
    let writing = tokio::spawn(async move { owner.call("playbooks.update", fails).await });
    gate.entered().await;
    assert_eq!(dashboards.title(&window), "Temporary dashboard");
    let losing_update = window.call("playbooks.update", next.clone()).await.unwrap_err();
    let losing_rollback = window.call("playbooks.rollback", json!({"installation": id})).await.unwrap_err();
    gate.release.notify_one();
    assert_eq!(losing_update.code, Code::Conflict);
    assert_eq!(losing_rollback.code, Code::Conflict);
    let failed = writing.await.unwrap().unwrap();
    assert_eq!(failed["outcome"], "recovery_required", "{failed:#}");
    assert_eq!(failed["installation"]["state"], "changing");
    assert_eq!(failed["installation"]["version"], "1.1.0");
    drop(window);
    drop(other);
    let home = k.home().clone();
    k.shutdown().await;
    let reopened = testkit::open(home, Clock::manual(testkit::START), modules(&dashboards));
    let window = testkit::owner(&reopened);
    let review = window.call("playbooks.change_review", json!({"installation": id})).await.unwrap();
    assert_eq!(review["status"], "needs_owner", "{review:#}");
    assert_eq!(review["can_discard"], false);
    let actions = review["actions"].as_array().unwrap();
    for status in ["recorded", "failed"] {
        assert!(
            actions.iter().any(|a| a["operation"] == "dashboards.save" && a["status"] == status),
            "{review:#}"
        );
    }
    for discard in [true, false] {
        let request = json!({"installation": id, "fingerprint": review["fingerprint"], "discard": discard});
        assert_eq!(window.call("playbooks.change_continue", request).await.unwrap_err().code, Code::Conflict);
    }
    assert_eq!(window.call("playbooks.update", next).await.unwrap_err().code, Code::Conflict);
    assert_eq!(
        window.call("playbooks.rollback", json!({"installation": id})).await.unwrap_err().code,
        Code::Conflict
    );
    assert_eq!(dashboards.title(&window), "Temporary dashboard");
    reopened.shutdown().await;
}

#[tokio::test]
async fn rejection_before_any_save_permits_a_fresh_update_after_restart() {
    let dashboards = Dashboards::default();
    let k = testkit::kernel(modules(&dashboards)).await;
    let window = testkit::owner(&k);
    let id = install(&window).await;
    let update = reviewed(&window, &id, "1.1.0", "Second dashboard", false).await;
    assert_eq!(window.call("playbooks.update", update).await.unwrap()["outcome"], "updated");
    let fails = reviewed(&window, &id, "1.2.0", "Second dashboard", true).await;
    let next = reviewed(&window, &id, "1.3.0", "Second dashboard", false).await;
    let failed = window.call("playbooks.update", fails).await.unwrap();
    assert_eq!(failed["outcome"], "failed", "{failed:#}");
    assert_eq!(failed["installation"]["version"], "1.1.0");
    assert_eq!(dashboards.title(&window), "Second dashboard");

    // A reopened engine can retry. The old review is stale even though its part changes match.
    drop(window);
    let home = k.home().clone();
    k.shutdown().await;
    let reopened = testkit::open(home, Clock::manual(testkit::START), modules(&dashboards));
    let window = testkit::owner(&reopened);
    assert_eq!(window.call("playbooks.update", next).await.unwrap_err().code, Code::Conflict);
    let fresh = reviewed(&window, &id, "1.3.0", "Second dashboard", false).await;
    assert_eq!(window.call("playbooks.update", fresh).await.unwrap()["outcome"], "updated");
    let back = window.call("playbooks.rollback", json!({"installation": id})).await.unwrap();
    assert_eq!(back["to_version"], "1.1.0");
    drop(window);
    drop(reopened);
}
