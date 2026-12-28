//! Synthetic owner recovery at the delegated transaction and installation lease boundaries.

use chausar_kernel::{Actor, Clock, Code, Ctx, Error, Kernel, Module, Op, Setup, Vault, testkit};
use chausar_market::{Market, load};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::Notify;

const FIRST: &str = "First dashboard";
const UPDATED: &str = "Updated dashboard";
const LAST: &str = "Later dashboard";

#[derive(Debug, Clone, Copy)]
enum Save {
    Accept,
    RejectInsideWrite,
    RejectAfterCommit,
}

struct Gate {
    entered: Notify,
    release: Notify,
}

struct State {
    save: Save,
    gate: Option<Arc<Gate>>,
    attempts: Vec<String>,
}

#[derive(Clone)]
struct Dashboards(Arc<Mutex<State>>);

impl Dashboards {
    fn new(save: Save) -> Self {
        Self(Arc::new(Mutex::new(State { save, gate: None, attempts: Vec::new() })))
    }

    fn fix(&self) {
        self.0.lock().unwrap().save = Save::Accept;
    }

    fn gate(&self) -> Arc<Gate> {
        let gate = Arc::new(Gate { entered: Notify::new(), release: Notify::new() });
        self.0.lock().unwrap().gate = Some(gate.clone());
        gate
    }

    fn attempts(&self) -> Vec<String> {
        self.0.lock().unwrap().attempts.clone()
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
                let title = input["title"].as_str().unwrap().to_owned();
                let (save, gate) = {
                    let mut state = state.lock().unwrap();
                    state.attempts.push(title.clone());
                    if title == LAST { (state.save, state.gate.take()) } else { (Save::Accept, None) }
                };
                if let Some(gate) = gate {
                    gate.entered.notify_one();
                    gate.release.notified().await;
                }
                let id = input["id"].as_str().map_or_else(|| chausar_kernel::new_id("dashboard"), str::to_owned);
                input["id"] = json!(id);
                c.write(|tx| {
                    tx.execute(
                        "CREATE TABLE IF NOT EXISTS dashboards(id TEXT PRIMARY KEY,workspace_id TEXT NOT NULL,body TEXT NOT NULL)",
                        [],
                    )?;
                    tx.execute(
                        "INSERT INTO dashboards(id,workspace_id,body) VALUES(?1,?2,?3)
                         ON CONFLICT(id) DO UPDATE SET body=excluded.body",
                        rusqlite::params![id, c.workspace()?, input.to_string()],
                    )?;
                    if matches!(save, Save::RejectInsideWrite) {
                        return Err(Error::invalid("Synthetic dependency is unavailable."));
                    }
                    Ok(())
                })?;
                if matches!(save, Save::RejectAfterCommit) {
                    return Err(Error::invalid("Synthetic result was lost after commit."));
                }
                Ok(input)
            }
        });
        s.ops.add(Op::read("dashboards.get", "Read a dashboard"), |c: Ctx, input: Value| async move {
            c.read(|db| {
                let body: String = db.query_row(
                    "SELECT body FROM dashboards WHERE id=?1 AND workspace_id=?2",
                    rusqlite::params![input["id"].as_str().unwrap(), c.workspace()?],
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

fn files(version: &str, dashboard: &str, later: bool) -> BTreeMap<String, String> {
    let mut files =
        load::read_dir(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/tidy-books")).unwrap();
    let manifest = files.get_mut("playbook.yaml").unwrap();
    *manifest = manifest.replace("version: 1.0.0", &format!("version: {version}"));
    let measure = files.get_mut("measure.yaml").unwrap();
    let mut dashboards = format!("dashboards:\n  - id: main\n    title: {dashboard}\n    pages: []");
    if later {
        dashboards.push_str(&format!("\n  - id: later\n    title: {LAST}\n    pages: []"));
    }
    *measure = measure.replace("dashboards: []", &dashboards);
    files
}

async fn call(c: &Ctx, op: &str, input: Value) -> Value {
    c.call(op, input).await.unwrap_or_else(|e| panic!("{op}: {e:?}"))
}

async fn install(c: &Ctx) -> Value {
    let files = files("1.0.0", FIRST, false);
    let answers = json!({"business_name": "Test", "monthly_fee": "3000", "setup_fee": "1000",
        "hourly_rate": "800", "success_share": "5", "tax_rate": "18", "desk_mailbox": "con_desk",
        "part_months": "full"});
    let p = call(c, "playbooks.preview", json!({"files": files, "answers": answers})).await;
    let v = call(
        c,
        "playbooks.install",
        json!({"files": files, "answers": answers, "fingerprint": p["fingerprint"]}),
    )
    .await;
    assert_eq!(v["state"], "installed", "{v:#}");
    v["installation"].clone()
}

async fn update(c: &Ctx, id: &Value) -> Value {
    let files = files("1.1.0", UPDATED, true);
    let dry = call(c, "playbooks.update", json!({"installation": id, "files": files, "dry_run": true})).await;
    assert_eq!(dry["outcome"], "would_update", "{dry:#}");
    call(
        c,
        "playbooks.update",
        json!({"installation": id, "files": files, "fingerprint": dry["fingerprint"]}),
    )
    .await
}

async fn review(c: &Ctx, id: &Value) -> Value {
    call(c, "playbooks.change_review", json!({"installation": id})).await
}

fn resolve(id: &Value, review: &Value) -> Value {
    json!({"installation": id, "fingerprint": review["fingerprint"], "resolve": true})
}

async fn expect_conflict(c: &Ctx, input: Value) {
    assert_eq!(c.call("playbooks.change_continue", input).await.unwrap_err().code, Code::Conflict);
}

fn titles(c: &Ctx) -> Vec<String> {
    c.read(|db| {
        let mut q = db.prepare("SELECT body->>'$.title' FROM dashboards WHERE workspace_id=? ORDER BY 1")?;
        Ok(q.query_map([c.workspace()?], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)
    })
    .unwrap()
}

fn audit(c: &Ctx, id: &Value) -> Vec<Value> {
    c.read(|db| {
        let mut q = db.prepare(
            "SELECT data FROM events WHERE topic='playbooks' AND kind='change_resolution_accepted'
             AND workspace_id=?1 AND entity_id=?2 ORDER BY seq",
        )?;
        let rows = q.query_map([c.workspace()?, id.as_str().unwrap()], |r| r.get::<_, String>(0))?;
        rows.map(|v| Ok(serde_json::from_str(&v?)?)).collect()
    })
    .unwrap()
}

fn watch_last<'a>(r: &'a Value, status: &str) -> &'a Value {
    r["actions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["title"] == LAST && a["status"] == status)
        .unwrap_or_else(|| panic!("no {status} attempt: {r:#}"))
}

#[tokio::test]
async fn exact_owner_review_retries_only_the_rolled_back_step_after_restart() {
    let dashboards = Dashboards::new(Save::RejectInsideWrite);
    let k = testkit::kernel(modules(&dashboards)).await;
    let c = testkit::owner(&k);
    let id = install(&c).await;
    let failed = update(&c, &id).await;
    assert_eq!(failed["outcome"], "recovery_required", "{failed:#}");
    assert_eq!(titles(&c), [UPDATED]);
    let home = k.home().clone();
    drop(c);
    k.shutdown().await;

    let k = testkit::open(home, Clock::manual(testkit::START), modules(&dashboards));
    let c = testkit::owner(&k);
    dashboards.fix();
    let r = review(&c, &id).await;
    assert_eq!(r["status"], "needs_owner", "{r:#}");
    assert_eq!(r["can_discard"], false);
    assert_eq!(r["resolution"]["kind"], "unwritten_step");
    assert_eq!(r["resolution"]["operation"], "dashboards.save");
    let attempt = watch_last(&r, "failed");
    assert_eq!(attempt["write"], "unwritten");
    assert_eq!(attempt["key"], r["resolution"]["part"]);
    assert!(
        r["actions"].as_array().unwrap().iter().any(|a| a["title"] == UPDATED && a["write"] == "committed")
    );

    expect_conflict(&c, json!({"installation": id, "fingerprint": r["fingerprint"]})).await;
    expect_conflict(
        &c,
        json!({"installation": id, "fingerprint": r["fingerprint"], "resolve": true, "discard": true}),
    )
    .await;
    assert!(
        testkit::agent(&k, "ag_synthetic").call("playbooks.change_continue", resolve(&id, &r)).await.is_err()
    );
    let workspace = call(&c, "workspaces.create", json!({"name": "Second shop", "kind": "business"})).await;
    let elsewhere = k.ctx(Actor::Owner, workspace["id"].as_str());
    assert_eq!(
        elsewhere.call("playbooks.change_continue", resolve(&id, &r)).await.unwrap_err().code,
        Code::NotFound
    );
    drop(elsewhere);
    assert!(audit(&c, &id).is_empty());

    let other = testkit::open(k.home().clone(), Clock::manual(testkit::START), modules(&dashboards));
    let window = testkit::owner(&other);
    let gate = dashboards.gate();
    let request = resolve(&id, &r);
    let applying = tokio::spawn(async move { call(&c, "playbooks.change_continue", request).await });
    tokio::time::timeout(Duration::from_secs(10), gate.entered.notified()).await.unwrap();
    assert_eq!(
        window.call("playbooks.change_review", json!({"installation": id})).await.unwrap_err().code,
        Code::Conflict
    );
    expect_conflict(&window, resolve(&id, &r)).await;
    let events = audit(&window, &id);
    assert_eq!(events.len(), 1);
    assert_eq!(events[0]["fingerprint"], r["fingerprint"]);
    assert_eq!(events[0]["request_digest"], attempt["request"]);
    assert_eq!(events[0]["resolution"], r["resolution"]);
    gate.release.notify_one();

    assert_eq!(applying.await.unwrap()["outcome"], "updated");
    assert_eq!(titles(&window), [LAST, UPDATED]);
    assert_eq!(dashboards.attempts(), [FIRST, UPDATED, LAST, LAST]);
    assert_eq!(review(&window, &id).await, Value::Null);
    expect_conflict(&window, resolve(&id, &r)).await;
    assert_eq!(audit(&window, &id), events);
    drop(other);
    k.shutdown().await;
}

#[tokio::test]
async fn a_returned_error_after_commit_stays_unconfirmed_even_after_the_cause_is_fixed() {
    let dashboards = Dashboards::new(Save::RejectAfterCommit);
    let k = testkit::kernel(modules(&dashboards)).await;
    let c = testkit::owner(&k);
    let id = install(&c).await;
    assert_eq!(update(&c, &id).await["outcome"], "recovery_required");
    dashboards.fix();
    let r = review(&c, &id).await;
    assert_eq!(r["status"], "needs_owner");
    assert_eq!(r["resolution"], Value::Null);
    assert_eq!(r["can_discard"], false);
    assert_eq!(watch_last(&r, "unconfirmed")["write"], "committed");
    expect_conflict(&c, resolve(&id, &r)).await;
    expect_conflict(&c, json!({"installation": id, "fingerprint": r["fingerprint"], "discard": true})).await;
    assert_eq!(titles(&c), [LAST, UPDATED]);
    assert_eq!(dashboards.attempts(), [FIRST, UPDATED, LAST]);
    assert!(audit(&c, &id).is_empty());
    k.shutdown().await;
}

#[tokio::test]
async fn a_committed_write_with_a_failed_result_checkpoint_keeps_its_write_marker() {
    let dashboards = Dashboards::new(Save::Accept);
    let k = testkit::kernel(modules(&dashboards)).await;
    let c = testkit::owner(&k);
    let id = install(&c).await;
    c.write(|tx| {
        tx.execute_batch(
            "CREATE TRIGGER block_result BEFORE UPDATE OF body ON market_install_changes
                          WHEN new.body->>'$.actions[#-1].title' = 'Later dashboard'
                           AND new.body->>'$.actions[#-1].status' = 'recorded'
                          BEGIN SELECT RAISE(ABORT, 'synthetic failure'); END",
        )?;
        Ok(())
    })
    .unwrap();
    assert_eq!(update(&c, &id).await["outcome"], "recovery_required");
    assert_eq!(titles(&c), [LAST, UPDATED]);
    let r = review(&c, &id).await;
    assert_eq!(r["status"], "needs_owner");
    assert_eq!(r["resolution"], Value::Null);
    assert_eq!(r["can_discard"], false);
    assert_eq!(watch_last(&r, "unconfirmed")["write"], "committed");
    expect_conflict(&c, resolve(&id, &r)).await;
    assert_eq!(dashboards.attempts(), [FIRST, UPDATED, LAST]);
    k.shutdown().await;
}

#[tokio::test]
async fn each_unwritten_retry_needs_its_own_review_and_keeps_the_earlier_attempt() {
    let dashboards = Dashboards::new(Save::RejectInsideWrite);
    let k = testkit::kernel(modules(&dashboards)).await;
    let c = testkit::owner(&k);
    let id = install(&c).await;
    assert_eq!(update(&c, &id).await["outcome"], "recovery_required");
    let first = review(&c, &id).await;
    assert_eq!(
        call(&c, "playbooks.change_continue", resolve(&id, &first)).await["outcome"],
        "recovery_required"
    );
    assert_eq!(titles(&c), [UPDATED]);
    let next = review(&c, &id).await;
    assert_ne!(first["fingerprint"], next["fingerprint"]);
    let attempts: Vec<_> =
        next["actions"].as_array().unwrap().iter().filter(|a| a["title"] == LAST).collect();
    assert_eq!(attempts.len(), 2);
    assert_eq!(attempts[0]["write"], "unwritten");
    assert_eq!(attempts[0]["resolved_by"], first["fingerprint"]);
    assert_eq!(attempts[1]["write"], "unwritten");
    assert_eq!(attempts[1]["resolved_by"], Value::Null);
    assert_eq!(attempts[0]["request"], attempts[1]["request"]);

    dashboards.fix();
    expect_conflict(&c, resolve(&id, &first)).await;
    assert_eq!(call(&c, "playbooks.change_continue", resolve(&id, &next)).await["outcome"], "updated");
    assert_eq!(dashboards.attempts(), [FIRST, UPDATED, LAST, LAST, LAST]);
    let events = audit(&c, &id);
    assert_eq!(events.len(), 2);
    assert_eq!(events[0]["fingerprint"], first["fingerprint"]);
    assert_eq!(events[1]["fingerprint"], next["fingerprint"]);
    k.shutdown().await;
}

#[tokio::test]
async fn final_transaction_recovery_requires_a_review_of_the_complete_committed_prefix() {
    let dashboards = Dashboards::new(Save::Accept);
    let k = testkit::kernel(modules(&dashboards)).await;
    let c = testkit::owner(&k);
    let id = install(&c).await;
    c.write(|tx| {
        tx.execute_batch(
            "CREATE TRIGGER block_final_update BEFORE UPDATE OF version ON market_installations
                          BEGIN SELECT RAISE(ABORT, 'synthetic failure'); END",
        )?;
        Ok(())
    })
    .unwrap();
    assert_eq!(update(&c, &id).await["outcome"], "recovery_required");
    c.write(|tx| {
        tx.execute_batch("DROP TRIGGER block_final_update")?;
        Ok(())
    })
    .unwrap();
    let r = review(&c, &id).await;
    assert_eq!(r["resolution"], json!({"kind":"verified_prefix", "part":null, "operation":null}));
    expect_conflict(&c, json!({"installation": id, "fingerprint": r["fingerprint"]})).await;
    assert_eq!(call(&c, "playbooks.change_continue", resolve(&id, &r)).await["outcome"], "updated");
    assert_eq!(dashboards.attempts(), [FIRST, UPDATED, LAST]);
    assert_eq!(audit(&c, &id)[0]["resolution"], r["resolution"]);
    assert_eq!(review(&c, &id).await, Value::Null);
    k.shutdown().await;
}

#[tokio::test]
async fn owner_edits_and_loss_of_the_source_vault_binding_invalidate_a_resolution() {
    for remove_binding in [false, true] {
        let dashboards = Dashboards::new(Save::RejectInsideWrite);
        let k = testkit::kernel(modules(&dashboards)).await;
        let c = testkit::owner(&k);
        let id = install(&c).await;
        assert_eq!(update(&c, &id).await["outcome"], "recovery_required");
        let r = review(&c, &id).await;
        assert_eq!(r["resolution"]["kind"], "unwritten_step");
        dashboards.fix();

        if remove_binding {
            c.write(|tx| {
                let change: String = tx.query_row(
                    "SELECT id FROM market_install_changes WHERE workspace_id=? AND installation=?",
                    [c.workspace()?, id.as_str().unwrap()],
                    |r| r.get(0),
                )?;
                Vault::remove_named(tx, &format!("market:playbook-change:{change}"))
            })
            .unwrap();
        } else {
            let prefix = r["actions"].as_array().unwrap().iter().find(|a| a["title"] == UPDATED).unwrap();
            call(&c, "dashboards.save", json!({"id": prefix["id"], "title": "Owner dashboard"})).await;
        }
        expect_conflict(&c, resolve(&id, &r)).await;
        let next = review(&c, &id).await;
        assert_eq!(next["resolution"], Value::Null);
        assert_eq!(next["can_discard"], false);
        if !remove_binding {
            assert!(next["actions"].as_array().unwrap().iter().any(|a| a["status"] == "changed_since"));
        }
        expect_conflict(&c, resolve(&id, &next)).await;
        assert!(audit(&c, &id).is_empty());
        k.shutdown().await;
    }
}
