use super::{call, engine, pair};
use chausar_kernel::people::agents::AgentLevel;
use chausar_kernel::{Actor, Autonomy, Code, Module, Reach, Setup, testkit};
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
    let (_, me) = call(&url, token, "people.me", json!({})).await;
    assert!(!me["ok"]["may"].as_array().unwrap().contains(&json!(READ)));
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
    assert!(log[0]["identity"]["actor_ref"].is_string());
    assert_eq!(log[0]["identity"]["actor_ref"], log[1]["identity"]["device_ref"]);
    assert_eq!(log[0]["identity"]["device_ref"], log[4]["identity"]["device_ref"]);
    assert_ne!(log[0]["identity"]["actor_ref"], log[0]["identity"]["device_ref"]);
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
    // Neither a later name for the actor nor a missing target can rewrite the snapshot.
    c.call("devices.rename", json!({"id":other["ok"]["device_id"],"name":"New owner desk"})).await.unwrap();
    c.write(|tx| {
        tx.execute("DELETE FROM devices WHERE id=? AND revoked_at IS NOT NULL", [id.as_str().unwrap()])?;
        Ok(())
    })
    .unwrap();
    assert_eq!(&c.call(READ, json!({})).await.unwrap(), log);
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
    let p = c.call("devices.pair_start", json!({"role":"member"})).await.unwrap();
    let (_, d) = pair(&url, p["code"].as_str().unwrap()).await;
    let token = d["ok"]["token"].as_str().unwrap();
    let (_, review) = call(&url, token, "devices.preview_leave_server", json!({})).await;
    let request = json!({"revision":review["ok"]["revision"]});
    assert_eq!(call(&url, token, "devices.leave_server", request).await.0, 200);
    assert_eq!(call(&url, token, "people.me", json!({})).await.0, 401);
    k.shutdown().await;
}

#[tokio::test]
async fn team_history_records_only_actual_levels_per_device_and_survives_renames_and_removal() {
    let (k, url, _) = engine().await;
    let team = testkit::owner(&k).call("devices.team_create", super::team_request()).await.unwrap();
    let ws = team["shared_id"].as_str().unwrap();
    let personal = team["first_id"].as_str().unwrap();
    let c = k.ctx(Actor::Owner, Some(ws));
    let mut invite = json!({"team_id":team["id"], "name":"Mina", "role":"member",
        "workspaces":[personal,ws]});
    let mut ids = Vec::new();
    for _ in 0..3 {
        let p = c.call("devices.pair_start", invite.clone()).await.unwrap();
        let (_, d) = pair(&url, p["code"].as_str().unwrap()).await;
        ids.push(d["ok"]["device_id"].as_str().unwrap().to_owned());
        invite["additional_device_for"] = json!(ids[0]);
    }
    c.call("devices.set_role", json!({"id":ids[1],"role":"viewer"})).await.unwrap();
    c.call("devices.rename", json!({"id":ids[2],"name":"Desk"})).await.unwrap();
    // The server test kernel has no agent module. Give it a workspace roster and one saved role.
    c.write(|tx| {
        tx.execute_batch(
            "CREATE TABLE agents(id TEXT PRIMARY KEY, workspace_id TEXT, name TEXT, state TEXT);",
        )?;
        tx.execute(
            "INSERT INTO agents VALUES ('agt_orders_111111',?1,'Orders','active'),
             ('agt_orders_222222',?1,'Orders','archived'),('agt_hidden',?2,'Personal draft','active')",
            [ws, personal],
        )?;
        tx.execute(
            "INSERT INTO device_custom_roles(id,workspace_id,name,agents) VALUES('sales',?,'Sales',?)",
            [ws, &json!({"agt_orders_111111":"view"}).to_string()],
        )?;
        Ok(())
    })
    .unwrap();
    c.call(
        "devices.apply_custom_roles",
        json!({"workspace_id":ws,"device_id":ids[2],
        "roles":[{"id":"sales","revision":1}], "reviewed_agents":{"agt_orders_111111":"view"}}),
    )
    .await
    .unwrap();
    let input = json!({"personal_id":personal});
    let review = c.call("devices.review_team_agents", input).await.unwrap();
    let limit = json!({"personal_id":personal,"revision":review["revision"],
        "limits":{"agt_orders_111111":"chat","agt_orders_222222":"none"}});
    let save = || c.call("devices.limit_team_agents", limit.clone());
    let history = || c.call(READ, json!({}));
    let old = history().await.unwrap();
    c.write(|tx| {
        tx.execute_batch(
            "CREATE TRIGGER fail_save BEFORE INSERT ON events WHEN NEW.kind='team_agents_limited'
            BEGIN SELECT RAISE(ABORT,'rollback'); END;",
        )?;
        Ok(())
    })
    .unwrap();
    assert!(save().await.is_err());
    assert_eq!(history().await.unwrap(), old);
    c.write(|tx| {
        tx.execute_batch("DROP TRIGGER fail_save")?;
        Ok(())
    })
    .unwrap();
    save().await.unwrap();
    save().await.unwrap();
    let log = history().await.unwrap();
    let changes = &log.as_array().unwrap()[..3];
    assert_eq!(log.as_array().unwrap().len(), old.as_array().unwrap().len() + 3);
    for row in changes {
        assert_eq!(row["kind"], "agents");
        for field in ["prior", "granted"] {
            assert_eq!(row[field]["rooms"], json!(["Shared studio"]));
        }
    }
    let snapshot = json!(changes).to_string();
    for private in
        [ws, personal, "Personal draft", "Mina notes", "agt_orders_", "Sales", &ids[0], &ids[1], &ids[2]]
    {
        assert!(!snapshot.contains(private), "{snapshot}");
    }
    let detail =
        |device: &str| &changes.iter().find(|r| r["device"] == device).unwrap()["granted"]["agent_changes"];
    let label = |id: &str| format!("Mina · {}", &id[id.len() - 6..]);
    let phone = detail(&label(&ids[0]));
    assert_eq!(
        phone["levels"],
        json!([
            {"name":"Orders · 111111","before":"manage","after":"chat"},
            {"name":"Orders · 222222","before":"manage","after":"none"}
        ])
    );
    assert_eq!(phone["new_agents_included"], false);
    assert_eq!(
        detail(&label(&ids[1]))["levels"],
        json!([
            {"name":"Orders · 222222","before":"view","after":"none"}
        ])
    );
    // Pinning a stricter custom role changes only what a later role expansion can grant.
    assert_eq!(detail("Desk"), &json!({"levels":[],"new_agents_included":null,"device_limit":"set"}));
    c.call("devices.set_agents", json!({"id":ids[0],"workspace_id":ws,"agents":null})).await.unwrap();
    let restored = history().await.unwrap();
    let reset = &restored[0]["granted"]["agent_changes"];
    assert_eq!(reset["new_agents_included"], true);
    assert_eq!(reset["device_limit"], "removed");
    assert_eq!(
        reset["levels"],
        json!([
            {"name":"Orders · 111111","before":"chat","after":"manage"},
            {"name":"Orders · 222222","before":"none","after":"manage"}
        ])
    );
    c.write(|tx| {
        tx.execute("UPDATE agents SET name='New name' WHERE id='agt_orders_111111'", [])?;
        tx.execute("DELETE FROM agents WHERE id='agt_orders_222222'", [])?;
        tx.execute("UPDATE workspaces SET name='New studio' WHERE id=?", [ws])?;
        tx.execute("UPDATE devices SET name='New phone' WHERE id=?", [&ids[0]])?;
        Ok(())
    })
    .unwrap();
    assert_eq!(history().await.unwrap(), restored);
    k.shutdown().await;
}

#[tokio::test]
async fn future_only_changes_legacy_rows_and_ineffective_role_edits_are_distinct() {
    let (k, url, _) = engine().await;
    let ws = testkit::first_workspace(&k);
    let c = testkit::owner(&k);
    let p = c.call("devices.pair_start", json!({"role":"member"})).await.unwrap();
    let (_, d) = pair(&url, p["code"].as_str().unwrap()).await;
    let id = &d["ok"]["device_id"];
    c.write(|tx| {
        tx.execute_batch(
            "CREATE TABLE agents(id TEXT PRIMARY KEY, workspace_id TEXT, name TEXT);
            INSERT INTO device_access_history(at,kind,device,prior,granted)
            SELECT at,'agents',device,granted,granted FROM device_access_history WHERE kind='joined';",
        )?;
        Ok(())
    })
    .unwrap();
    for _ in 0..2 {
        c.call("devices.set_agents", json!({"id":id,"workspace_id":ws,"agents":{}})).await.unwrap();
    }
    c.call(
        "devices.apply_custom_roles",
        json!({"device_id":id,"workspace_id":ws,"roles":[],"reviewed_agents":{}}),
    )
    .await
    .unwrap();
    let log = c.call(READ, json!({})).await.unwrap();
    assert_eq!(log.as_array().unwrap().len(), 3, "{log}");
    assert_eq!(
        log[0]["granted"]["agent_changes"],
        json!({"levels":[],"new_agents_included":false,"device_limit":"set"})
    );
    assert_eq!(log[1]["kind"], "agents");
    assert!(log[1].get("identity").is_none());
    assert!(log[1]["granted"].get("agent_changes").is_none());
    k.shutdown().await;
}

#[tokio::test]
async fn a_paired_owner_must_still_be_an_owner_when_reading_agent_history() {
    let (k, url, _) = engine().await;
    let host = testkit::owner(&k);
    let ws = testkit::first_workspace(&k);
    let p = host.call("devices.pair_start", json!({"name":"Remote desk","role":"owner"})).await.unwrap();
    let (_, d) = pair(&url, p["code"].as_str().unwrap()).await;
    let id = d["ok"]["device_id"].as_str().unwrap();
    let remote = host.clone().with_device(Some(id), false);
    let p = host.call("devices.pair_start", json!({"role":"member"})).await.unwrap();
    let (_, member) = pair(&url, p["code"].as_str().unwrap()).await;
    let phone = member["ok"]["device_id"].as_str().unwrap();
    host.write(|tx| {
        tx.execute_batch("CREATE TABLE agents(id TEXT PRIMARY KEY, workspace_id TEXT, name TEXT);")?;
        tx.execute("INSERT INTO agents VALUES('stock',?,'Private inventory')", [&ws])?;
        tx.execute(
            "INSERT INTO device_custom_roles(id,workspace_id,name,agents) VALUES('dispatch',?,'Dispatch',?)",
            [&ws, &json!({"stock":"chat"}).to_string()],
        )?;
        Ok(())
    })
    .unwrap();
    remote
        .call(
            "devices.apply_custom_roles",
            json!({
                "workspace_id":ws, "device_id":phone,
                "roles":[{"id":"dispatch","revision":1}], "reviewed_agents":{"stock":"chat"}
            }),
        )
        .await
        .unwrap();
    let effective = || host.read(|db| Ok(k.scope_in(db, phone, &ws)?.unwrap().level("stock"))).unwrap();
    assert_eq!(effective(), AgentLevel::Chat);
    remote.call("devices.set_role", json!({"id":phone,"role":"viewer"})).await.unwrap();
    assert_eq!(effective(), AgentLevel::View);
    let saved = remote.call(READ, json!({})).await.unwrap();
    assert_eq!(saved[1]["changed_by"], "Remote desk");
    assert_eq!(
        saved[1]["granted"]["agent_changes"]["levels"],
        json!([{"name":"Private inventory","before":"chat","after":"view"}])
    );
    let other = host.call("workspaces.create", json!({"name":"Other shop","kind":"business"})).await.unwrap();
    host.call("devices.set_workspaces", json!({"id":phone,"workspaces":[other["id"]]})).await.unwrap();
    assert_eq!(effective(), AgentLevel::None);
    let log = host.call(READ, json!({})).await.unwrap();
    assert_eq!(
        log[1]["granted"]["agent_changes"]["levels"],
        json!([{"name":"Private inventory","before":"view","after":"none"}])
    );
    assert!(!log[1].to_string().contains("Other shop"));
    // A call admitted before a downgrade or revocation may still have the original actor.
    let direct = host.clone().with_device(Some(id), true);
    host.call("devices.set_role", json!({"id":id,"role":"member","workspaces":[ws]})).await.unwrap();
    for stale in [&remote, &direct, &host.clone().with_paired(true)] {
        assert_eq!(stale.call(READ, json!({})).await.unwrap_err().code, Code::Denied);
    }
    host.call("devices.set_role", json!({"id":id,"role":"owner"})).await.unwrap();
    host.call("devices.revoke", json!({"id":id})).await.unwrap();
    assert_eq!(direct.call(READ, json!({})).await.unwrap_err().code, Code::Denied);
    assert!(host.call(READ, json!({})).await.unwrap().as_array().unwrap().contains(&saved[1]));
    k.shutdown().await;
}
