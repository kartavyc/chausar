use super::*;

const REVIEW: &str = "devices.preview_leave_server";
const LEAVE: &str = "devices.leave_server";

async fn join(c: &Ctx, url: &str, invite: Value) -> Value {
    let ticket = c.call("devices.pair_start", invite).await.unwrap();
    let (status, reply) = pair(url, ticket["code"].as_str().unwrap()).await;
    assert_eq!(status, 200, "{reply}");
    reply["ok"].clone()
}

async fn review(url: &str, token: &str) -> Value {
    let (status, reply) = call(url, token, REVIEW, json!({})).await;
    assert_eq!(status, 200, "{reply}");
    reply["ok"].clone()
}

#[tokio::test]
async fn standalone_pairings_are_independent_and_an_owner_cannot_leave() {
    let (k, url, host) = engine().await;
    let c = testkit::owner(&k);
    let owner = join(&c, &url, json!({"role":"owner"})).await;
    let viewer = join(&c, &url, json!({"name":"Lee","role":"viewer"})).await;
    let member = join(&c, &url, json!({"name":"Lee","role":"member"})).await;
    let token = viewer["token"].as_str().unwrap();
    let other = member["token"].as_str().unwrap();
    let me = call(&url, token, "people.me", json!({})).await.1;
    for op in [REVIEW, LEAVE] {
        assert!(me["ok"]["may"].as_array().unwrap().contains(&json!(op)), "{me}");
    }
    let r = review(&url, token).await;
    assert_eq!(r["devices"], 1);
    assert_eq!(r["linked"], false);
    let request = json!({"revision":r["revision"]});
    for owner in [host.as_str(), owner["token"].as_str().unwrap()] {
        assert_eq!(call(&url, owner, REVIEW, json!({})).await.0, 403);
        assert_eq!(call(&url, owner, LEAVE, request.clone()).await.0, 403);
    }
    assert_eq!(call(&url, other, LEAVE, request.clone()).await.0, 409);
    let mut forged = request.clone();
    forged["id"] = member["device_id"].clone();
    assert_ne!(call(&url, token, LEAVE, forged).await.0, 200);
    let (status, reply) = call(&url, token, LEAVE, request.clone()).await;
    assert_eq!(status, 200, "{reply}");
    assert_eq!(reply["ok"]["ok"], true);
    assert_eq!(call(&url, token, LEAVE, request).await.0, 401);
    assert_eq!(call(&url, other, "people.me", json!({})).await.0, 200);
    k.shutdown().await;
}
