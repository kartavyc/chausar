//! Real loopback HTTP, WebSocket and directory group lifecycle.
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
async fn authenticated_http_and_socket_expiry_and_group_removal() {
    let (k, addr, owner_token) = spawn_test_server().await;
    let base_url = format!("http://{addr}");
    let http = reqwest::Client::new();
    let ws = k
        .ctx(Actor::Owner, None)
        .call("workspaces.create", json!({"name": "Shop", "kind": "business"}))
        .await
        .unwrap();
    let ws_id = ws["id"].as_str().unwrap().to_string();

    // 1. OB-remote-016: /app and nested /app/* serve the web client shell over live HTTP.
    for path in ["/app", "/app/chat/123"] {
        let resp = http.get(format!("{base_url}{path}")).send().await.unwrap();
        assert_eq!(resp.status(), 200, "{path} should return 200");
        assert!(resp.text().await.unwrap().contains("html"));
    }

    let neg: Value = http
        .post(format!("{base_url}/api/op/servers.route_ticket"))
        .bearer_auth(&owner_token)
        .json(&json!({}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let ticket_id = neg["ok"]["ticket_id"].as_str().unwrap().to_string();
    let route_ticket = neg["ok"]["route_ticket"].as_str().unwrap().to_string();

    // Valid ticket passes live HTTP sync_collections.
    let sync_resp = http
        .post(format!("{base_url}/api/op/workspaces.sync_collections"))
        .bearer_auth(&owner_token)
        .header("x-chausar-workspace", &ws_id)
        .header("x-chausar-route-ticket", &route_ticket)
        .json(&json!({"have": {}}))
        .send()
        .await
        .unwrap();
    assert_eq!(sync_resp.status(), 200);
    let sync_body: Value = sync_resp.json().await.unwrap();
    assert!(sync_body["ok"]["upsert"].as_array().unwrap().iter().any(|w| w["id"] == ws_id));

    let mut have = sync_body["ok"]["versions"].clone();
    have["withdrawn"] = json!("stale");
    let delta =
        k.ctx(Actor::Owner, None).call("workspaces.sync_collections", json!({"have":have})).await.unwrap();
    assert_eq!(delta["upsert"], json!([]));
    assert_eq!(delta["delete"], json!(["withdrawn"]));

    // Tampered ticket is rejected by live HTTP gate with 401.
    let bad_resp = http
        .post(format!("{base_url}/api/op/workspaces.sync_collections"))
        .bearer_auth(&owner_token)
        .header("x-chausar-workspace", &ws_id)
        .header("x-chausar-route-ticket", format!("{route_ticket}0"))
        .json(&json!({"have": {}}))
        .send()
        .await
        .unwrap();
    assert_eq!(bad_resp.status(), 401);

    // Connect live WebSocket /rpc with valid route ticket.
    let (mut ws_stream, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/rpc")).await.unwrap();
    ws_stream
        .send(WsMsg::Text(json!({"token": owner_token, "ticket": route_ticket}).to_string().into()))
        .await
        .unwrap();
    let hello_msg = ws_stream.next().await.unwrap().unwrap();
    assert!(hello_msg.to_text().unwrap().contains("\"hello\""));

    // Revoke ticket -> live WebSocket receives disconnect error & HTTP calls fail with 401!
    k.ctx(Actor::Owner, None)
        .call("servers.revoke_route_ticket", json!({"ticket_id": ticket_id}))
        .await
        .unwrap();
    let bye_msg = tokio::time::timeout(std::time::Duration::from_secs(2), ws_stream.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert!(bye_msg.to_text().unwrap().contains("auth_required"));

    let revoked_resp = http
        .post(format!("{base_url}/api/op/workspaces.sync_collections"))
        .bearer_auth(&owner_token)
        .header("x-chausar-workspace", &ws_id)
        .header("x-chausar-route-ticket", &route_ticket)
        .json(&json!({"have": {}}))
        .send()
        .await
        .unwrap();
    assert_eq!(revoked_resp.status(), 401);

    // 4. OB-remote-010: Real SCIM 2.0 /scim/v2/Users + /scim/v2/Groups provisioning & revocation!
    let dir_out = k
        .ctx(Actor::Owner, None)
        .call("devices.directory_add", json!({"name": "Acme Okta", "room": ws_id}))
        .await
        .unwrap();
    let dir_id = dir_out["directory"].as_str().unwrap().to_string();
    let scim_token = dir_out["token"].as_str().unwrap().to_string();

    let created_user: Value = http
        .post(format!("{base_url}/scim/v2/Users"))
        .bearer_auth(&scim_token)
        .json(&json!({"userName": "neha@acme.test", "active": true}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let member_id = created_user["id"].as_str().unwrap().to_string();

    // Pair a real device for the provisioned member.
    let dirs = k.ctx(Actor::Owner, None).call("devices.directories", json!({})).await.unwrap();
    let rev = dirs[0]["members"][0]["revision"].as_str().unwrap().to_string();
    let pairing = k
        .ctx(Actor::Owner, None)
        .call(
            "devices.directory_pair",
            json!({"directory": dir_id, "member": member_id, "revision": rev, "room": ws_id, "device_name": "Neha Phone"}),
        )
        .await
        .unwrap();
    let pair_code = pairing["code"].as_str().unwrap().to_string();
    let paired: Value = http
        .post(format!("{base_url}/api/pair"))
        .json(&json!({"code": pair_code, "name": "Neha Phone", "platform": "ios"}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let member_token = paired["ok"]["token"].as_str().unwrap().to_string();

    // Member can call sync_collections before removal.
    let ok_member = http
        .post(format!("{base_url}/api/op/workspaces.sync_collections"))
        .bearer_auth(&member_token)
        .header("x-chausar-workspace", &ws_id)
        .json(&json!({"have": {}}))
        .send()
        .await
        .unwrap();
    assert_eq!(ok_member.status(), 200);
    let visible: Value = ok_member.json().await.unwrap();
    assert_eq!(visible["ok"]["upsert"].as_array().unwrap().len(), 1);
    assert_eq!(visible["ok"]["upsert"][0]["id"], ws_id);

    // Create SCIM group with member via POST /scim/v2/Groups.
    let grp_resp = http
        .post(format!("{base_url}/scim/v2/Groups"))
        .bearer_auth(&scim_token)
        .json(&json!({"displayName": "Sales Team", "members": [{"value": member_id}]}))
        .send()
        .await
        .unwrap();
    assert_eq!(grp_resp.status(), 201);
    let grp: Value = grp_resp.json().await.unwrap();
    let group_id = grp["id"].as_str().unwrap().to_string();

    // Remove member from SCIM group via PATCH /scim/v2/Groups/{id} -> revokes device immediately!
    let patch_resp = http
        .patch(format!("{base_url}/scim/v2/Groups/{group_id}"))
        .bearer_auth(&scim_token)
        .json(&json!({"Operations": [{"op": "remove", "path": "members", "value": [{"value": member_id}]}]}))
        .send()
        .await
        .unwrap();
    assert_eq!(patch_resp.status(), 200);

    // Member token is now rejected with 401!
    let denied_member = http
        .post(format!("{base_url}/api/op/workspaces.sync_collections"))
        .bearer_auth(&member_token)
        .header("x-chausar-workspace", &ws_id)
        .json(&json!({"have": {}}))
        .send()
        .await
        .unwrap();
    assert_eq!(denied_member.status(), 401);
}
