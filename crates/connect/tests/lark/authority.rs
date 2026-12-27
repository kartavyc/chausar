use super::*;
use std::time::Duration;

const TEAM: &str = "team-lark-fixture";
const SET_POLICY: &str = "devices.set_team_integration_policy";
const START: &str = "connections.start";
const FINISH: &str = "connections.finish";

async fn team(k: &Kernel) -> Ctx {
    let saved = testkit::owner(k)
        .call(
            "devices.team_create",
            json!({
                "id":TEAM,"shared":{"name":"Fixture shared"},
                "first_name":"Asha","first":{"name":"Fixture first"},
                "second_name":"Mira","second":{"name":"Fixture second"},
            }),
        )
        .await
        .unwrap();
    k.ctx(Actor::Owner, Some(saved["first_id"].as_str().unwrap()))
}

async fn policy(c: &Ctx, allowed: bool) {
    c.call(SET_POLICY, json!({"team_id":TEAM,"allow_personal_integrations":allowed})).await.unwrap();
}

async fn checking(p: &Provider) {
    tokio::time::timeout(Duration::from_secs(30), p.checking.notified())
        .await
        .expect("provider identity check started");
}

#[tokio::test]
async fn disabling_personal_integrations_while_signing_in_keeps_the_bot_unconnected() {
    let (k, p, callbacks) = fixture().await;
    let c = team(&k).await;
    let step = c.call(START, json!({"connector":"lark"})).await.unwrap();
    let id = step["connection_id"].as_str().unwrap();
    let finish = json!({"connection_id":id,"values":values("lark")});

    p.pause_identity.store(true, Ordering::SeqCst);
    let disable = async {
        checking(&p).await;
        policy(&c, false).await;
        p.pause_identity.store(false, Ordering::SeqCst);
        p.resume.notify_one();
    };
    let (result, ()) = tokio::join!(c.call(FINISH, finish.clone()), disable);
    assert_eq!(result.unwrap_err().code, Code::Denied);
    assert_eq!(c.call("connections.get", json!({"id":id})).await.unwrap()["state"], "signing_in");
    assert_eq!(c.call(START, json!({"connector":"lark"})).await.unwrap_err().code, Code::Denied);
    assert_eq!(c.call(FINISH, finish.clone()).await.unwrap_err().code, Code::Denied);
    assert_eq!(p.token_requests.load(Ordering::SeqCst), 1);
    let url = format!("{callbacks}/hooks/connect/lark/{id}");
    assert_eq!(callback(&url, event(1, "While paused")).await.status(), StatusCode::NOT_FOUND);
    assert_eq!(threads(&c, id).await, json!([]));

    policy(&c, true).await;
    assert_eq!(c.call(FINISH, finish).await.unwrap()["connection"]["state"], "ready");
    assert_eq!(callback(&url, event(1, "After enabling")).await.status(), StatusCode::OK);
    assert_eq!(view(&c, id).await["messages"][0]["text"], "After enabling");
    k.shutdown().await;
}

#[tokio::test]
async fn disabling_personal_integrations_blocks_an_existing_bots_callbacks_and_replies() {
    let (k, p, callbacks) = fixture().await;
    let c = team(&k).await;
    let id = connect(&c, "feishu").await;
    let url = format!("{callbacks}/hooks/connect/lark/{id}");
    assert_eq!(callback(&url, event(1, "Hello")).await.status(), StatusCode::OK);
    let input = draft(&view(&c, &id).await, "Reviewed reply");
    let approved = c.call(REVIEW, input.clone()).await.unwrap();

    p.pause_identity.store(true, Ordering::SeqCst);
    let disable = async {
        checking(&p).await;
        policy(&c, false).await;
        p.pause_identity.store(false, Ordering::SeqCst);
        p.resume.notify_one();
    };
    let (result, ()) = tokio::join!(c.call(SEND, approved.clone()), disable);
    assert_eq!(result.unwrap_err().code, Code::Denied);
    assert_eq!(c.call(REVIEW, input.clone()).await.unwrap_err().code, Code::Denied);
    assert_eq!(c.call(SEND, approved).await.unwrap_err().code, Code::Denied);
    for op in ["connections.test", "connections.repair"] {
        assert_eq!(c.call(op, json!({"id":id})).await.unwrap_err().code, Code::Denied);
    }
    assert_eq!(c.call("connections.get", json!({"id":id})).await.unwrap()["state"], "ready");
    let challenge = json!({"type":"url_verification","token":CALLBACK,"challenge":"verify-me"});
    let response = callback(&url, challenge).await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert_eq!(response.json::<Value>().await.unwrap(), json!({}));
    assert_eq!(callback(&url, event(2, "While paused")).await.status(), StatusCode::NOT_FOUND);
    assert_eq!(view(&c, &id).await["messages"].as_array().unwrap().len(), 1);
    assert_eq!(p.token_requests.load(Ordering::SeqCst), 2);
    assert!(p.posts.lock().unwrap().is_empty());

    policy(&c, true).await;
    assert_eq!(callback(&url, event(2, "After enabling")).await.status(), StatusCode::OK);
    assert_eq!(view(&c, &id).await["messages"].as_array().unwrap().len(), 2);
    k.shutdown().await;
}

#[tokio::test]
async fn a_review_requires_the_same_uninterrupted_owner_device_grant() {
    let (k, p, callbacks) = fixture().await;
    let host = testkit::owner(&k);
    let id = connect(&host, "lark").await;
    assert_eq!(
        callback(&format!("{callbacks}/hooks/connect/lark/{id}"), event(1, "Hello")).await.status(),
        StatusCode::OK
    );
    let input = draft(&view(&host, &id).await, "Reviewed reply");
    host.write(|tx| {
        tx.execute(
            "INSERT INTO devices(id,name,role,token_hash,created_at) VALUES
             ('downgraded','Fixture owner 1','owner','fixture-1',?1),
             ('revoked','Fixture owner 2','owner','fixture-2',?1)",
            [tx.now],
        )?;
        Ok(())
    })
    .unwrap();

    for (device, op, change) in [
        ("downgraded", "devices.set_role", json!({"id":"downgraded","role":"member","every":true})),
        ("revoked", "devices.revoke", json!({"id":"revoked"})),
    ] {
        let paired = host.clone().with_device(Some(device), true);
        let approved = paired.call(REVIEW, input.clone()).await.unwrap();
        assert_eq!(host.call(SEND, approved.clone()).await.unwrap_err().code, Code::Conflict);

        p.pause_identity.store(true, Ordering::SeqCst);
        let revoke = async {
            checking(&p).await;
            host.call(op, change).await.unwrap();
            p.pause_identity.store(false, Ordering::SeqCst);
            p.resume.notify_one();
        };
        let (result, ()) = tokio::join!(paired.call(SEND, approved.clone()), revoke);
        assert_eq!(result.unwrap_err().code, Code::Denied);
        assert_eq!(paired.call(REVIEW, input.clone()).await.unwrap_err().code, Code::Denied);
        if device == "downgraded" {
            host.call("devices.set_role", json!({"id":device,"role":"owner"})).await.unwrap();
            assert_eq!(paired.call(SEND, approved).await.unwrap_err().code, Code::Conflict);
        }
    }
    assert!(p.posts.lock().unwrap().is_empty());
    assert_eq!(view(&host, &id).await["messages"].as_array().unwrap().len(), 1);

    let paired = host.clone().with_device(Some("downgraded"), true);
    let approved = paired.call(REVIEW, input).await.unwrap();
    let sent = paired.call(SEND, approved.clone()).await.unwrap();
    assert_eq!(paired.call(SEND, approved.clone()).await.unwrap()["id"], sent["id"]);
    assert_eq!(host.call(SEND, approved).await.unwrap_err().code, Code::Conflict);
    assert_eq!(p.posts.lock().unwrap().len(), 1);
    k.shutdown().await;
}
