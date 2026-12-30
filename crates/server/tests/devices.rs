//! Pairing, roles, revocation and workspace transfer against a real kernel and a real socket.

use chausar_kernel::{Ctx, Kernel, Module, Op, Setup, testkit};
use chausar_server::devices::DeviceGate;
use chausar_server::{App, Config, ServerModule, owner_token, serve};
use futures::{SinkExt, StreamExt};
use serde_json::{Value, json};
use std::sync::Arc;
use tokio_tungstenite::tungstenite::Message;

struct Origin;
impl Module for Origin {
    fn name(&self) -> &'static str {
        "origin"
    }
    fn register(&self, s: &mut Setup) {
        // A panel read that can only finish by disconnection.
        s.ops.add(Op::read("agents.list", "Wait for a fictional agent"), |c: Ctx, _: Value| async move {
            c.workspace()?;
            std::future::pending::<chausar_kernel::Result<Value>>().await
        });
        s.ops.add(Op::read("origin.get", "Check device").ui_only(), |c: Ctx, _: Value| async move {
            Ok(json!({"paired": c.clone().with_paired(false).is_paired(), "device":c.protected_device()}))
        });
        s.ops.add(Op::read("origin.check", "Check nested device").ui_only(), |c: Ctx, _: Value| async move {
            c.call("origin.get", json!({})).await
        });
    }
}

#[tokio::test]
async fn paired_owner_remains_distinct_from_host_across_both_transports() {
    let (k, url, owner) = engine().await;
    let (_, p) = call(&url, &owner, "devices.pair_start", json!({"role":"owner"})).await;
    let (_, d) = pair(&url, p["ok"]["code"].as_str().unwrap()).await;
    let paired = d["ok"]["token"].as_str().unwrap();
    let forwarded = reqwest::Client::new()
        .post(format!("{url}/api/op/origin.check"))
        .bearer_auth(paired)
        .header("x-forwarded-proto", "https")
        .json(&json!({}))
        .send()
        .await
        .unwrap();
    assert_eq!(forwarded.headers()["cache-control"], "no-store");
    assert_eq!(forwarded.json::<Value>().await.unwrap()["ok"], json!({"paired":true,"device":null}));
    for (token, remote) in [(owner.as_str(), false), (paired, true)] {
        let (_, answer) = call(&url, token, "origin.check", json!({"paired": !remote})).await;
        let expected =
            json!({"paired":remote,"device":if remote { &d["ok"]["device_id"] } else { &Value::Null }});
        assert_eq!(answer["ok"], expected, "{answer}");
        let (mut ws, _) =
            tokio_tungstenite::connect_async(format!("{}/rpc", url.replace("http", "ws"))).await.unwrap();
        ws.send(Message::Text(json!({"token":token}).to_string().into())).await.unwrap();
        ws.next().await.unwrap().unwrap();
        ws.send(Message::Text(
            json!({"op":"origin.check","id":9,"input":{"paired": !remote}}).to_string().into(),
        ))
        .await
        .unwrap();
        let answer: Value =
            serde_json::from_str(ws.next().await.unwrap().unwrap().to_text().unwrap()).unwrap();
        assert_eq!(answer["ok"], expected, "{answer}");
    }
    k.shutdown().await;
}

async fn engine() -> (Kernel, String, String) {
    let k = testkit::kernel(vec![Box::new(ServerModule::default()), Box::new(Origin)]).await;
    serve_kernel(k).await
}

async fn serve_kernel(k: Kernel) -> (Kernel, String, String) {
    let owner = owner_token(&k).unwrap();
    let app = App { k: k.clone(), gate: Arc::new(DeviceGate { owner: owner.clone() }) };
    let (tx, rx) = tokio::sync::oneshot::channel();
    tokio::spawn(serve(app, vec![], Config::local("127.0.0.1:0".parse().unwrap()), move |a| {
        let _ = tx.send(a);
    }));
    let addr = rx.await.unwrap();
    (k, format!("http://{addr}"), owner)
}
async fn call(url: &str, token: &str, op: &str, input: Value) -> (u16, Value) {
    let r = reqwest::Client::new()
        .post(format!("{url}/api/op/{op}"))
        .bearer_auth(token)
        .json(&input)
        .send()
        .await
        .unwrap();
    (r.status().as_u16(), r.json().await.unwrap())
}
async fn pair(url: &str, code: &str) -> (u16, Value) {
    let r = reqwest::Client::new()
        .post(format!("{url}/api/pair"))
        .json(&json!({ "code": code, "name": "Test phone", "platform": "test" }))
        .send()
        .await
        .unwrap();
    (r.status().as_u16(), r.json().await.unwrap())
}

#[tokio::test]
async fn pair_use_and_revoke_closes_live_sockets() {
    let (_k, url, owner) = engine().await;
    let (_, p) = call(&url, &owner, "devices.pair_start", json!({ "role": "viewer" })).await;
    let code = p["ok"]["code"].as_str().unwrap().to_string();
    assert!(
        p["ok"]["qr_svg"].as_str().unwrap().starts_with("<?xml")
            || p["ok"]["qr_svg"].as_str().unwrap().contains("<svg")
    );

    let (s, d) = pair(&url, &code.to_lowercase()).await;
    assert_eq!(s, 200, "{d}");
    let token = d["ok"]["token"].as_str().unwrap().to_string();
    let device = d["ok"]["device_id"].as_str().unwrap().to_string();
    // Single use.
    assert_eq!(pair(&url, &code).await.0, 404);

    // The viewer reads but cannot change anything.
    assert_eq!(call(&url, &token, "workspaces.list", json!({})).await.0, 200);
    let (s, e) = call(&url, &token, "workspaces.create", json!({ "name": "X", "kind": "business" })).await;
    assert_eq!(s, 403, "{e}");
    // Nor manage devices.
    assert_eq!(call(&url, &token, "devices.list", json!({})).await.0, 403);

    // A live socket for the device.
    let (mut ws, _) =
        tokio_tungstenite::connect_async(format!("{}/rpc", url.replace("http", "ws"))).await.unwrap();
    ws.send(Message::Text(json!({ "token": token }).to_string().into())).await.unwrap();
    let hello: Value = serde_json::from_str(ws.next().await.unwrap().unwrap().to_text().unwrap()).unwrap();
    assert!(hello.get("hello").is_some());

    let (_, list) = call(&url, &owner, "devices.list", json!({})).await;
    assert_eq!(list["ok"][0]["live"], 1);
    assert_eq!(list["ok"][0]["pairing_id"], p["ok"]["id"]);
    assert!(!list.to_string().contains(&code));
    assert!(!list.to_string().contains(&token));
    let (_, r) = call(&url, &owner, "devices.revoke", json!({ "id": device })).await;
    assert_eq!(r["ok"]["closed"], 1);

    // The socket is told and closed at once.
    let msg =
        tokio::time::timeout(std::time::Duration::from_secs(2), ws.next()).await.unwrap().unwrap().unwrap();
    assert!(msg.to_text().unwrap().contains("disconnected"));
    let end = tokio::time::timeout(std::time::Duration::from_secs(2), ws.next()).await.unwrap();
    assert!(end.is_none() || matches!(end, Some(Ok(Message::Close(_))) | Some(Err(_))));
    // And the token no longer works.
    assert_eq!(call(&url, &token, "workspaces.list", json!({})).await.0, 401);
}

#[tokio::test]
async fn wrong_codes_are_rate_limited() {
    let (_k, url, _) = engine().await;
    let mut last = 0;
    for _ in 0..7 {
        last = pair(&url, "AAAA-BBBB").await.0;
    }
    assert_eq!(last, 429);
}

#[tokio::test]
async fn expired_codes_do_not_work() {
    let (k, url, owner) = engine().await;
    let (_, p) = call(&url, &owner, "devices.pair_start", json!({ "minutes": 1 })).await;
    k.clock().advance(2 * chausar_kernel::MINUTE);
    assert_eq!(pair(&url, p["ok"]["code"].as_str().unwrap()).await.0, 404);
}

/// Two engines on real sockets, each knowing the other by a token it issued.
async fn pair_of_engines() -> ((Kernel, String), (Kernel, String)) {
    let served = |k: Kernel| async move {
        let owner = owner_token(&k).unwrap();
        let app = App { k: k.clone(), gate: Arc::new(DeviceGate { owner: owner.clone() }) };
        let (tx, rx) = tokio::sync::oneshot::channel();
        tokio::spawn(serve(app, vec![], Config::local("127.0.0.1:0".parse().unwrap()), move |a| {
            let _ = tx.send(a);
        }));
        (k, format!("http://{}", rx.await.unwrap()))
    };
    let a = served(testkit::kernel(vec![Box::new(ServerModule::default())]).await).await;
    let b = served(testkit::kernel(vec![Box::new(ServerModule::default())]).await).await;
    (a, b)
}
async fn knows(from: &Kernel, to: &(Kernel, String)) -> String {
    let token = owner_token(&to.0).unwrap();
    let s = testkit::owner(from)
        .call("servers.add", json!({ "name": "Other", "url": to.1, "token": token }))
        .await
        .unwrap();
    s["id"].as_str().unwrap().to_string()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_workspace_moves_there_and_back_awake_in_one_place() {
    let ((a, a_url), (b, b_url)) = pair_of_engines().await;
    let to_b = knows(&a, &(b.clone(), b_url.clone())).await;
    let to_a = knows(&b, &(a.clone(), a_url.clone())).await;
    let owner = testkit::owner(&a);
    let ws =
        owner.call("workspaces.create", json!({ "name": "Moving shop", "kind": "business" })).await.unwrap();
    let id = ws["id"].as_str().unwrap().to_string();
    a.ctx(chausar_kernel::Actor::Owner, Some(&id))
        .call(
            "permissions.save",
            json!({ "policy": { "title": "Never pay", "rule": "deny", "scope": { "effects": ["spend"] } } }),
        )
        .await
        .unwrap();
    let seen = owner.call("transfer.waking", json!({ "workspace_id": id })).await.unwrap();
    let moved = owner
        .call(
            "servers.move_workspace",
            json!({ "server_id": to_b, "workspace_id": id, "seen": seen["content"] }),
        )
        .await
        .unwrap();
    assert_eq!(moved["state"], "archived", "{moved}");
    assert!(!b.is_held(&id), "awake there");
    assert!(a.is_held(&id), "asleep here");
    let state = |k: &Kernel| -> String {
        k.db()
            .read(|c| Ok(c.query_row("SELECT state FROM workspaces WHERE id=?", [&id], |r| r.get(0))?))
            .unwrap()
    };
    assert_eq!(state(&a), "archived");
    let rules = |k: &Kernel| -> i64 {
        k.db()
            .read(|c| {
                Ok(c.query_row(
                    "SELECT count(*) FROM policies WHERE workspace_id=? AND rule='deny'",
                    [&id],
                    |r| r.get(0),
                )?)
            })
            .unwrap()
    };
    assert_eq!(rules(&b), 1);

    // Moving back replaces the archived copy, once the new one has been checked.
    b.ctx(chausar_kernel::Actor::Owner, Some(&id))
        .call(
            "permissions.save",
            json!({ "policy": { "title": "Never send", "rule": "deny", "scope": { "effects": ["send"] } } }),
        )
        .await
        .unwrap();
    let seen = b
        .ctx(chausar_kernel::Actor::Owner, Some(&id))
        .call("transfer.waking", json!({ "workspace_id": id }))
        .await
        .unwrap();
    let back = testkit::owner(&b)
        .call(
            "servers.move_workspace",
            json!({ "server_id": to_a, "workspace_id": id, "seen": seen["content"] }),
        )
        .await
        .unwrap();
    assert_eq!(back["state"], "archived", "{back}");
    assert!(!a.is_held(&id) && b.is_held(&id));
    assert_eq!(rules(&a), rules(&b), "the copy here is the one that came back");
}

fn team_request() -> Value {
    json!({
        "id":"sequence-1234", "shared":{"name":"Shared studio"},
        "first_name":"Mina", "first":{"name":"Mina notes"},
        "second_name":"Hari", "second":{"name":"Hari notes"}
    })
}

#[tokio::test]
async fn owner_can_find_and_revoke_outstanding_codes_without_revealing_the_credentials() {
    let (k, url, owner) = engine().await;
    let c = testkit::owner(&k);
    let invite =
        c.call("devices.pair_start", json!({"role":"viewer","every":true,"name":"Lobby"})).await.unwrap();
    let list = c.call("devices.pairings", json!({})).await.unwrap();
    let record = &list[0];
    assert_eq!(record["id"], invite["id"]);
    assert!(record["workspaces"].is_null());
    assert!(!record.to_string().contains(invite["code"].as_str().unwrap()));
    for key in ["code", "url", "qr_svg", "code_hash", "token"] {
        assert!(record.get(key).is_none());
    }
    assert!(c.call("devices.team_create", team_request()).await.is_err());
    assert_eq!(c.call("workspaces.list", json!({})).await.unwrap().as_array().unwrap().len(), 1);
    c.call("devices.pair_cancel", json!({"id":invite["id"]})).await.unwrap();
    assert_eq!(pair(&url, invite["code"].as_str().unwrap()).await.0, 404);
    let expiry = c.call("devices.pair_start", json!({"role":"owner","minutes":1})).await.unwrap();
    assert!(c.call("devices.team_create", team_request()).await.is_err());
    k.clock().advance(2 * chausar_kernel::MINUTE);
    assert_eq!(pair(&url, expiry["code"].as_str().unwrap()).await.0, 404);
    assert_eq!(c.call("devices.pairings", json!({})).await.unwrap(), json!([]));
    let team = c.call("devices.team_create", team_request()).await.unwrap();
    let input = json!({"team_id":team["id"],"name":"Mina","role":"member","workspaces":[team["shared_id"],team["first_id"]]});
    let code = c.call("devices.pair_start", input.clone()).await.unwrap();
    assert!(c.call("devices.pair_start", input.clone()).await.is_err());
    let (status, device) = pair(&url, code["code"].as_str().unwrap()).await;
    assert_eq!(status, 200);
    let token = device["ok"]["token"].as_str().unwrap();
    for op in ["devices.pairings", "devices.teams"] {
        assert_eq!(call(&url, token, op, json!({})).await.0, 403);
    }
    assert!(c.call("devices.pair_start", input.clone()).await.is_err());
    assert_eq!(c.call("devices.pairings", json!({})).await.unwrap(), json!([]));
    assert_eq!(call(&url, &owner, "devices.teams", json!({})).await.1["ok"], json!([team]));
    c.call("devices.revoke", json!({"id":device["ok"]["device_id"]})).await.unwrap();
    assert!(c.call("devices.pair_start", input).await.is_ok());
}

#[tokio::test]
async fn team_creation_is_atomic_and_recovery_requires_exact_workspace_ids_and_consent() {
    let k = testkit::kernel(vec![Box::new(ServerModule::default())]).await;
    let c = testkit::owner(&k);
    let before = c.call("workspaces.list", json!({})).await.unwrap();
    let mut attempt = team_request();
    attempt["second"]["name"] = before[0]["name"].clone();
    assert!(c.call("devices.team_create", attempt.clone()).await.is_err());
    assert_eq!(c.call("workspaces.list", json!({})).await.unwrap(), before);
    assert_eq!(c.call("devices.teams", json!({})).await.unwrap(), json!([]));
    attempt["second"]["existing_id"] = before[0]["id"].clone();
    assert!(c.call("devices.team_create", attempt.clone()).await.is_err());
    attempt["confirm_existing"] = json!(true);
    let mut changed = attempt.clone();
    changed["second"]["name"] = json!("Old name");
    assert!(c.call("devices.team_create", changed).await.is_err());
    c.call("settings.set", json!({"key":"server.provisioning","value":{"max_workspaces":2}})).await.unwrap();
    let refused = c.call("devices.team_create", attempt.clone()).await.unwrap_err();
    assert_eq!(refused.code, chausar_kernel::Code::Conflict);
    assert_eq!(c.call("workspaces.list", json!({})).await.unwrap(), before);
    assert_eq!(c.call("devices.teams", json!({})).await.unwrap(), json!([]));
    c.call("settings.set", json!({"key":"server.provisioning","value":{"max_workspaces":3}})).await.unwrap();
    let team = c.call("devices.team_create", attempt.clone()).await.unwrap();
    assert_eq!(team["second_id"], before[0]["id"]);
    assert!(c.call("devices.team_create", attempt).await.is_err());
    for role in ["owner", "viewer", "member"] {
        let wrong = json!({"name":"Hari","role":role,"team_id":team["id"],"workspaces":[team["shared_id"],team["first_id"]]});
        assert!(c.call("devices.pair_start", wrong).await.is_err());
    }
    let correct = json!({"name":"Hari","role":"member","team_id":team["id"],"workspaces":[team["shared_id"],team["second_id"]]});
    // The blanket invitation itself is now blocked. A pending pre-upgrade
    // one still prevents issuing another team invitation.
    assert!(c.call("devices.pair_start", json!({"role":"member","every":true})).await.is_err());
    k.db()
        .write(|tx| {
            tx.execute(
                "INSERT INTO pairings(id,code_hash,role,expires_at,created_at,workspaces)
            VALUES('old','unused','member',?1,?2,'*')",
                [tx.now + 60_000, tx.now],
            )?;
            Ok(())
        })
        .unwrap();
    assert!(c.call("devices.pair_start", correct).await.is_err());
}

#[tokio::test]
async fn members_and_viewers_can_sign_out_only_their_own_session() {
    let (k, url, owner) = engine().await;
    let ws = testkit::first_workspace(&k);
    let op = "devices.sign_out";
    assert_eq!(call(&url, &owner, op, json!({})).await.0, 403);
    let (_, other) =
        call(&url, &owner, "devices.pair_start", json!({"role":"viewer","workspaces":[&ws]})).await;
    let (_, other) = pair(&url, other["ok"]["code"].as_str().unwrap()).await;
    let other_token = other["ok"]["token"].as_str().unwrap();

    for role in ["member", "viewer"] {
        let (_, invite) =
            call(&url, &owner, "devices.pair_start", json!({"role":role,"workspaces":[&ws]})).await;
        let (_, paired) = pair(&url, invite["ok"]["code"].as_str().unwrap()).await;
        let token = paired["ok"]["token"].as_str().unwrap();
        let (_, me) = call(&url, token, "people.me", json!({})).await;
        assert!(me["ok"]["may"].as_array().unwrap().contains(&json!(op)));
        let bad = json!({"id":other["ok"]["device_id"]});
        assert_eq!(call(&url, token, "devices.revoke", bad.clone()).await.0, 403);
        assert_ne!(call(&url, token, op, bad).await.0, 200);
        let (mut ws, _) =
            tokio_tungstenite::connect_async(format!("{}/rpc", url.replace("http", "ws"))).await.unwrap();
        ws.send(Message::Text(json!({"token":token}).to_string().into())).await.unwrap();
        assert!(ws.next().await.unwrap().unwrap().to_text().unwrap().contains("hello"));
        let (status, reply) = call(&url, token, op, json!({})).await;
        assert_eq!(status, 200, "{reply}");
        assert_eq!(reply["ok"]["closed"], 1);
        let msg = tokio::time::timeout(std::time::Duration::from_secs(2), ws.next())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        assert!(msg.to_text().unwrap().contains("disconnected"));
        assert_eq!(call(&url, token, "people.me", json!({})).await.0, 401);
        assert_eq!(call(&url, other_token, "people.me", json!({})).await.0, 200);
        assert_eq!(call(&url, &owner, "devices.list", json!({})).await.0, 200);
    }
}

async fn preview(url: &str, ticket: &Value) -> (u16, Value) {
    let r = reqwest::Client::new()
        .post(format!("{url}/api/pair/preview"))
        .header("origin", "tauri://localhost")
        .json(&json!({"code":ticket["code"]}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.headers()["cache-control"], "no-store");
    assert_eq!(r.headers()["access-control-allow-origin"], "tauri://localhost");
    (r.status().as_u16(), r.json().await.unwrap())
}

#[tokio::test]
async fn invitation_review_discloses_only_granted_names_and_checks_again_before_joining() {
    let (k, url, owner) = engine().await;
    let who = testkit::owner(&k);
    let space = who.call("workspaces.create", json!({"name":"One room","kind":"business"})).await.unwrap();
    let id = space["id"].as_str().unwrap();
    let invite = who
        .call("devices.pair_start", json!({"role":"viewer","name":"Ria","workspaces":[id]}))
        .await
        .unwrap();
    let (s, r) = preview(&url, &invite).await;
    assert_eq!(s, 200);
    let details = &r["ok"];
    assert_eq!(details["rooms"], json!([{"kind":"business","name":"One room"}]));
    assert_eq!(details["name"], "Ria");
    assert_eq!(details["role"], "viewer");
    assert!(!r.to_string().contains(id));
    assert!(!r.to_string().contains(invite["code"].as_str().unwrap()));
    assert!(details.get("token").is_none());
    assert_eq!(call(&url, &owner, "devices.list", json!({})).await.1["ok"], json!([]));
    k.db()
        .write(|tx| {
            tx.execute("UPDATE workspaces SET name='Updated' WHERE id=?", [id])?;
            Ok(())
        })
        .unwrap();
    let exchange = |review: &Value| {
        reqwest::Client::new()
            .post(format!("{url}/api/pair"))
            .json(&json!({"code":invite["code"],"revision":review["revision"]}))
            .send()
    };
    assert_eq!(exchange(details).await.unwrap().status(), 404);
    let (_, r) = preview(&url, &invite).await;
    let accepted = exchange(&r["ok"]).await.unwrap().json::<Value>().await.unwrap();
    assert_eq!(accepted["ok"]["role"], "viewer");
    let token = accepted["ok"]["token"].as_str().unwrap();
    assert_eq!(call(&url, token, "workspaces.list", json!({})).await.1["ok"].as_array().unwrap().len(), 1);
    assert_eq!(call(&url, token, "devices.pair_start", json!({})).await.0, 403);
    let used = preview(&url, &invite).await;
    assert_eq!(used.0, 404);
    assert!(!used.1.to_string().contains("Ria"));
    assert_eq!(pair(&url, invite["code"].as_str().unwrap()).await.0, 404);
    let next = who.call("devices.pair_start", json!({"role":"owner"})).await.unwrap();
    let (_, r) = preview(&url, &next).await;
    assert_eq!(r["ok"]["every"], true);
    assert_eq!(r["ok"]["rooms"], json!([]));
    who.call("devices.pair_cancel", json!({"id":next["id"]})).await.unwrap();
    assert_eq!(preview(&url, &next).await, used);
    let exp = who.call("devices.pair_start", json!({"minutes":1})).await.unwrap();
    k.clock().advance(2 * chausar_kernel::MINUTE);
    assert_eq!(preview(&url, &exp).await, used);
    k.shutdown().await;
}

#[tokio::test]
async fn invitation_review_capacity_and_wrong_code_budget_are_shared_with_pairing() {
    let (k, url, _) = engine().await;
    let r = reqwest::Client::new()
        .post(format!("{url}/api/pair/preview"))
        .json(&json!({"code":"x".repeat(6000)}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 413);
    let ticket = json!({"code":"AAAA-BBBB"});
    for _ in 0..5 {
        assert_eq!(preview(&url, &ticket).await.0, 404);
    }
    assert_eq!(pair(&url, "AAAA-BBBB").await.0, 429);
    k.shutdown().await;
}

#[tokio::test]
async fn reserved_personal_rooms_are_protected_from_late_codes_role_changes_and_device_edits() {
    let (k, url, _) = engine().await;
    let c = testkit::owner(&k);
    let own = testkit::first_workspace(&k);
    let late = c.call("devices.pair_start", json!({"role":"member","workspaces":[own]})).await.unwrap();
    let mut req = team_request();
    req["second"]["name"] = c.call("workspaces.list", json!({})).await.unwrap()[0]["name"].clone();
    req["second"]["existing_id"] = json!(own);
    req["confirm_existing"] = json!(true);
    let t = c.call("devices.team_create", req).await.unwrap();
    assert_eq!(preview(&url, &late).await.0, 404);
    assert_eq!(pair(&url, late["code"].as_str().unwrap()).await.0, 404);
    for role in ["viewer", "member"] {
        for input in [
            json!({"role":role,"every":true}),
            json!({"role":role,"name":"Mina","workspaces":[t["first_id"],t["shared_id"]]}),
        ] {
            assert!(c.call("devices.pair_start", input).await.is_err());
        }
    }
    let p =
        c.call("devices.pair_start", json!({"role":"viewer","workspaces":[t["shared_id"]]})).await.unwrap();
    let (_, d) = pair(&url, p["code"].as_str().unwrap()).await;
    let id = &d["ok"]["device_id"];
    for op in ["devices.set_role", "devices.set_workspaces"] {
        assert!(c.call(op, json!({"id":id,"role":"member","every":true})).await.is_err());
        assert!(c.call(op, json!({"id":id,"role":"member","workspaces":[t["first_id"]]})).await.is_err());
    }
    assert_eq!(c.call("devices.list", json!({})).await.unwrap()[0]["role"], "viewer");
    // Simulate an old broad viewer, keep their existing access until explicitly narrowed.
    k.db()
        .write(|tx| {
            tx.execute("UPDATE devices SET workspaces='*' WHERE id=?", [id.as_str().unwrap()])?;
            Ok(())
        })
        .unwrap();
    assert!(c.call("devices.set_role", json!({"id":id,"role":"member"})).await.is_err());
    c.call("devices.set_workspaces", json!({"id":id,"workspaces":[t["shared_id"]]})).await.unwrap();
    c.call("devices.set_role", json!({"id":id,"role":"member"})).await.unwrap();
    k.shutdown().await;
}

#[tokio::test]
async fn a_second_device_requires_a_confirmed_live_member_and_legacy_review_cannot_add_access() {
    let (k, url, _) = engine().await;
    let c = testkit::owner(&k);
    let t = c.call("devices.team_create", team_request()).await.unwrap();
    let invite =
        json!({"team_id":t["id"],"name":"Mina","role":"member","workspaces":[t["first_id"],t["shared_id"]]});
    let p = c.call("devices.pair_start", invite.clone()).await.unwrap();
    let (_, d) = pair(&url, p["code"].as_str().unwrap()).await;
    let id = d["ok"]["device_id"].as_str().unwrap();
    let member = k.ctx(
        chausar_kernel::Actor::Person { device_id: id.into(), role: chausar_kernel::Role::Member },
        t["shared_id"].as_str(),
    );
    let rooms = member.call("people.team_rooms", json!({})).await.unwrap();
    assert_eq!(rooms["personal_id"], t["first_id"]);
    assert!(!rooms.to_string().contains(t["second_id"].as_str().unwrap()));
    let mut extra = invite.clone();
    extra["additional_device_for"] = json!(id);
    k.db()
        .write(|tx| {
            tx.execute("UPDATE devices SET team_room=NULL WHERE id=?", [id])?;
            Ok(())
        })
        .unwrap();
    let listed = c.call("devices.list", json!({})).await.unwrap();
    assert_eq!(listed[0]["workspaces"].as_array().unwrap().len(), 2);
    assert!(member.call("people.team_rooms", json!({})).await.unwrap().is_null());
    assert!(c.call("devices.pair_start", extra.clone()).await.is_err());
    let confirm = json!({"id":id,"name":"Mina","member":"Mina","role":"member","personal_id":t["first_id"],"shared_id":t["shared_id"]});
    assert!(member.call("devices.confirm_team_device", confirm.clone()).await.is_err());
    let mut wrong = confirm.clone();
    wrong["personal_id"] = t["second_id"].clone();
    wrong["member"] = json!("Hari");
    assert!(c.call("devices.confirm_team_device", wrong).await.is_err());
    c.call("devices.confirm_team_device", confirm).await.unwrap();
    let p = c.call("devices.pair_start", extra.clone()).await.unwrap();
    let (_, second) = pair(&url, p["code"].as_str().unwrap()).await;
    let second_id = second["ok"]["device_id"].as_str().unwrap();
    let p = c.call("devices.pair_start", extra).await.unwrap();
    c.call("devices.revoke", json!({"id":id})).await.unwrap();
    assert_eq!(pair(&url, p["code"].as_str().unwrap()).await.0, 404);
    c.call("devices.set_workspaces", json!({"id":second_id,"workspaces":[t["shared_id"]]})).await.unwrap();
    assert!(
        c.call("devices.set_workspaces", json!({"id":second_id,"workspaces":[t["first_id"]]})).await.is_err()
    );
    k.shutdown().await;
}

#[tokio::test]
async fn only_a_current_non_owner_reader_or_usable_invite_marks_a_workspace_shared() {
    let (k, url, _) = engine().await;
    let owner = testkit::owner(&k);
    let mine = owner.workspace().unwrap();
    let other =
        owner.call("workspaces.create", json!({"name":"Other room","kind":"business"})).await.unwrap();
    let other = other["id"].as_str().unwrap();
    let check = k.ext::<chausar_kernel::kernel::SharedWorkspace>().unwrap();
    let shared = |ws: &str| k.db().read(|db| (check.0)(db, ws, k.now())).unwrap();
    let p = owner.call("devices.pair_start", json!({"role":"owner"})).await.unwrap();
    assert!(!shared(mine));
    assert_eq!(pair(&url, p["code"].as_str().unwrap()).await.0, 200);
    assert!(!shared(mine));
    let grant = json!({"role":"member","workspaces":[mine],"minutes":1});
    let p = owner.call("devices.pair_start", grant.clone()).await.unwrap();
    assert!(shared(mine));
    assert!(!shared(other));
    owner.call("devices.pair_cancel", json!({"id":p["id"]})).await.unwrap();
    assert!(!shared(mine));
    owner.call("devices.pair_start", grant.clone()).await.unwrap();
    assert!(shared(mine));
    k.clock().advance(61_000);
    assert!(!shared(mine));
    let p = owner.call("devices.pair_start", grant).await.unwrap();
    let (_, login) = pair(&url, p["code"].as_str().unwrap()).await;
    assert!(shared(mine));
    assert!(!shared(other));
    owner.call("devices.revoke", json!({"id":login["ok"]["device_id"]})).await.unwrap();
    assert!(!shared(mine));
    k.shutdown().await;
}

#[path = "devices/chrome.rs"]
mod chrome;

#[path = "devices/history.rs"]
mod history;

#[tokio::test]
async fn compatible_peers_negotiate_before_any_calls_and_keep_the_legacy_shape() {
    let (k, url, owner) = engine().await;
    let endpoint = format!("{}/rpc", url.replace("http", "ws"));
    for (offer, revision, probe) in [
        (Value::Null, 0, false),
        (json!({"min":1,"max":1,"features":["probe"]}), 1, false),
        (json!({"min":1,"max":9,"features":["new","probe","probe"]}), 2, true),
        (json!({"min":2,"max":2}), 2, false),
    ] {
        let (mut ws, _) = tokio_tungstenite::connect_async(&endpoint).await.unwrap();
        let mut auth = json!({"token":owner});
        if !offer.is_null() {
            auth["protocol"] = offer;
        }
        ws.send(Message::Text(auth.to_string().into())).await.unwrap();
        let greeting: Value =
            serde_json::from_str(ws.next().await.unwrap().unwrap().to_text().unwrap()).unwrap();
        let hello = &greeting["hello"];
        if revision == 0 {
            assert!(hello.get("protocol").is_none());
            assert!(hello["version"].is_string() && hello["seq"].is_number());
        } else {
            assert_eq!(hello["protocol"]["revision"], revision);
            assert_eq!(hello["protocol"]["features"], if probe { json!(["probe"]) } else { json!([]) });
        }
        for frame in [json!({"id":1,"probe":true}), json!({"id":2,"op":"origin.check","input":{}})] {
            ws.send(Message::Text(frame.to_string().into())).await.unwrap();
            let reply: Value =
                serde_json::from_str(ws.next().await.unwrap().unwrap().to_text().unwrap()).unwrap();
            assert_eq!(reply["id"], frame["id"]);
            if frame["id"] == 1 {
                assert_eq!(reply["ok"] == true, probe);
            } else {
                assert_eq!(reply["ok"]["paired"], false);
            }
        }
    }
    for (token, min, max, code) in
        [(&owner[..], 3, 4, "conflict"), (&owner[..], 2, 1, "conflict"), ("invalid", 3, 4, "auth_required")]
    {
        let (mut ws, _) = tokio_tungstenite::connect_async(&endpoint).await.unwrap();
        let frame = json!({"token":token,"protocol":{"min":min,"max":max}});
        ws.send(Message::Text(frame.to_string().into())).await.unwrap();
        let reply: Value =
            serde_json::from_str(ws.next().await.unwrap().unwrap().to_text().unwrap()).unwrap();
        assert!(reply.get("hello").is_none());
        assert_eq!(reply["error"]["code"], code);
        assert_eq!(reply["error"]["data"]["reason"] == "protocol", code == "conflict");
    }
    k.shutdown().await;
}

#[path = "devices/scim.rs"]
mod scim;

#[tokio::test]
async fn sponsored_codes_do_not_revive_and_cancellation_reports_a_racing_join() {
    let (k, url, _) = engine().await;
    let c = testkit::owner(&k);
    let t = c.call("devices.team_create", team_request()).await.unwrap();
    let mut invite = json!({"team_id":t["id"], "name":"Mina", "role":"member",
        "workspaces":[t["first_id"], t["shared_id"]]});
    let first = c.call("devices.pair_start", invite.clone()).await.unwrap();
    let (_, d) = pair(&url, first["code"].as_str().unwrap()).await;
    let id = &d["ok"]["device_id"];
    let conflict = c.call("devices.pair_cancel", json!({"id":first["id"]})).await.unwrap_err();
    assert_eq!(conflict.code, chausar_kernel::Code::Conflict);
    assert!(conflict.recovery.is_some());
    invite["additional_device_for"] = id.clone();
    let pending = || c.call("devices.pair_start", invite.clone());
    let old = pending().await.unwrap();
    assert_eq!(preview(&url, &old).await.0, 200);
    for role in ["viewer", "member"] {
        c.call("devices.set_role", json!({"id":id,"role":role})).await.unwrap();
    }
    assert_eq!(pair(&url, old["code"].as_str().unwrap()).await.0, 404);
    let old = pending().await.unwrap();
    c.call("devices.set_workspaces", json!({"id":id,"workspaces":[t["first_id"]]})).await.unwrap();
    c.call("devices.set_workspaces", json!({"id":id,"workspaces":invite["workspaces"]})).await.unwrap();
    assert_eq!(preview(&url, &old).await.0, 404);
    let old = pending().await.unwrap();
    c.call(
        "devices.apply_custom_roles",
        json!({"device_id":id, "workspace_id":t["shared_id"],
        "roles":[], "reviewed_agents":{}}),
    )
    .await
    .unwrap();
    assert_eq!(c.call("devices.pairings", json!({})).await.unwrap(), json!([]));
    assert_eq!(pair(&url, old["code"].as_str().unwrap()).await.0, 404);
    let valid = pending().await.unwrap();
    let (_, d) = pair(&url, valid["code"].as_str().unwrap()).await;
    let second = d["ok"]["device_id"].as_str().unwrap();
    let roles = c.call("devices.custom_roles", json!({"workspace_id": t["shared_id"]})).await.unwrap();
    assert_eq!(roles["assignment_sets"][second], json!([]));
    let rooms = call(&url, d["ok"]["token"].as_str().unwrap(), "workspaces.list", json!({})).await.1;
    assert_eq!(rooms["ok"].as_array().unwrap().len(), 2);
    assert!(!rooms.to_string().contains("Hari"));
    k.shutdown().await;
}

#[path = "devices/restore.rs"]
mod restore;

#[path = "devices/leave_server.rs"]
mod leave_server;

#[tokio::test]
async fn phone_reviews_member_scope_and_leaves_other_invitations_unused() {
    for role in ["owner", "viewer", "member"] {
        let (k, url, owner) = engine().await;
        let (_, p) = call(&url, &owner, "devices.pair_start", json!({"role":role})).await;
        let code = p["ok"]["code"].as_str().unwrap();
        let client = reqwest::Client::new();
        let offer = client
            .post(format!("{url}/api/pair/preview"))
            .json(&json!({"code":code}))
            .send()
            .await
            .unwrap()
            .json::<Value>()
            .await
            .unwrap();
        let revision = offer["ok"]["revision"].as_str().unwrap();
        for rev in [None, Some("changed"), Some(revision)] {
            let r = client
                .post(format!("{url}/api/pair"))
                .json(&json!({"code":code, "revision":rev, "platform":"mobile-member"}))
                .send()
                .await
                .unwrap();
            let accepted = role == "member" && rev == Some(revision);
            assert_eq!(r.status().as_u16(), if accepted { 200 } else { 404 });
        }
        assert_eq!(pair(&url, code).await.0, if role == "member" { 404 } else { 200 });
        k.shutdown().await;
    }
}
