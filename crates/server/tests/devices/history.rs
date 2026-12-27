use super::{call, engine, pair};
use chausar_kernel::{Actor, Autonomy, Module, Reach, Setup, testkit};
use chausar_server::ServerModule;
use serde_json::json;

const READ: &str = "devices.history";

#[tokio::test]
async fn owners_see_grants_at_the_time_of_change_without_codes_addresses_or_tokens() {
    let (k, url, owner) = engine().await;
    let ws = testkit::first_workspace(&k);
    let c = testkit::owner(&k);
    let p = c.call("devices.pair_start", json!({"role":"viewer","workspaces":[ws]})).await.unwrap();
    let code = p["code"].as_str().unwrap();
    let (_, d) = pair(&url, code).await;
    let id = &d["ok"]["device_id"];
    let token = d["ok"]["token"].as_str().unwrap();
    assert_eq!(call(&url, token, READ, json!({})).await.0, 403);
    c.call("devices.rename", json!({"id":id,"name":"Desk"})).await.unwrap();
    for _ in 0..2 {
        c.call("devices.set_role", json!({"id":id,"role":"member"})).await.unwrap();
    }
    assert_eq!(call(&url, token, READ, json!({})).await.0, 403);
    c.call("devices.set_workspaces", json!({"id":id,"every":true})).await.unwrap();
    let (_, p) = call(&url, &owner, "devices.pair_start", json!({"name":"Other owner","role":"owner"})).await;
    let (_, other) = pair(&url, p["ok"]["code"].as_str().unwrap()).await;
    let admin = other["ok"]["token"].as_str().unwrap();
    assert_eq!(call(&url, admin, "devices.revoke", json!({"id":id})).await.0, 200);
    let (status, result) = call(&url, admin, READ, json!({})).await;
    assert_eq!(status, 200, "{result}");
    let log = &result["ok"];
    assert_eq!(log.as_array().unwrap().len(), 5, "{log}");
    assert_eq!(log[0]["kind"], "removed");
    assert_eq!(log[0]["changed_by"], "Other owner");
    assert_eq!(log[0]["device"], "Desk");
    assert_eq!(log[1]["kind"], "joined");
    assert_eq!(log[2]["kind"], "workspaces");
    assert_eq!(log[2]["prior"]["rooms"].as_array().unwrap().len(), 1);
    assert!(log[2]["granted"]["rooms"].is_null());
    assert_eq!(log[3]["granted"]["role"], "member");
    assert_eq!(log[3]["prior"]["role"], "viewer");
    assert_eq!(log[4]["device"], "Test phone");
    for private in [token, code, admin, "127.0.0.1", id.as_str().unwrap(), &ws] {
        assert!(!log.to_string().contains(private));
    }
    k.shutdown().await;
}

#[tokio::test]
async fn only_the_last_five_hundred_changes_survive_even_when_the_clock_does_not_move() {
    let (k, url, _) = engine().await;
    let c = testkit::owner(&k);
    let p = c.call("devices.pair_start", json!({"role":"viewer"})).await.unwrap();
    let (_, d) = pair(&url, p["code"].as_str().unwrap()).await;
    let id = &d["ok"]["device_id"];
    for i in 0..501 {
        let role = if i % 2 == 0 { "member" } else { "viewer" };
        c.call("devices.set_role", json!({"id":id,"role":role})).await.unwrap();
    }
    let token = d["ok"]["token"].as_str().unwrap();
    assert_eq!(call(&url, token, "devices.sign_out", json!({})).await.0, 200);
    let log = c.call(READ, json!({})).await.unwrap();
    assert_eq!(log.as_array().unwrap().len(), 500);
    assert_eq!(log[0]["kind"], "left");
    assert_eq!(log[0]["changed_by"], "Test phone");
    assert_eq!(log[0]["seq"], 503);
    assert_eq!(log[499]["seq"], 4);
    let count: i64 = c
        .read(|db| Ok(db.query_row("SELECT count(*) FROM device_access_history", [], |r| r.get(0))?))
        .unwrap();
    assert_eq!(count, 500);
    k.shutdown().await;
}

struct Level(Autonomy);
impl Module for Level {
    fn name(&self) -> &'static str {
        "fictional"
    }
    fn register(&self, s: &mut Setup) {
        let level = self.0;
        s.autonomy(move |_, _, _| Ok(level));
    }
}

#[tokio::test]
async fn history_is_never_available_to_automation() {
    use Autonomy::*;
    for autonomy in [Suggest, Prepare, WithinLimits, Autonomous] {
        let k = testkit::kernel(vec![Box::new(ServerModule::default()), Box::new(Level(autonomy))]).await;
        let workflow = Actor::Workflow {
            workflow_id: "fiction".into(),
            run_id: "run".into(),
            step: None,
            reach: Some(Reach { autonomy, agents: vec![], tools: None, author: None }),
        };
        let ws = testkit::first_workspace(&k);
        for actor in [
            testkit::agent(&k, "fiction"),
            k.ctx(workflow, Some(&ws)),
            k.ctx(Actor::system("fiction"), Some(&ws)),
        ] {
            assert!(actor.call(READ, json!({})).await.is_err());
        }
        k.shutdown().await;
    }
}

#[tokio::test]
async fn damaged_history_does_not_block_revocation() {
    let (k, url, owner) = engine().await;
    let c = testkit::owner(&k);
    let p = c.call("devices.pair_start", json!({"role":"viewer"})).await.unwrap();
    let (_, d) = pair(&url, p["code"].as_str().unwrap()).await;
    let token = d["ok"]["token"].as_str().unwrap();
    c.write(|tx| {
        tx.execute("UPDATE device_access_history SET granted='not json'", [])?;
        Ok(())
    })
    .unwrap();
    assert_eq!(c.call(READ, json!({})).await.unwrap(), json!([]));
    c.write(|tx| {
        tx.execute("CREATE TRIGGER fail_log BEFORE INSERT ON device_access_history BEGIN SELECT RAISE(ABORT,'offline'); END",[])?;
        Ok(())
    }).unwrap();
    assert_eq!(call(&url, &owner, "devices.revoke", json!({"id":d["ok"]["device_id"]})).await.0, 200);
    assert_ne!(call(&url, token, "people.me", json!({})).await.0, 200);
    k.shutdown().await;
}
