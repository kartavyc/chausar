//! Actual scopes and device roles with invented paired users and no provider.
use chausar_kernel::{Actor, Code, Ctx, Kernel, Role, testkit};
use serde_json::{Value, json};

struct Team {
    k: Kernel,
    host: Ctx,
    member: Ctx,
    viewer: Ctx,
    ws: String,
    private: String,
}

async fn team() -> Team {
    let k = testkit::kernel(chausar_engine::modules()).await;
    for name in ["tasks.assigned", "tasks.people", "tasks.create_for_person", "tasks.assign_person"] {
        let op = k.ops().get(name).unwrap();
        assert!(!op.spec.agent);
        assert!(!op.owners_only());
    }
    let private = testkit::first_workspace(&k);
    let ws = k
        .ctx(Actor::Owner, None)
        .call("workspaces.create", json!({"name":"Placement","kind":"business"}))
        .await
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    k.db()
        .write(|tx| {
            for (id, name, role, room) in [
                ("dev_m1", "Asha", "member", &ws),
                ("dev_m2", "Meera", "member", &ws),
                ("dev_v", "Viewer", "viewer", &ws),
                ("dev_p", "Private user", "member", &private),
            ] {
                tx.execute(
                    "INSERT INTO devices(id,name,role,token_hash,created_at,workspaces) VALUES(?,?,?, ?,0,?)",
                    [id, name, role, id, &json!([room]).to_string()],
                )?;
            }
            Ok(())
        })
        .unwrap();
    let host = k.ctx(Actor::Owner, Some(&ws));
    let member = k.ctx(Actor::Person { device_id: "dev_m1".into(), role: Role::Member }, Some(&ws));
    let viewer = k.ctx(Actor::Person { device_id: "dev_v".into(), role: Role::Viewer }, Some(&ws));
    Team { k, host, member, viewer, ws, private }
}

async fn people(c: &Ctx) -> Vec<Value> {
    c.call("tasks.people", json!({})).await.unwrap().as_array().unwrap().to_vec()
}

fn give(task: &Value, person: Option<&Value>) -> Value {
    let choice = person.map_or_else(|| json!({"action":"clear"}), |p| json!({"action":"assign","person":p}));
    json!({"id":task["id"],"choice":choice,"expected":{"expected_responsibility":task["responsibility"]["revision"],
    "expected_state":task["state"],"expected_attempts":task["attempts"],"expected_update":task["updated_at"],"expected_run":task["run_id"],"expected_agent":task["agent_id"]}})
}

async fn mine(c: &Ctx) -> Vec<Value> {
    c.call("tasks.board", json!({"focus":"mine"})).await.unwrap()["tasks"].as_array().unwrap().to_vec()
}

async fn alerts(c: &Ctx) -> Vec<Value> {
    c.call("notices.list", json!({})).await.unwrap()["list"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|n| n["kind"] == "assigned")
        .cloned()
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn one_person_can_pass_responsibility_and_old_choices_cannot_reclaim_or_complete_it() {
    let t = team().await;
    let other = t.k.ctx(Actor::Person { device_id: "dev_m2".into(), role: Role::Member }, Some(&t.ws));
    let list = people(&t.member).await;
    assert_eq!(list.len(), 3);
    assert!(!json!(list).to_string().contains("dev_"));
    let asha = list.iter().find(|p| p["mine"] == true).unwrap();
    let meera = list.iter().find(|p| p["name"] == "Meera").unwrap();
    let private = t.k.ctx(Actor::Owner, Some(&t.private));
    let private_person = &people(&private).await[1];
    let new = |person: &Value| json!({"person":person,"task":{"title":"Interview dates"}});
    for (ctx, person) in [(&t.host, private_person), (&t.member, meera), (&t.viewer, asha)] {
        assert!(ctx.call("tasks.create_for_person", new(person)).await.is_err());
    }
    assert_eq!(t.host.call("tasks.list", json!({})).await.unwrap(), json!([]));
    let task = t.host.call("tasks.create_for_person", new(asha)).await.unwrap();
    assert_eq!(task["state"], "todo");
    assert_eq!(task["attempts"], 0);
    assert_eq!(mine(&t.member).await.len(), 1);
    assert_eq!(mine(&other).await.len(), 0);
    assert!(mine(&t.viewer).await.is_empty());
    let notes = alerts(&t.member).await;
    assert_eq!(notes.len(), 1);
    assert!(!notes[0].to_string().contains("Interview dates"));
    assert!(notes[0]["path"].as_str().unwrap().contains(&t.ws));
    assert!(alerts(&other).await.is_empty());
    assert!(alerts(&private).await.is_empty());
    let stale = give(&task, None);
    assert!(private.call("tasks.assign_person", stale.clone()).await.is_err());
    for c in [&other, &t.viewer] {
        assert!(c.call("tasks.assign_person", stale.clone()).await.is_err());
    }
    let updated = t.member.call("tasks.assign_person", give(&task, Some(meera))).await.unwrap();
    assert!(mine(&t.member).await.is_empty());
    assert!(alerts(&t.member).await.is_empty());
    assert_eq!(mine(&other).await.len(), 1);
    assert_eq!(alerts(&other).await.len(), 1);
    assert_eq!(t.host.call("tasks.assign_person", stale.clone()).await.unwrap_err().code, Code::Conflict);
    assert_eq!(
        t.host
            .call("tasks.update", json!({"id":task["id"],"event":"finish","expected":stale["expected"]}))
            .await
            .unwrap_err()
            .code,
        Code::Conflict
    );
    let clear = other.call("tasks.assign_person", give(&updated, None)).await.unwrap();
    assert!(alerts(&other).await.is_empty());
    assert!(clear["responsibility"]["person_key"].is_null());
    let claim = t.member.call("tasks.assign_person", give(&clear, Some(asha))).await.unwrap();
    assert!(alerts(&t.member).await.is_empty());
    assert_eq!(mine(&t.member).await.len(), 1);
    assert_eq!(
        other.call("tasks.assign_person", give(&clear, Some(meera))).await.unwrap_err().code,
        Code::Conflict
    );
    assert!(
        t.host.call("tasks.board", json!({"focus":"unassigned"})).await.unwrap()["tasks"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    let result=t.member.call("tasks.update",json!({"id":claim["id"],"event":"finish","result":"Friday","expected":give(&claim,None)["expected"]})).await.unwrap();
    assert_eq!(result["result"], "Friday");
    assert!(mine(&t.member).await.is_empty());
    assert!(t.host.call("tasks.assign_person", give(&result, None)).await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_returning_device_does_not_inherit_old_responsibilities() {
    let t = team().await;
    let owner = t.k.ctx(Actor::Owner, None);
    let assignment = people(&t.member).await.into_iter().find(|p| p["mine"] == true).unwrap();
    t.host
        .call("tasks.create_for_person", json!({"person":assignment,"task":{"title":"Shared work"}}))
        .await
        .unwrap();
    owner.call("devices.set_workspaces", json!({"id":"dev_m1","workspaces":[t.ws,t.private]})).await.unwrap();
    assert_eq!(mine(&t.member).await.len(), 1);
    owner.call("devices.set_workspaces", json!({"id":"dev_m1","workspaces":[t.private]})).await.unwrap();
    owner.call("devices.set_workspaces", json!({"id":"dev_m1","workspaces":[t.ws]})).await.unwrap();
    assert!(mine(&t.member).await.is_empty());
    assert!(alerts(&t.member).await.is_empty());
    assert!(
        t.host
            .call("tasks.create_for_person", json!({"person":assignment,"task":{"title":"Stale"}}))
            .await
            .is_err()
    );
    let current = people(&t.member).await.into_iter().find(|p| p["mine"] == true).unwrap();
    t.host.call("tasks.create_for_person", json!({"person":current,"task":{"title":"Fresh"}})).await.unwrap();
    owner.call("devices.set_role", json!({"id":"dev_m1","role":"viewer"})).await.unwrap();
    assert!(mine(&t.member).await.is_empty());
    owner.call("devices.set_role", json!({"id":"dev_m1","role":"member"})).await.unwrap();
    assert!(mine(&t.member).await.is_empty());
    assert_ne!(
        current["key"],
        people(&t.member).await.into_iter().find(|p| p["mine"] == true).unwrap()["key"]
    );
}
