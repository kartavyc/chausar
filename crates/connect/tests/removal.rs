//! Two windows can review the same saved account. The write must still belong
//! to the reviewed installation after the last UI read, even in one clock tick.
mod common;

use chausar_connect::connection::secret_name;
use chausar_kernel::{Actor, Autonomy, Code, Ctx, Reach, Role, Secret, testkit};
use common::{kernel, ready_connection};
use serde_json::{Value, json};

const DISCONNECT: &str = "connections.remove";
const REMOVE: &str = "mcp.remove";

async fn review(c: &Ctx, op: &str, id: &str) -> Value {
    let list = if op == REMOVE { "mcp.list" } else { "connections.list" };
    let rows = c.call(list, json!({})).await.unwrap();
    let row = rows.as_array().unwrap().iter().find(|x| x["id"] == id).unwrap();
    assert!(!row.to_string().contains("fictional-value"));
    if op == DISCONNECT {
        assert_eq!(*row, c.call("connections.get", json!({"id":id})).await.unwrap());
    }
    assert_eq!(row["removal_review"].as_str().unwrap().len(), 64);
    json!({"id":id,"review":row["removal_review"]})
}

async fn server(c: &Ctx) -> String {
    let s = c
        .call("mcp.add", json!({"name":"Archive","transport":{"kind":"http","url":"http://127.0.0.1:1/mcp"}}))
        .await
        .unwrap();
    s["id"].as_str().unwrap().into()
}

async fn conflict(c: &Ctx, op: &str, input: &Value) {
    let error = c.call(op, input.clone()).await.unwrap_err();
    assert_eq!(error.code, Code::Conflict, "{error:?}");
    assert!(!format!("{error:?}").contains("fictional-value"));
}

#[tokio::test]
async fn aliases_grants_and_same_tick_replacements_cannot_redirect_a_disconnect() {
    let k = kernel(None).await;
    let c = testkit::owner(&k);
    let target = ready_connection(&k, "gmail", "desk@example.test");
    let sibling = ready_connection(&k, "gmail", "desk@example.test");
    let key = secret_name(&target, "access_token");
    let other = secret_name(&sibling, "access_token");
    c.write(|tx| {
        k.vault().put(tx, &key, &Secret::new("fictional-value-a"))?;
        k.vault().put(tx, &other, &Secret::new("fictional-value-b"))
    })
    .unwrap();
    let old = review(&c, DISCONNECT, &target).await;
    conflict(&c, DISCONNECT, &json!({"id":sibling,"review":old["review"]})).await;

    for sql in [
        "UPDATE connections SET account=json_set(account,'$.id','different') WHERE id=?",
        "UPDATE connections SET account=json_set(account,'$.email','alias@example.test') WHERE id=?",
        "UPDATE connections SET scopes='[\"mail.read\"]' WHERE id=?",
        "UPDATE connections SET config='{\"region\":\"other\"}' WHERE id=?",
        "UPDATE connections SET updated_at=updated_at+1 WHERE id=?",
    ] {
        let seen = review(&c, DISCONNECT, &target).await;
        c.write(|tx| Ok(tx.execute(sql, [&target])?)).unwrap();
        conflict(&c, DISCONNECT, &seen).await;
        assert!(k.vault().get(&key).unwrap().is_some());
    }
    let seen = review(&c, DISCONNECT, &target).await;
    c.write(|tx| k.vault().put(tx, &key, &Secret::new("fictional-value-new"))).unwrap();
    conflict(&c, DISCONNECT, &seen).await;
    let latest = review(&c, DISCONNECT, &target).await;
    assert_eq!(c.call(DISCONNECT, latest.clone()).await.unwrap()["ok"], true);
    assert!(c.call(DISCONNECT, latest).await.is_err());
    assert!(k.vault().get(&key).unwrap().is_none());
    assert!(k.vault().get(&other).unwrap().is_some());
    assert_eq!(c.call("connections.list", json!({})).await.unwrap()[0]["id"], sibling);
    k.shutdown().await;
}

#[tokio::test]
async fn a_reconnected_named_server_needs_its_own_new_review() {
    let k = kernel(None).await;
    let c = testkit::owner(&k);
    let root = server(&c).await;
    let mut ids = vec![];
    for label in ["Shop", "Studio"] {
        let s = c
            .call(
                "mcp.add_account",
                json!({"id":root,"label":label,"token":format!("fictional-value-{label}")}),
            )
            .await
            .unwrap();
        ids.push(s["id"].as_str().unwrap().to_owned());
    }
    let id = &ids[0];
    let key = |id: &str| format!("mcp:{id}:header:Authorization");
    let old = review(&c, REMOVE, id).await;
    for other in [&root, &ids[1]] {
        conflict(&c, REMOVE, &json!({"id":other,"review":old["review"]})).await;
    }
    c.write(|tx| Ok(tx.execute("UPDATE mcp_servers SET event_epoch=event_epoch+1 WHERE id=?", [id])?))
        .unwrap();
    conflict(&c, REMOVE, &old).await;
    let current = review(&c, REMOVE, id).await;
    c.write(|tx| {
        tx.execute(
            "UPDATE mcp_servers SET transport=json_set(transport,'$.url','http://127.0.0.1:2/mcp') WHERE id=?",
            [id],
        )?;
        Ok(())
    }).unwrap();
    conflict(&c, REMOVE, &current).await;
    let changed = review(&c, REMOVE, id).await;
    c.call("mcp.select_tools", json!({"id":root,"tools":[]})).await.unwrap();
    conflict(&c, REMOVE, &changed).await;
    assert!(k.vault().get(&key(id)).unwrap().is_some());
    let latest = review(&c, REMOVE, id).await;
    assert_eq!(c.call(REMOVE, latest.clone()).await.unwrap()["ok"], true);
    assert!(c.call(REMOVE, latest).await.is_err());
    assert!(k.vault().get(&key(id)).unwrap().is_none());
    assert!(k.vault().get(&key(&ids[1])).unwrap().is_some());
    let list = c.call("mcp.list", json!({})).await.unwrap();
    assert_eq!(list.as_array().unwrap().len(), 2);
    assert!(list.as_array().unwrap().iter().any(|s| s["id"] == root));
    k.shutdown().await;
}

#[tokio::test]
async fn a_change_at_write_admission_is_seen_and_the_whole_write_rolls_back() {
    let k = kernel(None).await;
    let c = testkit::owner(&k);
    let direct = ready_connection(&k, "gmail", "desk@example.test");
    let mcp = server(&c).await;
    for (op, id, sql) in [
        (DISCONNECT, direct, "UPDATE connections SET scopes='[\"changed\"]' WHERE id=?"),
        (REMOVE, mcp, "UPDATE mcp_servers SET event_epoch=event_epoch+1 WHERE id=?"),
    ] {
        let seen = review(&c, op, &id).await;
        // The kernel's transaction hook runs after every preflight read. This
        // forces the exact ordering without timers or a second SQLite writer.
        let target = id.clone();
        let concurrent = c.clone().with_write_check(move |db| {
            assert_eq!(db.execute(sql, [&target])?, 1);
            Ok(())
        });
        conflict(&concurrent, op, &seen).await;
        assert_eq!(review(&c, op, &id).await, seen);
        c.call(op, seen).await.unwrap();
    }
    k.shutdown().await;
}

#[tokio::test]
async fn owner_only_workspace_scoped_and_no_downgrade_for_malformed_reviews() {
    let k = kernel(None).await;
    let c = testkit::owner(&k);
    let other = c.call("workspaces.create", json!({"name":"Studio","kind":"business"})).await.unwrap();
    let elsewhere = k.ctx(Actor::Owner, other["id"].as_str());
    let ws = c.workspace().ok();
    let mut denied = vec![
        testkit::agent(&k, "helper"),
        k.ctx(Actor::system("test"), ws),
        k.ctx(Actor::Person { device_id: "desk".into(), role: Role::Member }, ws),
        c.clone().with_paired(true),
    ];
    for autonomy in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        denied.push(k.ctx(
            Actor::Workflow {
                workflow_id: "fixture".into(),
                run_id: "run".into(),
                step: None,
                reach: Some(Reach { autonomy, agents: vec![], tools: None, author: None }),
            },
            ws,
        ));
    }
    for (op, id) in
        [(DISCONNECT, ready_connection(&k, "gmail", "desk@example.test")), (REMOVE, server(&c).await)]
    {
        let seen = review(&c, op, &id).await;
        assert_eq!(elsewhere.call(op, seen.clone()).await.unwrap_err().code, Code::NotFound);
        for input in
            [json!({"id":id,"review":null}), json!({"id":id,"review":""}), json!({"id":id,"reveiw":"bad"})]
        {
            assert!(c.call(op, input).await.is_err());
        }
        for actor in &denied {
            for input in [seen.clone(), json!({"id":id})] {
                let e = actor.call(op, input).await.unwrap_err();
                assert!(matches!(e.code, Code::Denied | Code::NotFound), "{e:?}");
            }
        }
        assert_eq!(review(&c, op, &id).await, seen);
        // Existing owner scripts call with an explicit ID and no review.
        c.clone().with_local_script().call(op, json!({"id":id})).await.unwrap();
    }
    assert_eq!(c.call("approvals.list", json!({})).await.unwrap(), json!([]));
    k.shutdown().await;
}

#[tokio::test]
async fn revoked_and_reinstated_access_needs_a_fresh_owner_review() {
    let k = testkit::kernel(vec![
        Box::new(chausar_server::ServerModule::default()),
        Box::new(chausar_connect::Connect::default()),
    ])
    .await;
    let host = testkit::owner(&k);
    let team = host
        .call(
            "devices.team_create",
            json!({
                "id":"team-removal","shared":{"name":"Studio"},
                "first_name":"Asha","first":{"name":"Shop"},
                "second_name":"Mira","second":{"name":"Library"}
            }),
        )
        .await
        .unwrap();
    let c = k.ctx(Actor::Owner, team["first_id"].as_str());
    c.write(|tx| {
        tx.execute(
            "INSERT INTO devices(id,name,role,token_hash,created_at) VALUES
            ('desk','Fixture owner','owner','fixture',?1)",
            [tx.now],
        )?;
        Ok(())
    })
    .unwrap();
    let paired = c.clone().with_device(Some("desk"), true);
    let direct = c.call("connections.start", json!({"connector":"gmail"})).await.unwrap();
    let direct = direct["connection_id"].as_str().unwrap();
    let mcp = server(&c).await;
    let targets = [(DISCONNECT, direct), (REMOVE, mcp.as_str())];
    let mut reviews = vec![];
    for (op, id) in targets {
        reviews.push((op, review(&paired, op, id).await, review(&c, op, id).await));
    }
    host.call(
        "devices.set_role",
        json!({"id":"desk","role":"member","workspaces":[host.workspace().unwrap()]}),
    )
    .await
    .unwrap();
    for (op, seen, _) in &reviews {
        assert_eq!(paired.call(op, seen.clone()).await.unwrap_err().code, Code::Denied);
    }
    host.call("devices.set_role", json!({"id":"desk","role":"owner"})).await.unwrap();
    for (op, seen, _) in &reviews {
        conflict(&paired, op, seen).await;
    }
    for enabled in [false, true] {
        c.call(
            "devices.set_team_integration_policy",
            json!({
                "team_id":"team-removal","allow_personal_integrations":enabled
            }),
        )
        .await
        .unwrap();
        for (op, _, seen) in &reviews {
            let expected = if enabled { Code::Conflict } else { Code::Denied };
            assert_eq!(c.call(op, seen.clone()).await.unwrap_err().code, expected);
        }
    }
    for (op, id) in targets {
        paired.call(op, review(&paired, op, id).await).await.unwrap();
    }
    k.shutdown().await;
}
