//! A fictional directory speaks SCIM over a real loopback listener. Credentials
//! are all minted in a throwaway home and are never printed on test failure.
use super::{call, engine, pair};
use chausar_kernel::{Actor, Autonomy, Clock, Ctx, Module, Reach, Setup, testkit};
use chausar_server::{ServerModule, devices::Sessions};
use futures::{SinkExt, StreamExt};
use reqwest::Method;
use serde_json::{Value, json};
use std::time::Duration;
use tokio_tungstenite::tungstenite::Message;

const LIST: &str = "devices.directories";
const ADD: &str = "devices.directory_add";
const PAIR: &str = "devices.directory_pair";
const ROTATE: &str = "devices.directory_rotate";
const REMOVE: &str = "devices.directory_remove";
const NAME: &str = "sam@example.test";

async fn directory(url: &str, token: &str, method: Method, path: &str, input: Value, status: u16) -> Value {
    let response = reqwest::Client::builder()
        .no_proxy()
        .build()
        .unwrap()
        .request(method, format!("{url}/scim/v2/Users{path}"))
        .bearer_auth(token)
        .header("content-type", "application/scim+json")
        .body(input.to_string())
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), status);
    assert_eq!(response.headers()["cache-control"], "no-store");
    if status == 204 {
        return Value::Null;
    }
    assert_eq!(response.headers()["content-type"], "application/scim+json");
    let body = response.json::<Value>().await.unwrap();
    if status >= 400 {
        assert_eq!(body["status"], status.to_string());
    }
    assert!(!body.to_string().contains(token));
    body
}

async fn room(owner: &Ctx) -> String {
    owner.call("workspaces.create", json!({"name":"Paper studio","kind":"business"})).await.unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

async fn add(owner: &Ctx, room: &str, name: &str) -> Value {
    owner.call(ADD, json!({"name":name,"room":room})).await.unwrap()
}

async fn create(url: &str, token: &str) -> String {
    let user = directory(
        url,
        token,
        Method::POST,
        "",
        json!({"userName":NAME,"externalId":"studio-1","roles":["owner"],"every":true}),
        201,
    )
    .await;
    assert_eq!(user["active"], true);
    assert!(user["roles"].is_null() && user["token"].is_null());
    user["id"].as_str().unwrap().to_owned()
}

async fn invite(owner: &Ctx, member: &str) -> Value {
    let dirs = owner.call(LIST, json!({})).await.unwrap();
    for d in dirs.as_array().unwrap() {
        for m in d["members"].as_array().unwrap() {
            if m["id"] == member {
                return json!({"directory":d["id"],"member":member,"revision":m["revision"],"room":d["room"],"device_name":"Studio phone"});
            }
        }
    }
    panic!("member missing");
}

async fn device(url: &str, owner: &Ctx, invite: &Value) -> Value {
    let offer = owner.call(PAIR, invite.clone()).await.unwrap();
    assert_eq!(offer["role"], "member");
    assert_eq!(offer["workspaces"], json!([invite["room"]]));
    let (status, login) = pair(url, offer["code"].as_str().unwrap()).await;
    assert_eq!(status, 200);
    login["ok"].clone()
}

#[tokio::test]
async fn credentials_are_isolated_and_rotatable() {
    let (k, url, host) = engine().await;
    let owner = testkit::owner(&k);
    assert_eq!(owner.call(LIST, json!({})).await.unwrap(), json!([]));
    directory(&url, &host, Method::GET, "", Value::Null, 401).await;
    let room = room(&owner).await;
    let a = add(&owner, &room, "Paper").await;
    let b = add(&owner, &room, "Glass").await;
    let ta = a["token"].as_str().unwrap();
    let tb = b["token"].as_str().unwrap();
    assert_eq!(call(&url, ta, "people.me", json!({})).await.0, 401);
    let transport = reqwest::Client::builder().no_proxy().build().unwrap();
    let endpoint = format!("{url}/scim/v2/Users");
    for header in ["x-forwarded-proto", "x-chausar-relay"] {
        let refused = transport.get(&endpoint).bearer_auth(ta).header(header, "https").send().await.unwrap();
        assert_eq!(refused.status(), 403);
    }
    let user = create(&url, ta).await;
    let path = format!("/{user}");
    let duplicate = transport.get(&endpoint).bearer_auth(ta).bearer_auth(tb).send().await.unwrap();
    assert_eq!(duplicate.status(), 401);
    let forged = format!("{}.{}", b["directory"].as_str().unwrap(), ta.split_once('.').unwrap().1);
    directory(&url, &forged, Method::GET, "", Value::Null, 401).await;
    for method in [Method::GET, Method::DELETE, Method::PUT, Method::PATCH] {
        directory(&url, tb, method, &path, json!({"active":false}), 404).await;
    }
    assert_eq!(directory(&url, tb, Method::GET, "", Value::Null, 200).await["totalResults"], 0);
    let second = create(&url, tb).await;
    assert_ne!(user, second);
    let query = "?filter=userName%20eq%20%22SAM%40example.test%22&startIndex=1&count=1";
    let results = directory(&url, ta, Method::GET, query, Value::Null, 200).await;
    assert_eq!(results["Resources"][0]["id"], user);
    assert_eq!(results["totalResults"], 1);
    directory(&url, ta, Method::GET, "?filter=unsupported", Value::Null, 400).await;
    directory(&url, ta, Method::POST, "", json!({"userName":"SAM@example.test"}), 409).await;
    directory(&url, ta, Method::POST, "", json!({"userName":"other","externalId":"studio-1"}), 409).await;
    directory(&url, ta, Method::PUT, &path, json!({"active":false,"userName":"somebody-else"}), 400).await;
    directory(
        &url,
        ta,
        Method::PATCH,
        &path,
        json!({"Operations":[{"op":"replace","path":"roles","value":["owner"]}]}),
        400,
    )
    .await;
    let mut wrong = invite(&owner, &user).await;
    wrong["directory"] = b["directory"].clone();
    assert!(owner.call(PAIR, wrong).await.is_err());
    let rotated = owner.call(ROTATE, json!({"directory":a["directory"]})).await.unwrap();
    directory(&url, ta, Method::GET, "", Value::Null, 401).await;
    let current = rotated["token"].as_str().unwrap();
    assert_eq!(directory(&url, current, Method::GET, &path, Value::Null, 200).await["active"], true);
    let other = device(&url, &owner, &invite(&owner, &second).await).await;
    let first = device(&url, &owner, &invite(&owner, &user).await).await;
    let code = owner.call(PAIR, invite(&owner, &user).await).await.unwrap();
    owner.call(REMOVE, json!({"directory":a["directory"]})).await.unwrap();
    directory(&url, current, Method::GET, "", Value::Null, 401).await;
    assert_eq!(pair(&url, code["code"].as_str().unwrap()).await.0, 404);
    assert_eq!(call(&url, first["token"].as_str().unwrap(), "people.me", json!({})).await.0, 401);
    assert_eq!(call(&url, other["token"].as_str().unwrap(), "people.me", json!({})).await.0, 200);
    assert_eq!(directory(&url, tb, Method::GET, "", Value::Null, 200).await["totalResults"], 1);
    let audit = owner.call("devices.history", json!({})).await.unwrap().to_string();
    assert!(audit.contains("directory_rotated") && audit.contains("directory_revoked"));
    let events = serde_json::to_string(&k.db().events_after(0, 500).unwrap()).unwrap();
    for secret in [ta, tb, current, NAME, code["code"].as_str().unwrap()] {
        assert!(!audit.contains(secret) && !events.contains(secret));
    }
    assert!(!owner.call(LIST, json!({})).await.unwrap().to_string().contains(tb));
    k.shutdown().await;
}

#[tokio::test]
async fn offboarding_stops_only_bound_devices_pending_codes_and_in_flight_work() {
    let (k, url, _) = engine().await;
    let owner = testkit::owner(&k);
    let room = room(&owner).await;
    let a = add(&owner, &room, "Paper").await;
    let token = a["token"].as_str().unwrap();
    let user = create(&url, token).await;
    let path = format!("/{user}");
    let other =
        directory(&url, token, Method::POST, "", json!({"userName":"other","active":"False"}), 201).await;
    assert!(owner.call(PAIR, invite(&owner, other["id"].as_str().unwrap()).await).await.is_err());
    directory(
        &url,
        token,
        Method::PUT,
        &format!("/{}", other["id"].as_str().unwrap()),
        json!({"active":"True"}),
        200,
    )
    .await;
    assert!(owner.call("devices.list", json!({})).await.unwrap().as_array().unwrap().is_empty());
    let other = device(&url, &owner, &invite(&owner, other["id"].as_str().unwrap()).await).await;
    let ordinary =
        owner.call("devices.pair_start", json!({"name":"Studio phone","workspaces":[room]})).await.unwrap();
    let (_, ordinary) = pair(&url, ordinary["code"].as_str().unwrap()).await;
    let grant = invite(&owner, &user).await;
    for (key, value) in
        [("role", json!("owner")), ("every", json!(true)), ("room", json!(testkit::first_workspace(&k)))]
    {
        let mut bad = grant.clone();
        bad[key] = value;
        assert!(owner.call(PAIR, bad).await.is_err());
    }
    let one = device(&url, &owner, &grant).await;
    let two = device(&url, &owner, &grant).await;
    let pending = owner.call(PAIR, grant.clone()).await.unwrap();
    let id = one["device_id"].as_str().unwrap();
    let phone = one["token"].as_str().unwrap();
    directory(&url, phone, Method::GET, "", Value::Null, 401).await;
    let workspaces = call(&url, phone, "workspaces.list", json!({})).await.1;
    assert_eq!(workspaces["ok"].as_array().unwrap().len(), 1);
    assert_eq!(workspaces["ok"][0]["id"], room);
    assert_eq!(call(&url, phone, LIST, json!({})).await.0, 403);
    assert_eq!(call(&url, phone, "account.status", json!({})).await.0, 403);
    assert!(owner.call("devices.set_role", json!({"id":id,"role":"owner"})).await.is_err());
    assert!(owner.call("devices.set_workspaces", json!({"id":id,"every":true})).await.is_err());
    let (mut ws, _) =
        tokio_tungstenite::connect_async(format!("{}/rpc", url.replace("http", "ws"))).await.unwrap();
    ws.send(Message::Text(json!({"token":phone}).to_string().into())).await.unwrap();
    assert!(ws.next().await.unwrap().unwrap().to_text().unwrap().contains("hello"));
    let waiting = tokio::spawn(
        reqwest::Client::new()
            .post(format!("{url}/api/op/agents.list"))
            .header("x-chausar-workspace", &room)
            .bearer_auth(phone)
            .json(&json!({}))
            .send(),
    );
    let sessions = k.ext::<Sessions>().unwrap();
    testkit::eventually("HTTP and WebSocket attached", || sessions.count(id) == 2 || waiting.is_finished())
        .await;
    assert!(!waiting.is_finished());
    let off = json!({"Operations":[{"op":"Replace","path":"active","value":"False"}]});
    for _ in 0..2 {
        assert_eq!(directory(&url, token, Method::PATCH, &path, off.clone(), 200).await["active"], false);
    }
    let msg = tokio::time::timeout(Duration::from_secs(2), ws.next()).await.unwrap().unwrap().unwrap();
    assert!(msg.to_text().unwrap().contains("disconnected"));
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(2), waiting).await.unwrap().unwrap().unwrap().status(),
        401
    );
    directory(
        &url,
        token,
        Method::PATCH,
        &path,
        json!({"Operations":[{"op":"replace","value":{"active":true}}]}),
        200,
    )
    .await;
    assert!(owner.call(PAIR, grant).await.is_err());
    assert_eq!(pair(&url, pending["code"].as_str().unwrap()).await.0, 404);
    for old in [phone, two["token"].as_str().unwrap()] {
        assert_eq!(call(&url, old, "people.me", json!({})).await.0, 401);
    }
    let fresh = device(&url, &owner, &invite(&owner, &user).await).await;
    directory(&url, token, Method::DELETE, &path, Value::Null, 204).await;
    directory(&url, token, Method::GET, &path, Value::Null, 404).await;
    assert_ne!(create(&url, token).await, user);
    assert_eq!(call(&url, fresh["token"].as_str().unwrap(), "people.me", json!({})).await.0, 401);
    for unrelated in [other["token"].as_str().unwrap(), ordinary["ok"]["token"].as_str().unwrap()] {
        assert_eq!(call(&url, unrelated, "people.me", json!({})).await.0, 200);
    }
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
async fn only_the_direct_owner_can_manage_directories() {
    use Autonomy::*;
    for autonomy in [Suggest, Prepare, WithinLimits, Autonomous] {
        let k = testkit::kernel(vec![Box::new(ServerModule::default()), Box::new(Level(autonomy))]).await;
        let owner = testkit::owner(&k);
        let room = room(&owner).await;
        let d = add(&owner, &room, "Paper").await;
        let id = json!({"directory":d["directory"]});
        let workflow = Actor::Workflow {
            workflow_id: "w".into(),
            run_id: "r".into(),
            step: None,
            reach: Some(Reach { autonomy, agents: vec![], tools: None, author: None }),
        };
        for actor in [
            testkit::agent(&k, "fiction"),
            k.ctx(workflow, Some(&room)),
            owner.clone().with_device(Some("phone"), true),
            owner.clone().with_remote_origin(true),
        ] {
            for (op, input) in [
                (ADD, json!({"name":"Glass","room":room})),
                (REMOVE, id.clone()),
                (ROTATE, id.clone()),
                (
                    PAIR,
                    json!({"directory":d["directory"],"member":"test","revision":"test","room":room,"device_name":"Phone"}),
                ),
            ] {
                assert!(actor.call(op, input).await.is_err());
            }
            if let Ok(view) = actor.call(LIST, json!({})).await {
                assert!(view.is_null());
            }
        }
        assert_eq!(owner.call(LIST, json!({})).await.unwrap().as_array().unwrap().len(), 1);
        k.shutdown().await;
    }
}

#[tokio::test]
async fn restored_directory_credentials_and_pairings_are_retired() {
    let (k, url, _) = engine().await;
    let owner = testkit::owner(&k);
    let dir = add(&owner, &room(&owner).await, "Paper").await;
    let member = create(&url, dir["token"].as_str().unwrap()).await;
    let grant = invite(&owner, &member).await;
    device(&url, &owner, &grant).await;
    owner.call(PAIR, grant).await.unwrap();
    let copy = testkit::temp_home();
    std::fs::create_dir_all(copy.root()).unwrap();
    k.db().backup_to(&copy.root().join("chausar.sqlite")).unwrap();
    k.shutdown().await;
    let restored =
        testkit::open(copy, Clock::manual(testkit::START), vec![Box::new(ServerModule::default())]);
    restored.start().await.unwrap();
    let owner = restored.ctx(Actor::Owner, None);
    assert_eq!(owner.call(LIST, json!({})).await.unwrap(), json!([]));
    assert_eq!(owner.call("devices.pairings", json!({})).await.unwrap(), json!([]));
    assert!(owner.call("devices.list", json!({})).await.unwrap()[0]["revoked_at"].is_number());
    restored.shutdown().await;
}

#[tokio::test]
async fn leave_server_scopes_linked_devices_to_one_directory_record() {
    let (k, url, _) = engine().await;
    let owner = testkit::owner(&k);
    let room = room(&owner).await;
    let a = add(&owner, &room, "Paper").await;
    let b = add(&owner, &room, "Glass").await;
    let first = create(&url, a["token"].as_str().unwrap()).await;
    let other = create(&url, b["token"].as_str().unwrap()).await;
    let grant = invite(&owner, &first).await;
    let phone = device(&url, &owner, &grant).await;
    let tablet = device(&url, &owner, &grant).await;
    let peer = device(&url, &owner, &invite(&owner, &other).await).await;
    let ticket = owner.call(PAIR, grant).await.unwrap();
    let token = phone["token"].as_str().unwrap();
    let (status, answer) = call(&url, token, "devices.preview_leave_server", json!({})).await;
    assert_eq!(status, 200);
    assert_eq!(answer["ok"]["devices"], 2);
    assert_eq!(answer["ok"]["invitations"], 1);
    assert!(!answer.to_string().contains(NAME));
    assert_eq!(
        call(&url, token, "devices.leave_server", json!({"revision":answer["ok"]["revision"]})).await.0,
        200
    );
    assert_eq!(call(&url, tablet["token"].as_str().unwrap(), "people.me", json!({})).await.0, 401);
    assert_eq!(pair(&url, ticket["code"].as_str().unwrap()).await.0, 404);
    assert_eq!(call(&url, peer["token"].as_str().unwrap(), "people.me", json!({})).await.0, 200);
    assert_eq!(invite(&owner, &first).await["member"], first);
    k.shutdown().await;
}
