//! One key's minute, the owner's key cap and what a role change does to a key.
use super::*;
use chausar_kernel::Code;

const SETTINGS: &str = "devices.client_key_settings";

fn input(device: &str, ws: &str, agent: &str) -> Value {
    json!({"name":"Fictional client","device_id":device,"workspace_id":ws,"bot_ids":[agent]})
}

async fn limited(response: Response, key: &str) -> Value {
    assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(response.headers()["cache-control"], "no-store");
    let wait: u64 = response.headers()["retry-after"].to_str().unwrap().parse().unwrap();
    assert!((1..=60).contains(&wait), "{wait}");
    let body = response.text().await.unwrap();
    assert!(!body.contains(key));
    serde_json::from_str(&body).unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn every_request_one_key_makes_shares_its_minute() {
    let brain = Scripted::echo();
    let desk = Desk::start_clients(brain.clone(), true, true).await;
    let ws = testkit::first_workspace(&desk.k);
    let agent = bot(&desk.ctx(&ws), "Fictional counter").await;
    let (member, device) = desk.pair(&ws, "member").await;
    let (model, model_id) = desk.key(&device, &ws, &[&agent]).await;
    let (sibling, _) = desk.key(&device, &ws, &[&agent]).await;
    let (mcp, _) = issue(&desk, &device, &ws, &[&agent]).await;

    for _ in 0..58 {
        assert_eq!(desk.list(&model).await.status(), StatusCode::OK);
    }
    // Requests that are refused after the key is verified use a place too.
    assert_eq!(desk.ask(&model, "agt_missing", "Unknown", false).await.status(), StatusCode::NOT_FOUND);
    assert_eq!(desk.ask(&model, &agent, " ", false).await.status(), StatusCode::BAD_REQUEST);
    let refused = limited(desk.list(&model).await, &model).await;
    assert_eq!(refused["error"]["type"], "rate_limit_error");
    limited(desk.ask(&model, &agent, "Never reaches the agent", true).await, &model).await;
    assert!(brain.seen().is_empty());

    let task = || desk.http.get(format!("{}/api/v1/tasks/run_missing", desk.url)).bearer_auth(&mcp);
    let ping = || request(&desk, &mcp).json(&rpc("ping", json!({})));
    for _ in 0..59 {
        assert_eq!(ping().send().await.unwrap().status(), StatusCode::OK);
    }
    assert_eq!(task().send().await.unwrap().status(), StatusCode::NOT_FOUND);
    assert!(limited(ping().send().await.unwrap(), &mcp).await["error"]["code"].is_i64());
    assert_eq!(limited(task().send().await.unwrap(), &mcp).await["error"]["code"], "rate_limited");

    // Another key and the member's own device are unaffected. A revoked key says only that.
    assert_eq!(desk.list(&sibling).await.status(), StatusCode::OK);
    assert_eq!(desk.op(&member, "people.me", json!({})).await.status(), StatusCode::OK);
    good(desk.op(&desk.owner, "devices.model_key_revoke", json!({"id":model_id})).await).await;
    assert_eq!(desk.list(&model).await.status(), StatusCode::UNAUTHORIZED);
    desk.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn both_kinds_of_key_share_one_cap_across_workspaces() {
    let desk = Desk::start_clients(Scripted::echo(), true, true).await;
    let ws = testkit::first_workspace(&desk.k);
    let c = desk.ctx(&ws);
    let other = c.call("workspaces.create", json!({"name":"Other sandbox","kind":"business"})).await.unwrap()
        ["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let here = bot(&c, "Fictional clerk").await;
    let there = bot(&desk.ctx(&other), "Fictional printer").await;
    let (_, device) = desk.pair(&ws, "member").await;
    c.call("devices.set_workspaces", json!({"id":device,"workspaces":[ws, other]})).await.unwrap();
    let (_, leaving) = desk.pair(&ws, "member").await;

    let old = c.call("devices.model_key_issue", input(&leaving, &ws, &here)).await.unwrap();
    for i in 0..48 {
        let (op, place, agent) = if i % 2 == 0 {
            ("devices.model_key_issue", &ws, &here)
        } else {
            ("devices.mcp_key_issue", &other, &there)
        };
        c.call(op, input(&device, place, agent)).await.unwrap();
    }
    // Two requests race for the last place.
    let (a, b) = tokio::join!(
        c.call("devices.model_key_issue", input(&device, &ws, &here)),
        c.call("devices.mcp_key_issue", input(&device, &other, &there)),
    );
    let (won, lost) = if a.is_ok() { (a, b) } else { (b, a) };
    let won = won.unwrap();
    assert_eq!(lost.unwrap_err().code, Code::Conflict);
    for place in [&ws, &other] {
        let settings = desk.ctx(place).call(SETTINGS, json!({})).await.unwrap();
        assert_eq!((&settings["keys_in_use"], &settings["key_limit"]), (&json!(50), &json!(50)));
    }
    assert_eq!(desk.list(old["key"].as_str().unwrap()).await.status(), StatusCode::OK);

    // A key whose member lost access keeps its place until the owner revokes it. Revoking it twice
    // opens one place, not two.
    c.call("devices.set_role", json!({"id":leaving,"role":"viewer"})).await.unwrap();
    let again = || c.call("devices.model_key_issue", input(&device, &ws, &here));
    assert_eq!(again().await.unwrap_err().code, Code::Conflict);
    for _ in 0..2 {
        c.call("devices.model_key_revoke", json!({"id":old["id"]})).await.unwrap();
    }
    assert_ne!(again().await.unwrap()["id"], won["id"]);
    assert_eq!(again().await.unwrap_err().code, Code::Conflict);
    desk.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_role_change_ends_a_key_even_when_the_role_is_restored() {
    let desk = Desk::start_clients(Scripted::echo(), true, true).await;
    let ws = testkit::first_workspace(&desk.k);
    let c = desk.ctx(&ws);
    let agent = bot(&c, "Fictional archivist").await;
    for role in ["viewer", "owner"] {
        let (_, device) = desk.pair(&ws, "member").await;
        let (model, id) = desk.key(&device, &ws, &[&agent]).await;
        let (mcp, _) = issue(&desk, &device, &ws, &[&agent]).await;
        assert_eq!(desk.list(&model).await.status(), StatusCode::OK);
        for change in
            [json!({"id":device,"role":role}), json!({"id":device,"role":"member","workspaces":[ws]})]
        {
            c.call("devices.set_role", change).await.unwrap();
            assert_eq!(desk.list(&model).await.status(), StatusCode::UNAUTHORIZED);
            let ping = request(&desk, &mcp).json(&rpc("ping", json!({})));
            assert_eq!(ping.send().await.unwrap().status(), StatusCode::UNAUTHORIZED);
        }
        let listed = c.call("devices.model_keys", json!({})).await.unwrap();
        let ended = listed.as_array().unwrap().iter().find(|key| key["id"] == id.as_str()).unwrap();
        assert_eq!(ended["reader_grant_active"], false);
        assert!(ended["revoked_at"].is_null());
        let (fresh, _) = desk.key(&device, &ws, &[&agent]).await;
        assert_eq!(desk.list(&fresh).await.status(), StatusCode::OK);
    }
    desk.k.shutdown().await;
}
