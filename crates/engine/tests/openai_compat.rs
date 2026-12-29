//! The scoped client endpoints over loopback HTTP, with disposable engines and simulated providers.

#[path = "openai_compat/mcp_client.rs"]
mod mcp_client;

use chausar_kernel::{Actor, Ctx, Kernel, testkit};
use chausar_providers::testkit::{Scripted, Step, answer, call, say};
use chausar_server::{App, Config, devices::DeviceGate, owner_token, serve, transfer::pack};
use futures::{SinkExt, StreamExt};
use reqwest::{Client, Response, StatusCode};
use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};
use tokio_tungstenite::tungstenite::Message;

type Socket = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

struct Desk {
    k: Kernel,
    owner: String,
    url: String,
    http: Client,
}

impl Desk {
    async fn start(brain: Arc<Scripted>, enabled: bool) -> Self {
        Self::start_clients(brain, enabled, false).await
    }

    fn modules(brain: Arc<Scripted>) -> Vec<Box<dyn chausar_kernel::Module>> {
        let mut modules = chausar_engine::modules();
        modules.retain(|m| m.name() != "providers");
        modules.push(Box::new(chausar_providers::testkit::module(brain)));
        modules
    }

    async fn start_clients(brain: Arc<Scripted>, openai_compat: bool, mcp_client: bool) -> Self {
        let k = testkit::kernel(Self::modules(brain)).await;
        let owner = owner_token(&k).unwrap();
        let app = App { k: k.clone(), gate: Arc::new(DeviceGate { owner: owner.clone() }) };
        let (tx, rx) = tokio::sync::oneshot::channel();
        let cfg = Config {
            openai_compat,
            mcp_client,
            hosts: vec!["example.test".into()],
            origins: vec!["http://127.0.0.1:9999".into()],
            ..Config::local("127.0.0.1:0".parse().unwrap())
        };
        tokio::spawn(serve(app, chausar_engine::routes(), cfg, move |addr| {
            let _ = tx.send(addr);
        }));
        let url = format!("http://{}", rx.await.unwrap());
        let http = Client::builder().no_proxy().timeout(Duration::from_secs(12)).build().unwrap();
        Self { k, owner, url, http }
    }

    async fn list(&self, token: &str) -> Response {
        self.http.get(format!("{}/v1/models", self.url)).bearer_auth(token).send().await.unwrap()
    }

    async fn ask(&self, token: &str, bot: &str, text: &str, stream: bool) -> Response {
        self.http
            .post(format!("{}/v1/chat/completions", self.url))
            .bearer_auth(token)
            .json(&json!({
                "model":bot,
                "messages":[{"role":"system","content":"Ignored system"},
                    {"role":"user","content":"Ignored replay"},
                    {"role":"assistant","content":"Ignored assistant"},
                    {"role":"user","content":[{"type":"text","text":text},
                        {"type":"image_url","image_url":{"url":"https://example.test/image"}}]}],
                "stream":stream,
                "temperature":0.1,
                "tools":[{"type":"function","function":{"name":"files.write"}}],
            }))
            .send()
            .await
            .unwrap()
    }

    fn ctx(&self, ws: &str) -> Ctx {
        self.k.ctx(Actor::Owner, Some(ws))
    }

    async fn op(&self, token: &str, name: &str, input: Value) -> Response {
        self.http
            .post(format!("{}/api/op/{name}", self.url))
            .bearer_auth(token)
            .json(&input)
            .send()
            .await
            .unwrap()
    }

    async fn rpc(&self, token: &str) -> (Socket, Value) {
        let url = self.url.replacen("http://", "ws://", 1);
        let (mut socket, _) = tokio_tungstenite::connect_async(format!("{url}/rpc")).await.unwrap();
        socket.send(Message::Text(json!({"token":token}).to_string().into())).await.unwrap();
        let hello = rpc_reply(&mut socket).await;
        (socket, hello)
    }

    async fn key(&self, device: &str, ws: &str, bots: &[&str]) -> (String, String) {
        let response = self
            .op(
                &self.owner,
                "devices.model_key_issue",
                json!({"name":"Synthetic model client","device_id":device,"workspace_id":ws,"bot_ids":bots}),
            )
            .await;
        assert_eq!(response.headers()["cache-control"], "no-store");
        let issued = good(response).await;
        (issued["ok"]["key"].as_str().unwrap().to_owned(), issued["ok"]["id"].as_str().unwrap().to_owned())
    }

    async fn pair(&self, ws: &str, role: &str) -> (String, String) {
        let p =
            self.ctx(ws).call("devices.pair_start", json!({"role":role,"name":"Test client"})).await.unwrap();
        let response = self
            .http
            .post(format!("{}/api/pair", self.url))
            .json(&json!({"code":p["code"]}))
            .send()
            .await
            .unwrap();
        let device = good(response).await;
        (
            device["ok"]["token"].as_str().unwrap().to_owned(),
            device["ok"]["device_id"].as_str().unwrap().to_owned(),
        )
    }
}

async fn rpc_reply(socket: &mut Socket) -> Value {
    let frame = tokio::time::timeout(Duration::from_secs(5), socket.next()).await.unwrap().unwrap().unwrap();
    serde_json::from_str(frame.to_text().unwrap()).unwrap()
}

async fn good(response: Response) -> Value {
    let status = response.status();
    let json: Value = response.json().await.unwrap();
    assert_eq!(status, StatusCode::OK, "{json}");
    json
}

async fn bot(c: &Ctx, name: &str) -> String {
    let a =
        c.call("agents.create", json!({"name":name,"autonomy":"autonomous","network":true})).await.unwrap();
    a["id"].as_str().unwrap().to_owned()
}

#[tokio::test(flavor = "multi_thread")]
async fn model_api_is_opt_in_and_requires_a_local_model_key() {
    let off = Desk::start(Scripted::echo(), false).await;
    let ws = testkit::first_workspace(&off.k);
    let off_bot = bot(&off.ctx(&ws), "Disabled sandbox").await;
    let (_, device) = off.pair(&ws, "member").await;
    let (off_key, _) = off.key(&device, &ws, &[&off_bot]).await;
    assert_eq!(off.list(&off_key).await.status(), StatusCode::NOT_FOUND);
    off.k.shutdown().await;

    let on = Desk::start(Scripted::echo(), true).await;
    let ws = testkit::first_workspace(&on.k);
    let bot = bot(&on.ctx(&ws), "Sandbox").await;
    let (bearer, device) = on.pair(&ws, "member").await;
    let (key, key_id) = on.key(&device, &ws, &[&bot]).await;
    for refused in [&on.owner, &bearer, "invalid"] {
        assert_eq!(on.list(refused).await.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(
            on.ask(refused, &bot, "Forbidden request", false).await.status(),
            StatusCode::UNAUTHORIZED
        );
    }
    assert_eq!(on.op(&bearer, "people.me", json!({})).await.status(), StatusCode::OK);
    assert_eq!(on.op(&key, "people.me", json!({})).await.status(), StatusCode::UNAUTHORIZED);
    let (_, denied) = on.rpc(&key).await;
    assert_eq!(denied["error"]["code"], "auth_required");
    assert_eq!(on.op(&bearer, "devices.model_keys", json!({})).await.status(), StatusCode::FORBIDDEN);
    let listed = good(on.op(&on.owner, "devices.model_keys", json!({})).await).await;
    assert_eq!(listed["ok"][0]["id"], key_id);
    assert_eq!(listed["ok"][0]["bot_ids"], json!([bot]));
    assert_eq!(listed["ok"][0]["reader_grant_active"], true);
    assert!(listed["ok"][0].get("key").is_none());
    assert!(listed["ok"][0].get("token_hash").is_none());
    let browser = on
        .http
        .get(format!("{}/v1/models", on.url))
        .bearer_auth(&key)
        .header("origin", "https://example.test")
        .send()
        .await
        .unwrap();
    assert_eq!(browser.status(), StatusCode::FORBIDDEN);
    let forwarded = on
        .http
        .get(format!("{}/v1/models", on.url))
        .bearer_auth(&key)
        .header("x-forwarded-for", "127.0.0.1")
        .send()
        .await
        .unwrap();
    assert_eq!(forwarded.status(), StatusCode::UNAUTHORIZED);
    let remote_issue = on
        .http
        .post(format!("{}/api/op/devices.model_key_issue", on.url))
        .bearer_auth(&on.owner)
        .header("x-forwarded-for", "127.0.0.1")
        .json(&json!({"name":"Remote client","device_id":device,"workspace_id":ws,"bot_ids":[bot]}))
        .send()
        .await
        .unwrap();
    assert_eq!(remote_issue.status(), StatusCode::FORBIDDEN);
    assert_eq!(good(on.list(&key).await).await["object"], "list");
    let malformed = on
        .http
        .post(format!("{}/api/v1/chat/completions", on.url))
        .bearer_auth(&key)
        .json(&json!({"model":bot,"messages":[
            {"role":"user","content":"Earlier message"},{"role":"assistant","content":"Finished"}
        ]}))
        .send()
        .await
        .unwrap();
    assert_eq!(malformed.status(), StatusCode::BAD_REQUEST);
    assert_eq!(malformed.json::<Value>().await.unwrap()["error"]["type"], "invalid_request_error");
    on.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn scoped_models_reuse_only_the_right_reader_and_bot_and_keep_text_out_of_exports() {
    let brain = Scripted::replying(|_| {
        vec![
            call("files.write", json!({"path":"unauthorized.txt","text":"should never be saved"})),
            answer("A fictional response."),
        ]
    });
    let desk = Desk::start(brain.clone(), true).await;
    let ws = testkit::first_workspace(&desk.k);
    let c = desk.ctx(&ws);
    let other = c.call("workspaces.create", json!({"name":"Other sandbox","kind":"business"})).await.unwrap()
        ["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let permitted = bot(&c, "Synthetic assistant").await;
    let readonly = bot(&c, "Read-only assistant").await;
    let unselected = bot(&c, "Unselected assistant").await;
    let foreign = bot(&desk.ctx(&other), "Another assistant").await;

    let (_, device) = desk.pair(&ws, "member").await;
    c.call(
        "devices.set_agents",
        json!({"id":device,"workspace_id":ws,
        "agents":{(permitted.clone()):"chat",(readonly.clone()):"view",(unselected.clone()):"chat"}}),
    )
    .await
    .unwrap();
    let (token, _) = desk.key(&device, &ws, &[&permitted]).await;
    let listed = good(desk.list(&token).await).await;
    assert_eq!(
        listed["data"],
        json!([{"id":permitted,"name":"Synthetic assistant",
        "object":"model","created":0,"owned_by":"chausar"}])
    );
    let (viewer, viewer_id) = desk.pair(&ws, "viewer").await;
    assert_eq!(desk.list(&viewer).await.status(), StatusCode::UNAUTHORIZED);
    for (device_id, workspace_id, bot_ids) in [
        (&device, &ws, vec![&readonly]),
        (&device, &ws, vec![&foreign]),
        (&device, &other, vec![&foreign]),
        (&device, &ws, vec![]),
        (&viewer_id, &ws, vec![&permitted]),
    ] {
        let denied = desk.op(
            &desk.owner,
            "devices.model_key_issue",
            json!({"name":"Out of scope","device_id":device_id,"workspace_id":workspace_id,"bot_ids":bot_ids}),
        ).await;
        assert_eq!(denied.status(), StatusCode::BAD_REQUEST);
    }
    for id in [&readonly, &unselected, &foreign, "agt_missing"] {
        let denied = desk.ask(&token, id, "Forbidden text", false).await;
        assert_eq!(denied.status(), StatusCode::NOT_FOUND);
    }
    let foreign_catalog = desk
        .http
        .get(format!("{}/api/v1/models", desk.url))
        .bearer_auth(&token)
        .header("x-chausar-workspace", &other)
        .send()
        .await
        .unwrap();
    assert_eq!(foreign_catalog.status(), StatusCode::NOT_FOUND);
    assert!(brain.seen().is_empty());

    let first = good(desk.ask(&token, "Synthetic assistant", "First synthetic request", false).await).await;
    assert_eq!(first["model"], permitted);
    assert_eq!(first["choices"][0]["message"]["content"], "A fictional response.");
    assert_eq!(first["choices"][0]["finish_reason"], "stop");
    let (rotated, _) = desk.key(&device, &ws, &[&permitted]).await;
    assert!(rotated != token);
    good(desk.ask(&rotated, &permitted, "Another synthetic request", false).await).await;
    let (other_bearer, other_device) = desk.pair(&ws, "member").await;
    let (other_key, _) = desk.key(&other_device, &ws, &[&permitted, &readonly]).await;
    assert_eq!(desk.list(&other_bearer).await.status(), StatusCode::UNAUTHORIZED);
    good(desk.ask(&other_key, &permitted, "Separate reader request", false).await).await;
    good(desk.ask(&other_key, &readonly, "Separate bot request", false).await).await;
    let seen = brain.seen();
    assert_eq!(seen.len(), 4);
    for turn in &seen {
        let text = turn.text();
        assert!(text.contains("<outside source=\"model client\">"), "{text}");
        assert!(!text.contains("Ignored"));
        assert!(turn.tools.is_empty() && !turn.network && !turn.own_tools && !turn.had_mcp);
        assert_eq!(turn.results.len(), 1);
        assert!(turn.results[0].is_err());
    }
    assert!(seen[1].history.iter().any(|msg| msg.text.contains("First synthetic request")));
    assert!(!seen[1].text().contains("First synthetic request"));
    assert!(seen[2].history.is_empty() && seen[3].history.is_empty());
    let active_conversations: i64 =
        desk.k
            .db()
            .read(|db| {
                Ok(db.query_row(
        "SELECT count(*) FROM conversations WHERE workspace_id=? AND origin GLOB 'model-client:*'",
        [&ws], |r| r.get(0),
    )?)
            })
            .unwrap();
    assert_eq!(active_conversations, 3);

    c.call("conversations.create", json!({"title":"Portable test chat","agent_ids":[permitted]}))
        .await
        .unwrap();
    let archive = desk.k.home().root().join("synthetic-export.chausar");
    pack::export(&desk.k, &ws, None, &archive).unwrap();
    let contents = String::from_utf8_lossy(&std::fs::read(archive).unwrap()).into_owned();
    assert!(contents.contains("Portable test chat"));
    assert!(!contents.contains("model-client:"));
    assert!(!contents.contains("First synthetic request"));
    assert!(!contents.contains("A fictional response."));
    c.call("devices.set_workspaces", json!({"id":device,"workspaces":[other]})).await.unwrap();
    c.call("devices.set_workspaces", json!({"id":device,"workspaces":[ws]})).await.unwrap();
    assert_eq!(desk.list(&token).await.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(desk.list(&rotated).await.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(desk.list(&other_key).await.status(), StatusCode::OK);
    desk.k.shutdown().await;
}

// A single answer may span multiple SSE events, and HTTP chunks may split
// an event. Only complete data lines contribute text to the answer.
fn answer_text(stream: &str) -> String {
    let mut output = String::new();
    for line in stream.split_inclusive('\n').filter(|l| l.ends_with('\n')) {
        let Some(data) = line.strip_prefix("data: ") else { continue };
        if data.trim_end() == "[DONE]" {
            break;
        }
        let event: Value = serde_json::from_str(data).unwrap();
        assert_eq!(event["object"], "chat.completion.chunk");
        if let Some(content) = event["choices"][0]["delta"]["content"].as_str() {
            output.push_str(content);
        }
    }
    output
}

async fn next_text(response: &mut Response, target: &str) -> String {
    read_until(response, |s| s.contains(target)).await
}

async fn partial_answer(response: &mut Response) -> String {
    read_until(response, |s| answer_text(s) == "Partial synthetic answer").await
}

async fn read_until(response: &mut Response, ready: impl Fn(&str) -> bool) -> String {
    let mut buf = Vec::new();
    tokio::time::timeout(Duration::from_secs(8), async {
        while let Some(data) = response.chunk().await.unwrap() {
            buf.extend_from_slice(&data);
            if let Ok(text) = std::str::from_utf8(&buf)
                && ready(text)
            {
                return;
            }
        }
        panic!("Stream ended early: {}", String::from_utf8_lossy(&buf));
    })
    .await
    .unwrap();
    String::from_utf8(buf).unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn stream_disconnect_and_revocation_stop_the_exact_run() {
    let brain = Scripted::replying(|turn| {
        if turn.text().contains("Complete normally") {
            vec![answer("Final synthetic answer")]
        } else {
            vec![say("Partial synthetic answer"), Step::Hang]
        }
    });
    let desk = Desk::start(brain.clone(), true).await;
    let ws = testkit::first_workspace(&desk.k);
    let c = desk.ctx(&ws);
    let bot = bot(&c, "Streaming sandbox").await;
    let (device_bearer, device) = desk.pair(&ws, "member").await;
    let (token, key_id) = desk.key(&device, &ws, &[&bot]).await;
    let (sibling_key, _) = desk.key(&device, &ws, &[&bot]).await;
    let (independent_bearer, independent_device) = desk.pair(&ws, "member").await;
    let (independent_key, _) = desk.key(&independent_device, &ws, &[&bot]).await;
    let (mut independent_socket, hello) = desk.rpc(&independent_bearer).await;
    assert!(hello["hello"].is_object());

    let mut reply = desk.ask(&token, &bot, "Wait for disconnect", true).await;
    assert_eq!(reply.status(), StatusCode::OK);
    assert_eq!(reply.headers()["cache-control"], "no-store");
    assert!(reply.headers()["content-type"].to_str().unwrap().starts_with("text/event-stream"));
    let data = partial_answer(&mut reply).await;
    assert!(data.contains("chat.completion.chunk") && !data.contains("[DONE]"));
    let first = brain.last().unwrap().run_id;
    let busy = desk.ask(&token, &bot, "Do not join pending work", false).await;
    assert_eq!(busy.status(), StatusCode::CONFLICT);
    drop(reply);
    wait_for_stop(&desk, &first).await;

    let mut reply = desk.ask(&token, &bot, "Wait for reduced access", true).await;
    partial_answer(&mut reply).await;
    let reduced = brain.last().unwrap().run_id;
    c.call("devices.set_agents", json!({"id":device,"workspace_id":ws,"agents":{(bot.clone()):"view"}}))
        .await
        .unwrap();
    assert!(reply.text().await.unwrap().contains("authentication_error"));
    wait_for_stop(&desk, &reduced).await;
    assert_eq!(good(desk.list(&token).await).await["data"], json!([]));
    c.call("devices.set_agents", json!({"id":device,"workspace_id":ws,"agents":{(bot.clone()):"chat"}}))
        .await
        .unwrap();

    let mut reply = desk.ask(&token, &bot, "Wait for key revocation", true).await;
    partial_answer(&mut reply).await;
    let revoked = brain.last().unwrap().run_id;
    assert_ne!(first, revoked);
    good(desk.op(&desk.owner, "devices.model_key_revoke", json!({"id":key_id})).await).await;
    let ended = reply.text().await.unwrap();
    assert!(ended.contains("authentication_error") && !ended.contains("[DONE]"), "{ended}");
    assert_eq!(desk.list(&token).await.status(), StatusCode::UNAUTHORIZED);
    wait_for_stop(&desk, &revoked).await;
    assert_eq!(desk.list(&sibling_key).await.status(), StatusCode::OK);
    assert_eq!(desk.op(&device_bearer, "people.me", json!({})).await.status(), StatusCode::OK);
    let listed = good(desk.op(&desk.owner, "devices.model_keys", json!({})).await).await;
    let revoked_key = listed["ok"].as_array().unwrap().iter().find(|key| key["id"] == key_id).unwrap();
    assert!(revoked_key["revoked_at"].is_number());

    let mut reply = desk.ask(&sibling_key, &bot, "Wait for device revocation", true).await;
    partial_answer(&mut reply).await;
    let revoked = brain.last().unwrap().run_id;
    c.call("devices.revoke", json!({"id":device})).await.unwrap();
    let ended = reply.text().await.unwrap();
    assert!(ended.contains("authentication_error") && !ended.contains("[DONE]"), "{ended}");
    assert_eq!(desk.list(&sibling_key).await.status(), StatusCode::UNAUTHORIZED);
    wait_for_stop(&desk, &revoked).await;

    independent_socket
        .send(Message::Text(json!({"id":1,"op":"people.me","workspace":ws}).to_string().into()))
        .await
        .unwrap();
    assert_eq!(rpc_reply(&mut independent_socket).await["ok"]["role"], "member");
    drop(independent_socket);
    assert_eq!(desk.list(&independent_bearer).await.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(
        desk.ask(&independent_bearer, &bot, "Forbidden request", false).await.status(),
        StatusCode::UNAUTHORIZED
    );
    let clean = desk.ask(&independent_key, &bot, "Complete normally", true).await.text().await.unwrap();
    assert_eq!(answer_text(&clean), "Final synthetic answer", "{clean}");
    assert!(clean.trim_end().ends_with("data: [DONE]"), "{clean}");
    assert!(!clean.contains("Partial synthetic answer"));
    desk.k.shutdown().await;
}

async fn wait_for_stop(desk: &Desk, run: &str) {
    testkit::eventually("model client turn stopped", || {
        desk.k
            .db()
            .read(|db| {
                Ok(db.query_row("SELECT state FROM runs WHERE id=?", [run], |r| r.get::<_, String>(0))?)
            })
            .is_ok_and(|s| s == "stopped")
    })
    .await;
}
