use chausar_kernel::{Code, Ctx, testkit};
use serde_json::{Value, json};
use std::sync::Arc;
use tokio::sync::Barrier;

const KEY: &str = "server.provisioning";

async fn configure(c: &Ctx, value: Value) {
    c.call("settings.set", json!({"key": KEY, "value": value})).await.unwrap();
}

fn place(w: &Value) -> (&Value, &Value, &Value) {
    (&w["currency"], &w["timezone"], &w["language"])
}

#[tokio::test]
async fn workspace_defaults_apply_only_to_missing_fields_in_new_workspaces() {
    let k = testkit::kernel(vec![]).await;
    let c = testkit::owner(&k);
    let builtin = (&json!("INR"), &json!("Asia/Kolkata"), &json!("en"));
    let before = c.call("workspaces.list", json!({})).await.unwrap();
    assert_eq!(place(&before[0]), builtin);
    assert_eq!(
        place(&c.call("workspaces.create", json!({"name":"Local", "kind":"business"})).await.unwrap()),
        builtin
    );

    configure(
        &c,
        json!({"workspace_defaults":{"currency":" usd ", "timezone":"Europe/Paris", "language":"hi"}}),
    )
    .await;
    let new = c.call("workspaces.create", json!({"name":"Studio", "kind":"personal"})).await.unwrap();
    assert_eq!(place(&new), (&json!("USD"), &json!("Europe/Paris"), &json!("hi")));
    assert_eq!(new["settings"], json!({}));
    let explicit = c
        .call(
            "workspaces.create",
            json!({"name":"Branch", "kind":"business", "currency":"eur", "language":"en"}),
        )
        .await
        .unwrap();
    assert_eq!(place(&explicit), (&json!("EUR"), &json!("Europe/Paris"), &json!("en")));
    let all = c.call("workspaces.list", json!({})).await.unwrap();
    assert!(all.as_array().unwrap().contains(&before[0]));

    configure(&c, Value::Null).await;
    let reset = c.call("workspaces.create", json!({"name":"Reset", "kind":"personal"})).await.unwrap();
    assert_eq!(place(&reset), builtin);
    k.shutdown().await;
}

#[tokio::test]
async fn only_the_host_owner_can_save_valid_provisioning_settings() {
    let k = testkit::kernel(vec![]).await;
    let c = testkit::owner(&k);
    let get = json!({"key":KEY});
    let saved = json!({"max_workspaces":2});
    configure(&c, saved.clone()).await;
    for invalid in [
        json!([1, 2, {}]),
        json!({"max_spaces":1}),
        json!({"max_workspaces":0}),
        json!({"max_email_accounts":-1}),
        json!({"max_email_accounts":1.5}),
        json!({"workspace_defaults":{"language":"fr"}}),
        json!({"workspace_defaults":{"currency":"$"}}),
        json!({"workspace_defaults":{"timezone":"Unknown"}}),
        json!({"workspace_defaults":{"approval":"auto"}}),
    ] {
        let set = json!({"key":KEY, "value":invalid});
        assert_eq!(c.call("settings.set", set).await.unwrap_err().code, Code::InvalidInput);
    }
    for other in [c.clone().with_paired(true), c.clone().with_remote_origin(true)] {
        assert_eq!(other.call("settings.get", get.clone()).await.unwrap_err().code, Code::Denied);
        let set = json!({"key":KEY, "value":null});
        assert_eq!(other.call("settings.set", set).await.unwrap_err().code, Code::Denied);
    }
    assert_eq!(c.call("settings.get", get).await.unwrap(), saved);
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn concurrent_creates_share_the_last_workspace_slot_and_archiving_keeps_it() {
    let k = testkit::kernel(vec![]).await;
    let c = testkit::owner(&k);
    configure(&c, json!({"max_workspaces":2})).await;
    let start = Arc::new(Barrier::new(2));
    let create = |name: &'static str| {
        let c = c.clone();
        let start = start.clone();
        tokio::spawn(async move {
            start.wait().await;
            c.call("workspaces.create", json!({"name":name, "kind":"business"})).await
        })
    };
    let (a, b) = tokio::join!(create("East"), create("West"));
    let (created, refused) = match (a.unwrap(), b.unwrap()) {
        (Ok(created), Err(refused)) | (Err(refused), Ok(created)) => (created, refused),
        _ => panic!("exactly one workspace should have been created"),
    };
    assert_eq!(refused.code, Code::Conflict);
    c.call("workspaces.archive", json!({"id":created["id"]})).await.unwrap();
    let over = c.call("workspaces.create", json!({"name":"Overflow", "kind":"personal"})).await;
    assert_eq!(over.unwrap_err().code, Code::Conflict);
    c.call("workspaces.restore", json!({"id":created["id"]})).await.unwrap();
    let all = c.call("workspaces.list", json!({})).await.unwrap();
    assert_eq!(all.as_array().unwrap().len(), 2);
    k.shutdown().await;
}
