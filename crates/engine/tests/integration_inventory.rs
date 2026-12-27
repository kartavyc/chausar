//! The desktop's aggregate view uses explicit team rooms and saved integration status.

use chausar_kernel::kernel::Reach;
use chausar_kernel::policy::Autonomy;
use chausar_kernel::rusqlite::params;
use chausar_kernel::{Actor, Clock, Code, Ctx, Role, testkit};
use serde_json::{Value, json};

const OP: &str = "connections.inventory";

async fn team(owner: &Ctx, label: &str) -> [String; 3] {
    let team = owner
        .call(
            "devices.team_create",
            json!({
                "id": format!("team-{label}"),
                "shared": {"name": format!("{label} shared")},
                "first_name": "Fictional member one",
                "first": {"name": format!("{label} personal one")},
                "second_name": "Fictional member two",
                "second": {"name": format!("{label} personal two")}
            }),
        )
        .await
        .unwrap();
    ["shared_id", "first_id", "second_id"].map(|key| team[key].as_str().unwrap().to_owned())
}

async fn report(c: &Ctx) -> Value {
    c.call(OP, json!({})).await.unwrap()
}

#[tokio::test]
async fn each_team_sees_its_own_counts_without_names_or_account_details() {
    let k = testkit::open(testkit::temp_home(), Clock::System, chausar_engine::modules());
    let owner = testkit::owner(&k);
    let [shared, first, second] = team(&owner, "workshop").await;
    let [other, _, other_personal] = team(&owner, "studio").await;
    let independent = testkit::first_workspace(&k);
    assert!(report(&owner).await.is_null());
    assert_eq!(
        report(&k.ctx(Actor::Owner, Some(&shared))).await,
        json!({"workspaces":3,"connected_members":0,"shared":0,"rows":[]})
    );

    k.db()
        .write(|tx| {
            for (i, (ws, connector, state, orphaned)) in [
                (&shared, "gmail", "ready", 0),
                (&shared, "gmail", "ready", 0),
                (&shared, "slack", "ready", 0),
                (&first, "gmail", "ready", 0),
                (&first, "gmail", "ready", 0),
                (&second, "gmail", "ready", 0),
                (&first, "person-a@example.test", "ready", 0),
                (&first, "person-b@example.test", "ready", 0),
                (&second, "person-c@example.test", "ready", 0),
                (&first, "slack", "expired", 0),
                (&shared, "slack", "removed", 0),
                (&first, "slack", "ready", 1),
                (&other_personal, "slack", "ready", 0),
                (&independent, "slack", "ready", 0),
            ]
            .into_iter()
            .enumerate()
            {
                tx.execute(
                    "INSERT INTO connections(id,workspace_id,connector,label,method,state,account,scopes,config,orphaned,created_at,updated_at)
                     VALUES(?,?,?,'Fictional account label','api_key',?,'{\"email\":\"account@example.test\"}',
                       '[]','{\"base_url\":\"https://account.example.test\"}',?,0,0)",
                    params![format!("fixture-app-{i}"), ws, connector, state, orphaned],
                )?;
            }
            for (id, ws, enabled, state, offer) in [
                ("shared", &shared, true, "added", None),
                ("private-one", &second, true, "ready", None),
                ("private-two", &second, true, "added", None),
                ("switched-off", &first, false, "ready", None),
                ("removed", &first, true, "removed", None),
                ("revoked-offer", &first, true, "ready", Some("old-offer")),
                ("independent", &independent, true, "ready", None),
            ] {
                tx.execute(
                    "INSERT INTO mcp_servers(id,workspace_id,name,title,transport,state,tools,effects,origin,
                        enabled,offer_id,created_at,updated_at)
                     VALUES(?,?,'private-server','Fictional server title','{\"kind\":\"http\",\"url\":\"https://server.example.test\"}',
                        ?,'[]','{}','owner',?,?,0,0)",
                    params![id, ws, state, enabled, offer],
                )?;
            }
            Ok(())
        })
        .unwrap();

    for ws in [&shared, &first, &second] {
        assert_eq!(
            report(&k.ctx(Actor::Owner, Some(ws))).await,
            json!({
                "workspaces": 3, "connected_members": 2, "shared": 4,
                "rows": [
                    {"kind":"app","provider":null,"connected_members":2,"shared":0},
                    {"kind":"app","provider":"Gmail","connected_members":2,"shared":2},
                    {"kind":"app","provider":"Slack","connected_members":0,"shared":1},
                    {"kind":"tool_server","provider":null,"connected_members":1,"shared":1}
                ]
            })
        );
    }
    assert!(report(&owner).await.is_null());
    assert_eq!(
        report(&k.ctx(Actor::Owner, Some(&other))).await,
        json!({"workspaces":3,"connected_members":1,"shared":0,
            "rows":[{"kind":"app","provider":"Slack","connected_members":1,"shared":0}]})
    );
    owner.call("workspaces.archive", json!({"id": second})).await.unwrap();
    assert!(report(&k.ctx(Actor::Owner, Some(&second))).await.is_null());
    k.db().write(|tx| chausar_kernel::hold::put(tx, &first, chausar_kernel::hold::Why::Left)).unwrap();
    let active = report(&k.ctx(Actor::Owner, Some(&shared))).await;
    assert_eq!(active["workspaces"], 1);
    assert_eq!(active["connected_members"], 0);
    assert_eq!(active["shared"], 4);
    k.shutdown().await;
}

#[tokio::test]
async fn only_current_owners_can_read_the_inventory() {
    let k = testkit::open(testkit::temp_home(), Clock::System, chausar_engine::modules());
    let [shared, first, _] = team(&testkit::owner(&k), "access").await;
    k.db()
        .write(|tx| {
            for (device, role, workspaces) in [
                ("fixture-viewer", "viewer", json!([shared]).to_string()),
                ("fixture-member", "member", json!([shared, first]).to_string()),
                ("fixture-admin", "owner", "*".into()),
            ] {
                tx.execute(
                    "INSERT INTO devices(id,name,role,token_hash,created_at,workspaces) VALUES(?,?,?,?,0,?)",
                    params![
                        device,
                        device,
                        role,
                        device,
                        workspaces.as_str().map(str::to_owned).unwrap_or(workspaces.to_string())
                    ],
                )?;
            }
            Ok(())
        })
        .unwrap();

    let reject = |actor| async {
        let c = k.ctx(actor, Some(&shared));
        assert_eq!(c.call(OP, json!({})).await.unwrap_err().code, Code::Denied);
        assert_eq!(
            c.call("tools.call", json!({"name": OP,"input":{}})).await.unwrap_err().code,
            Code::Denied
        );
    };
    for (device, role) in [("fixture-viewer", Role::Viewer), ("fixture-member", Role::Member)] {
        let actor = Actor::Person { device_id: device.into(), role };
        let me = k.ctx(actor.clone(), Some(&shared)).call("people.me", json!({})).await.unwrap();
        assert!(!me["may"].as_array().unwrap().contains(&json!(OP)));
        reject(actor).await;
    }
    reject(Actor::system("inventory-fixture")).await;
    reject(Actor::Agent { agent_id: "agt_fixture".into(), run_id: "run_fixture".into() }).await;
    for autonomy in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        reject(Actor::Workflow {
            workflow_id: "workflow_fixture".into(),
            run_id: "run_fixture".into(),
            step: None,
            reach: Some(Reach { autonomy, agents: vec![], tools: None, author: None }),
        })
        .await;
    }

    let admin = k.ctx(Actor::Owner, Some(&shared)).with_device(Some("fixture-admin"), true);
    assert_eq!(report(&admin).await["workspaces"], 3);
    let unprotected = k.ctx(Actor::Owner, Some(&shared)).with_device(Some("fixture-admin"), false);
    assert_eq!(unprotected.call(OP, json!({})).await.unwrap_err().code, Code::Denied);
    k.db()
        .write(|tx| {
            tx.execute("UPDATE devices SET role='member' WHERE id='fixture-admin'", [])?;
            Ok(())
        })
        .unwrap();
    assert_eq!(admin.call(OP, json!({})).await.unwrap_err().code, Code::Denied);
    k.shutdown().await;
}
