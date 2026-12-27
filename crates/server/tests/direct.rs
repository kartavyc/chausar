//! Separate participant histories. No real devices, servers, accounts or external traffic.
use chausar_kernel::{Actor, Ctx, Kernel, Role, rusqlite::params, testkit};
use chausar_server::{ServerModule, transfer::pack};
use serde_json::{Value, json};

struct Friends {
    k: Kernel,
    ws: String,
    a: Ctx,
    b: Ctx,
    ab: Value,
    ba: Value,
}

async fn friends() -> Friends {
    let k = testkit::kernel(vec![Box::new(ServerModule::default())]).await;
    let ws = testkit::owner(&k)
        .call("workspaces.create", json!({"kind":"business","name":"Studio"}))
        .await
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    k.db().write(|tx|{
        for (device,name,role,grant) in [("a","Kai","member","left"),("a2","Kai phone","member","left"),("b","Mira","member","right"),("c","Mira","member","third"),("v","Viewer","viewer","viewer")] {
            tx.execute("INSERT INTO devices(id,name,role,token_hash,created_at,workspaces,task_keys) VALUES(?,?,?,?,?,?,?)",
             params![device,name,role,device,tx.now,json!([ws]).to_string(),json!({"rooms":{&ws:grant}}).to_string()])?;
        }
        Ok(())
    }).unwrap();
    let a = member(&k, &ws, "a");
    let b = member(&k, &ws, "b");
    let left = roster(&a).await;
    let right = roster(&b).await;
    let ab = json!({"me":left["me"],"peer":right["me"]});
    let ba = json!({"me":right["me"],"peer":left["me"]});
    Friends { k, ws, a, b, ab, ba }
}

fn member(k: &Kernel, ws: &str, device: &str) -> Ctx {
    k.ctx(Actor::Person { device_id: device.into(), role: Role::Member }, Some(ws))
}
async fn roster(c: &Ctx) -> Value {
    c.call("direct.people", json!({})).await.unwrap()
}
async fn peer(c: &Ctx, pair: &Value) -> Value {
    roster(c).await["peers"].as_array().unwrap().iter().find(|p| p["key"] == pair["peer"]).unwrap().clone()
}
fn post(pair: &Value, n: usize) -> Value {
    json!({"pair":pair,"text":format!("Private draft {n}"),"client_id":format!("direct-message-{n:06}")})
}

#[tokio::test]
async fn owner_third_member_viewer_agent_and_other_workspace_cannot_see_the_pair_or_trigger_delivery() {
    let Friends { k, ws, a, b, ab, ba } = friends().await;
    let other = testkit::owner(&k).workspace().unwrap().to_string();
    let owner = k.ctx(Actor::Owner, Some(&ws));
    a.call("direct.send", post(&ab, 1)).await.unwrap();
    for caller in [
        member(&k, &ws, "c"),
        k.ctx(Actor::Person { device_id: "v".into(), role: Role::Viewer }, Some(&ws)),
        k.ctx(Actor::Agent { agent_id: "A".into(), run_id: "r".into() }, Some(&ws)),
        owner.clone(),
        member(&k, &other, "b"),
    ] {
        for (op, args) in [
            ("direct.page", json!({"pair":ba})),
            ("direct.send", post(&ba, 2)),
            ("direct.read", json!({"pair":ba,"through":1})),
            ("direct.pulse", json!({"pair":ba,"active":true,"typing":true,"tab":"browser-tab-12345"})),
        ] {
            let err = caller.call(op, args).await.expect_err("participant only");
            assert!(!err.to_string().contains("Private draft"));
        }
    }
    assert!(member(&k, &other, "b").call("direct.people", json!({})).await.is_err());
    assert!(testkit::owner(&k).call("direct.people", json!({})).await.is_err());
    let third = member(&k, &ws, "c");
    assert_eq!(roster(&third).await["peers"].as_array().unwrap().len(), 3);
    for caller in [&third, &owner] {
        let pair = json!({"me":roster(caller).await["me"],"peer":ab["me"]});
        assert_eq!(peer(caller, &pair).await["latest"], 0);
        assert_eq!(caller.call("direct.page", json!({"pair":pair})).await.unwrap()["lines"], json!([]));
        assert!(
            caller
                .call(
                    "direct.send",
                    json!({"pair":pair,"client_id":"123456789abcdefg","reply_to":1,"text":"wrong thread"})
                )
                .await
                .is_err()
        );
    }
    assert_eq!(peer(&b, &ba).await["unread"], 1);
    let count: i64 = k
        .db()
        .read(|db| {
            Ok(db.query_row(
                "SELECT count(*) FROM events WHERE data LIKE '%Private draft%' OR topic LIKE 'direct%'",
                [],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    assert_eq!(count, 0);
    let out = owner.call("transfer.export", json!({"workspace_id":ws})).await.unwrap();
    let file =
        k.home().root().join("transfers").join(format!("{}.chausar", out["file_id"].as_str().unwrap()));
    pack::rewrite(&file, &file.with_extension("checked"), |header, rows| {
        assert!(!rows.contains_key("direct_messages"));
        assert!(!serde_json::to_string(&(header, rows)).unwrap().contains("Private draft"));
    })
    .unwrap();
}

#[tokio::test]
async fn order_and_idempotency_are_pair_scoped_and_reads_never_move_backwards() {
    let Friends { k, ws, a, b, ab, ba } = friends().await;
    let other_tab = member(&k, &ws, "a2");
    assert_eq!(roster(&other_tab).await["me"], ab["me"]);
    for n in 1..=53 {
        let sent = a.call("direct.send", post(&ab, n)).await.unwrap();
        assert_eq!(sent["seq"], n);
    }
    assert_eq!(other_tab.call("direct.send", post(&ab, 1)).await.unwrap()["seq"], 1);
    let mut changed = post(&ab, 1);
    changed["text"] = json!("Different words");
    assert!(a.call("direct.send", changed).await.is_err());
    let mut reply = post(&ba, 1);
    reply["reply_to"] = json!(52);
    b.call("direct.send", reply).await.unwrap();
    let page = b.call("direct.page", json!({"pair":ba})).await.unwrap();
    assert_eq!(page["more"], true);
    assert_eq!(page["lines"][0]["seq"], 5);
    assert_eq!(page["lines"][49]["reply"], json!({"seq":52,"mine":false,"text":"Private draft 52"}));
    let prior = b.call("direct.page", json!({"pair":ba,"before":5})).await.unwrap();
    assert_eq!(prior["more"], false);
    assert_eq!(prior["lines"].as_array().unwrap().len(), 4);
    let next = a.call("direct.page", json!({"pair":ab,"after":53})).await.unwrap();
    assert_eq!(next["lines"][0]["reply"]["mine"], true);
    assert_eq!(peer(&b, &ba).await["unread"], 53);
    for through in [199, 54, 50, 32] {
        b.call("direct.read", json!({"pair":ba,"through":through})).await.unwrap();
    }
    assert_eq!(peer(&b, &ba).await["unread"], 3);
    assert_eq!(peer(&a, &ab).await["unread"], 1);
    other_tab.call("direct.read", json!({"pair":ab,"through":54})).await.unwrap();
    assert_eq!(peer(&a, &ab).await["unread"], 0);
    let mut private = post(&ab, 65);
    private["text"] = json!(format!("Look at {ws}"));
    assert!(a.call("direct.send", private).await.is_err());
}

#[tokio::test]
async fn typing_expires_per_tab_and_loss_of_membership_breaks_the_link() {
    let Friends { k, ws, a, b, ab, ba } = friends().await;
    let third = member(&k, &ws, "c");
    let ca = json!({"me":roster(&third).await["me"],"peer":ab["me"]});
    for (tab, active, typing) in [("first", true, false), ("second", true, true), ("first", false, false)] {
        a.call(
            "direct.pulse",
            json!({"pair":ab,"tab":format!("chat-tab-token-{tab}"),"active":active,"typing":typing}),
        )
        .await
        .unwrap();
    }
    assert_eq!(peer(&b, &ba).await["typing"], true);
    assert_eq!(peer(&third, &ca).await["online"], false);
    k.clock().advance(5000);
    assert_eq!(peer(&b, &ba).await["typing"], false);
    assert_eq!(peer(&b, &ba).await["online"], true);
    k.clock().advance(7000);
    assert_eq!(peer(&b, &ba).await["online"], false);
    a.call("direct.send", post(&ab, 1)).await.unwrap();
    let owner = k.ctx(Actor::Owner, Some(&ws));
    for role in ["viewer", "member"] {
        owner.call("devices.set_role", json!({"id":"b","role":role})).await.unwrap();
        assert!(a.call("direct.send", post(&ab, 2)).await.is_err());
        assert!(b.call("direct.page", json!({"pair":ba})).await.is_err());
    }
    let new = json!({"me":roster(&b).await["me"],"peer":ba["peer"]});
    assert_ne!(new, ba);
    assert_eq!(peer(&b, &new).await["latest"], 0);
    owner.call("devices.revoke", json!({"id":"b"})).await.unwrap();
    assert!(b.call("direct.people", json!({})).await.is_err());
}
