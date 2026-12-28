use super::{EMAIL, MINUTE, SETUP, STATUS, VERIFY, config, json, paired, revision, testkit};
use crate::{ServerModule, account::codes::open_login_fixture};
use chausar_kernel::{Code, Ctx};
use serde_json::Value;
use std::sync::Arc;
use tokio::sync::Barrier;

async fn set_limit(c: &Ctx, limit: Value) {
    c.call("settings.set", json!({"key":"server.provisioning", "value":limit})).await.unwrap();
}

fn challenge(c: &Ctx, email: &str, proof: &str) -> Value {
    let (id, code) = open_login_fixture(c, email, proof).unwrap();
    json!({"email":email, "request_id":id, "code":code.expose()})
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn competing_new_accounts_share_the_last_slot_and_existing_identity_can_sign_in() {
    let k = testkit::kernel(vec![Box::new(ServerModule::default())]).await;
    let host = testkit::owner(&k);
    let phone = paired(&k, "phone");
    let tablet = paired(&k, "tablet");
    let mut setup = config();
    setup["expected_revision"] = revision(&host).await;
    host.call(SETUP, setup).await.unwrap();
    set_limit(&host, json!({"max_email_accounts":1})).await;

    let other = "second@example.test";
    let host_proof = challenge(&host, EMAIL, "first-proof");
    let phone_proof = challenge(&phone, other, "second-proof");
    let start = Arc::new(Barrier::new(2));
    let race = |device: &Ctx, input: &Value| {
        let device = device.clone();
        let input = input.clone();
        let start = start.clone();
        tokio::spawn(async move {
            start.wait().await;
            device.call(VERIFY, input).await
        })
    };
    let (a, b) = tokio::join!(race(&host, &host_proof), race(&phone, &phone_proof));
    let (email, signed_in, refused_device, retry, refused) = match (a.unwrap(), b.unwrap()) {
        (Ok(signed_in), Err(refused)) => (EMAIL, signed_in, &phone, phone_proof, refused),
        (Err(refused), Ok(signed_in)) => (other, signed_in, &host, host_proof, refused),
        _ => panic!("exactly one new address should have been admitted"),
    };
    assert_eq!(refused.code, Code::Denied);
    assert_eq!(refused.message, "This server has reached its email account limit.");
    assert!(refused_device.call(STATUS, json!({})).await.unwrap()["session"].is_null());

    set_limit(&host, json!({"max_email_accounts":0})).await;
    k.clock().advance(MINUTE);
    let reuse = challenge(&tablet, email, "duplicate-proof");
    let duplicate = tablet.call(VERIFY, reuse).await.unwrap();
    assert_eq!(duplicate["account_id"], signed_in["account_id"]);
    let count = || {
        k.db()
            .read(|db| Ok(db.query_row("SELECT count(*) FROM email_accounts", [], |r| r.get::<_, i64>(0))?))
            .unwrap()
    };
    assert_eq!(count(), 1);
    assert_eq!(refused_device.call(VERIFY, retry.clone()).await.unwrap_err().code, Code::Denied);

    set_limit(&host, Value::Null).await;
    let new = refused_device.call(VERIFY, retry).await.unwrap();
    assert_ne!(new["account_id"], signed_in["account_id"]);
    assert_eq!(count(), 2);
    k.shutdown().await;
}
