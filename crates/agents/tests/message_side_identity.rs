//! Real device pairing and transcript reads through the router, without a listener.

use axum::body::{Body, to_bytes};
use axum::extract::ConnectInfo;
use axum::http::{Request, StatusCode};
use axum::response::Response;
use axum::{Router, ServiceExt};
use chausar_agents::{
    Agents,
    message::{self, NewMessage},
    types::{Part, Sender},
};
use chausar_kernel::{Ctx, testkit};
use chausar_providers::testkit::Scripted;
use chausar_server::{App, Config, ServerModule, devices::DeviceGate, router};
use rusqlite::params;
use serde_json::{Value, json};
use std::{convert::Infallible, net::SocketAddr, sync::Arc};

const HOST: &str = "synthetic-owner-bearer";
const LINKS: &str = "conversations.message_sides";
const RECORD: &str = "messages.record_revision";

struct Device {
    id: String,
    token: String,
}

struct Client {
    route: Router,
    workspace: String,
}

impl Client {
    async fn post(&self, path: &str, token: Option<&str>, input: Value) -> (StatusCode, Value) {
        async fn send(
            mut route: impl ServiceExt<Request<Body>, Response = Response, Error = Infallible>,
            request: Request<Body>,
        ) -> Response {
            route.call(request).await.unwrap()
        }
        let mut request = Request::post(path)
            .header("host", "127.0.0.1")
            .header("content-type", "application/json")
            .header("x-chausar-workspace", self.workspace.as_str())
            .extension(ConnectInfo("127.0.0.1:1234".parse::<SocketAddr>().unwrap()));
        if let Some(token) = token {
            request = request.header("authorization", format!("Bearer {token}"));
        }
        let response = send(self.route.clone(), request.body(Body::from(input.to_string())).unwrap()).await;
        let (parts, body) = response.into_parts();
        let answer = serde_json::from_slice(&to_bytes(body, 1024 * 1024).await.unwrap()).unwrap();
        (parts.status, answer)
    }

    async fn call(&self, token: &str, op: &str, input: Value) -> (StatusCode, Value) {
        self.post(&format!("/api/op/{op}"), Some(token), input).await
    }

    async fn ok(&self, token: &str, op: &str, input: Value) -> Value {
        let (status, mut answer) = self.call(token, op, input).await;
        assert_eq!(status, StatusCode::OK, "{op}: {}", answer["error"]);
        answer["ok"].take()
    }

    async fn pair(&self, offer: Value) -> Device {
        let invite = self.ok(HOST, "devices.pair_start", offer).await;
        let (status, answer) = self.post("/api/pair", None, json!({"code":invite["code"]})).await;
        assert_eq!(status, StatusCode::OK, "{}", answer["error"]);
        Device { id: field(&answer["ok"], "device_id").into(), token: field(&answer["ok"], "token").into() }
    }
}

fn field<'a>(record: &'a Value, key: &str) -> &'a str {
    record[key].as_str().unwrap()
}

fn insert_text(owner: &Ctx, chat: &str, sender: &Sender, text: &str) -> String {
    owner
        .write(|tx| {
            message::insert(tx, NewMessage::new(owner.workspace()?, chat, sender, vec![Part::text(text)]))
        })
        .unwrap()
}

struct Transcript {
    side: Value,
    message: String,
    text: &'static str,
    stamp: Value,
}

impl Transcript {
    fn reads(&self) -> [(&str, Value); 5] {
        let side = &self.side["id"];
        [
            ("conversations.get", json!({"id":side})),
            ("messages.get", json!({"id":self.message})),
            ("messages.list", json!({"conversation_id":side})),
            (RECORD, json!({"conversation_id":side})),
            (RECORD, json!({"conversation_id":side,"through":self.stamp["through"]})),
        ]
    }

    async fn readable(&self, client: &Client, token: &str) {
        let [chat, message, list, start, end] = self.reads();
        let chat = client.ok(token, chat.0, chat.1).await;
        assert_eq!(chat["id"], self.side["id"]);
        assert_eq!(chat["title"], self.side["title"]);
        let message = client.ok(token, message.0, message.1).await;
        assert_eq!(message["id"], self.message);
        assert_eq!(message["parts"][0]["text"], self.text);
        assert_eq!(client.ok(token, list.0, list.1).await, json!([message]));
        assert_eq!(client.ok(token, start.0, start.1).await, self.stamp);
        assert_eq!(client.ok(token, end.0, end.1).await, self.stamp);
    }

    async fn inaccessible(&self, client: &Client, token: &str, expected: StatusCode) {
        for (op, input) in self.reads() {
            let (status, answer) = client.call(token, op, input).await;
            assert_eq!(status, expected, "{op}: {}", answer["error"]);
            assert!(answer.get("ok").is_none());
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn message_side_links_and_downloads_follow_the_current_device_grant() {
    let k = testkit::kernel(vec![
        Box::new(chausar_providers::testkit::module(Scripted::echo())),
        Box::new(Agents),
        Box::new(ServerModule::default()),
    ])
    .await;
    let mut client = Client {
        route: router(
            App { k: k.clone(), gate: Arc::new(DeviceGate { owner: HOST.into() }) },
            &[],
            &Config::local("127.0.0.1:0".parse().unwrap()),
        ),
        workspace: testkit::first_workspace(&k),
    };
    let team = client
        .ok(
            HOST,
            "devices.team_create",
            json!({"id":"fixture-side-chat-team","shared":{"name":"Print studio"},
                "first_name":"Mina","first":{"name":"Mina notes"},
                "second_name":"Hari","second":{"name":"Hari notes"}}),
        )
        .await;
    client.workspace = field(&team, "shared_id").into();
    let tablet = client.pair(json!({"role":"owner","name":"Owner tablet"})).await;
    let phone = client.pair(json!({"role":"owner","name":"Owner phone"})).await;
    let invite = json!({"team_id":team["id"],"name":"Mina","role":"member",
        "workspaces":[team["first_id"],team["shared_id"]]});
    let member = client.pair(invite.clone()).await;
    let mut additional = invite;
    additional["additional_device_for"] = json!(member.id);
    let linked = client.pair(additional).await;
    // The same display name and workspace do not link an ordinary member device.
    let peer = client.pair(json!({"role":"member","name":"Mina","workspaces":[client.workspace]})).await;

    // These two owner devices have separate verified email sessions. The host is signed out of email.
    k.db()
        .write(|tx| {
            for (device, account, email) in [
                (&tablet, "fixture-tablet", "tablet@example.test"),
                (&phone, "fixture-phone", "phone@example.test"),
            ] {
                tx.execute("INSERT INTO email_accounts VALUES(?,?,?)", params![account, email, tx.now])?;
                tx.execute(
                    "INSERT INTO account_sessions(device,account_id,started_at,expires_at,generation)
                     VALUES(?,?,?,?,?)",
                    params![device.id, account, tx.now, tx.now + 60_000, account],
                )?;
            }
            Ok(())
        })
        .unwrap();
    assert_eq!(client.ok(HOST, "account.status", json!({})).await["session"], Value::Null);
    for (device, email) in [(&tablet, "tablet@example.test"), (&phone, "phone@example.test")] {
        assert_eq!(client.ok(&device.token, "people.me", json!({})).await["role"], "owner");
        assert_eq!(client.ok(&device.token, "account.status", json!({})).await["session"]["email"], email);
    }

    let ws = &client.workspace;
    let owner = k.ctx(chausar_kernel::Actor::Owner, Some(ws));
    let parent = client.ok(HOST, "conversations.create", json!({"title":"Print proof"})).await;
    let parent_id = field(&parent, "id");
    let anchor = insert_text(&owner, parent_id, &Sender::Owner, "Review the ink proof.");
    let original = client.ok(HOST, "messages.get", json!({"id":anchor})).await;
    let agent = Sender::Agent { agent_id: parent["agent_ids"][0].as_str().unwrap().into() };
    let mut transcripts = Vec::new();
    for (device, title, text) in [
        (&tablet, "Owner ink notes", "Use the dark blue ink."),
        (&member, "Member paper notes", "Use the heavier paper."),
    ] {
        let side = client
            .ok(
                &device.token,
                "conversations.open_message_side",
                json!({
                    "id":parent_id,"message_id":anchor,"expected_updated_at":original["updated_at"],
                    "agent_id":parent["agent_ids"][0],"title":title,
                }),
            )
            .await;
        assert_eq!(side["message_id"], anchor);
        let message = insert_text(&owner, field(&side, "id"), &agent, text);
        let stamp = client.ok(&device.token, RECORD, json!({"conversation_id":side["id"]})).await;
        assert_eq!(stamp["count"], 1);
        transcripts.push(Transcript { side, message, text, stamp });
    }
    let [owners, members] = transcripts.as_slice() else { panic!("expected both private side chats") };
    let parent_ref = || json!({"id":parent_id});
    for token in [HOST, &tablet.token, &phone.token] {
        assert_eq!(client.ok(token, LINKS, parent_ref()).await, json!([owners.side]));
        owners.readable(&client, token).await;
        members.inaccessible(&client, token, StatusCode::NOT_FOUND).await;
    }
    for device in [&member, &linked] {
        assert_eq!(client.ok(&device.token, LINKS, parent_ref()).await, json!([members.side]));
        members.readable(&client, &device.token).await;
        owners.inaccessible(&client, &device.token, StatusCode::NOT_FOUND).await;
    }

    client.ok(HOST, "devices.set_role", json!({"id":tablet.id,"role":"member","workspaces":[ws]})).await;
    client.ok(HOST, "devices.set_role", json!({"id":member.id,"role":"viewer"})).await;
    for device in [&peer, &tablet, &member] {
        assert_eq!(client.ok(&device.token, "conversations.get", parent_ref()).await["id"], parent_id);
        assert_eq!(client.ok(&device.token, LINKS, parent_ref()).await, json!([]));
        owners.inaccessible(&client, &device.token, StatusCode::NOT_FOUND).await;
        members.inaccessible(&client, &device.token, StatusCode::NOT_FOUND).await;
    }
    client.ok(HOST, "devices.set_role", json!({"id":member.id,"role":"member"})).await;
    assert_eq!(client.ok(&member.token, LINKS, parent_ref()).await, json!([]));
    members.inaccessible(&client, &member.token, StatusCode::NOT_FOUND).await;

    // A device losing its grant does not take an active linked reader's grant with it.
    for (device, transcript) in [(&phone, owners), (&linked, members)] {
        assert_eq!(client.ok(&device.token, LINKS, parent_ref()).await, json!([transcript.side]));
        transcript.readable(&client, &device.token).await;
        client.ok(HOST, "devices.revoke", json!({"id":device.id})).await;
        assert_eq!(client.call(&device.token, LINKS, parent_ref()).await.0, StatusCode::UNAUTHORIZED);
        transcript.inaccessible(&client, &device.token, StatusCode::UNAUTHORIZED).await;
    }
    owners.readable(&client, HOST).await;
    k.shutdown().await;
}
