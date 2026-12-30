//! Owner profile, session and scoped machine access over HTTP and WebSocket.
use chausar_kernel::{Actor, Kernel, testkit};
use chausar_server::{App, Config, ServerModule, devices::DeviceGate};
use futures::{SinkExt, StreamExt};
use serde_json::{Value, json};
use std::net::SocketAddr;
use std::sync::Arc;
use tokio::sync::oneshot;
use tokio_tungstenite::tungstenite::Message as WsMsg;

async fn spawn_test_server() -> (Kernel, SocketAddr, String) {
    let k = testkit::kernel(vec![Box::new(ServerModule::default())]).await;
    let owner_token = chausar_server::owner_token(&k).unwrap();
    let gate: Arc<dyn chausar_server::Gate> = Arc::new(DeviceGate { owner: owner_token.clone() });
    let app = App { k: k.clone(), gate };
    let cfg = Config::local("127.0.0.1:0".parse().unwrap());
    let (tx, rx) = oneshot::channel();
    tokio::spawn(async move {
        let _ = chausar_server::serve(app, vec![], cfg, move |addr| {
            let _ = tx.send(addr);
        })
        .await;
    });
    let addr = rx.await.unwrap();
    (k, addr, owner_token)
}

#[tokio::test]
async fn account_profile_events_and_machine_access() {
    let (k, addr, owner_token) = spawn_test_server().await;
    let base_url = format!("http://{addr}");
    let http = reqwest::Client::builder().no_proxy().build().unwrap();

    let ws1 = k
        .ctx(Actor::Owner, None)
        .call("workspaces.create", json!({"name": "Shop One", "kind": "business"}))
        .await
        .unwrap();
    let ws1_id = ws1["id"].as_str().unwrap().to_string();
    let _ws2 = k
        .ctx(Actor::Owner, None)
        .call("workspaces.create", json!({"name": "Secret Vault Shop", "kind": "business"}))
        .await
        .unwrap();

    // 1. Subscribe live owner WebSocket to verify server-pushed account live events (OB-account-008).
    let (mut owner_ws, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/rpc")).await.unwrap();
    owner_ws.send(WsMsg::Text(json!({"token": owner_token}).to_string().into())).await.unwrap();
    let _hello = owner_ws.next().await.unwrap().unwrap();
    owner_ws
        .send(WsMsg::Text(json!({"id": 1, "subscribe": {"channels": ["*"]}}).to_string().into()))
        .await
        .unwrap();
    let _sub_ack = owner_ws.next().await.unwrap().unwrap();

    // 2. OB-account-002: Protected profile & avatar updates + validation.
    let err = k
        .ctx(Actor::Owner, None)
        .call("settings.set", json!({"key": "account:profile", "value": {"display_name": "Evil"}}))
        .await
        .unwrap_err();
    assert_eq!(err.code, chausar_kernel::Code::NotFound);

    let err = k
        .ctx(Actor::Owner, None)
        .call(
            "account.update_profile",
            json!({"expected_updated_at":0,"display_name": "Asha", "avatar_url": "http://insecure.example/a.png"}),
        )
        .await
        .unwrap_err();
    assert_eq!(err.code, chausar_kernel::Code::InvalidInput);

    let prof = k
        .ctx(Actor::Owner, None)
        .call(
            "account.update_profile",
            json!({"expected_updated_at":0,"display_name": "Asha Verma", "avatar_url": "https://cdn.example.org/asha.png", "avatar_color": "#059669"}),
        )
        .await
        .unwrap();
    assert_eq!(prof["display_name"], "Asha Verma");
    assert_eq!(prof["avatar_color"], "#059669");

    assert_eq!(
        k.ctx(Actor::Owner, None)
            .call("account.update_profile", json!({"expected_updated_at":0,"display_name":"Stale"}))
            .await
            .unwrap_err()
            .code,
        chausar_kernel::Code::Conflict
    );

    // Verify owner WebSocket received live pushed account profile_updated event!
    let pushed = tokio::time::timeout(std::time::Duration::from_secs(2), owner_ws.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    let pushed_text = pushed.to_text().unwrap();
    assert!(pushed_text.contains("\"profile_updated\""), "expected pushed account event, got {pushed_text}");

    // 4. OB-security-009: Least-privilege SHA-256 machine tokens enforced by DeviceGate over live HTTP & WS.
    let bad_role = k
        .ctx(Actor::Owner, None)
        .call("account.issue_machine_token", json!({"name": "CI", "workspace_id": ws1_id, "role": "owner"}))
        .await
        .unwrap_err();
    assert_eq!(bad_role.code, chausar_kernel::Code::InvalidInput);

    let issued = k
        .ctx(Actor::Owner, None)
        .call(
            "account.issue_machine_token",
            json!({"name": "POS Sync Script", "workspace_id": ws1_id, "role": "member", "ttl_hours": 24}),
        )
        .await
        .unwrap();
    let mt_id = issued["id"].as_str().unwrap().to_string();
    let mt_secret = issued["token"].as_str().unwrap().to_string();
    assert!(mt_secret.starts_with("cm_"));

    // Check regular files in the fixture home for the one-time response.
    for entry in std::fs::read_dir(k.home().root()).unwrap() {
        let path = entry.unwrap().path();
        if path.is_file() {
            let bytes = std::fs::read(&path).unwrap();
            assert!(
                !bytes.windows(mt_secret.len()).any(|w| w == mt_secret.as_bytes()),
                "plaintext machine token leaked into {}",
                path.display()
            );
        }
    }

    // Verify machine token authenticates live HTTP POST /api/op/workspaces.list and ONLY sees ws1!
    let ws_resp = http
        .post(format!("{base_url}/api/op/workspaces.list"))
        .bearer_auth(&mt_secret)
        .json(&json!({}))
        .send()
        .await
        .unwrap();
    assert_eq!(ws_resp.status(), 200);
    let ws_body: Value = ws_resp.json().await.unwrap();
    let visible = ws_body["ok"].as_array().unwrap();
    assert_eq!(visible.len(), 1);
    assert_eq!(visible[0]["id"], ws1_id);

    // Verify machine token appears in account.sessions & account.live_state.
    let sessions = k.ctx(Actor::Owner, None).call("account.sessions", json!({})).await.unwrap();
    assert!(sessions.as_array().unwrap().iter().any(|s| s["id"] == mt_id && s["kind"] == "machine_token"));
    let live = k.ctx(Actor::Owner, None).call("account.live_state", json!({})).await.unwrap();
    assert_eq!(live["active_sessions"], 1);
    assert_eq!(live["profile"]["display_name"], "Asha Verma");

    // Open live WebSocket with the machine token.
    let (mut mt_ws, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/rpc")).await.unwrap();
    mt_ws.send(WsMsg::Text(json!({"token": mt_secret}).to_string().into())).await.unwrap();
    let mt_hello = mt_ws.next().await.unwrap().unwrap();
    assert!(mt_hello.to_text().unwrap().contains("\"hello\""));

    // Revoke session via account.revoke_session -> live WS disconnects immediately & HTTP returns 401!
    k.ctx(Actor::Owner, None).call("account.revoke_session", json!({"session_id": mt_id})).await.unwrap();
    let mt_bye = tokio::time::timeout(std::time::Duration::from_secs(2), mt_ws.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert!(mt_bye.to_text().unwrap().contains("auth_required"));

    let revoked_http = http
        .post(format!("{base_url}/api/op/workspaces.list"))
        .bearer_auth(&mt_secret)
        .json(&json!({}))
        .send()
        .await
        .unwrap();
    assert_eq!(revoked_http.status(), 401);

    k.shutdown().await;
}

#[tokio::test]
async fn machine_expiration_ends_an_open_socket_and_rejects_new_requests() {
    let (k, addr, _) = spawn_test_server().await;
    let owner = k.ctx(Actor::Owner, None);
    let room = owner.call("workspaces.create", json!({"name":"One","kind":"business"})).await.unwrap();
    let issued = owner
        .call(
            "account.issue_machine_token",
            json!({"name":"Desk","workspace_id":room["id"],"role":"viewer","ttl_hours":1}),
        )
        .await
        .unwrap();
    let (mut ws, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/rpc")).await.unwrap();
    ws.send(WsMsg::Text(json!({"token":issued["token"]}).to_string().into())).await.unwrap();
    assert!(ws.next().await.unwrap().unwrap().to_text().unwrap().contains("hello"));
    k.clock().advance(chausar_kernel::HOUR + 1);
    let ended =
        tokio::time::timeout(std::time::Duration::from_secs(4), ws.next()).await.unwrap().unwrap().unwrap();
    assert!(ended.to_text().unwrap().contains("auth_required"));
    let response = reqwest::Client::new()
        .post(format!("http://{addr}/api/op/workspaces.list"))
        .bearer_auth(issued["token"].as_str().unwrap())
        .json(&json!({}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 401);
}
