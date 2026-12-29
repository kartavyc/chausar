//! Real temporary project and a single disposable loopback viewer. No model or internet.
use chausar_kernel::{Actor, Autonomy, Clock, Ctx, DAY, Home, Kernel, Reach, Role, testkit};
use chausar_providers::testkit::Scripted;
use chausar_server::Routes;
use serde_json::{Value, json};
use std::net::SocketAddr;

const REVIEW: &str = "app_studio.publish_preview";
const SHARE: &str = "app_studio.publish";
const CLOSE: &str = "app_studio.unpublish";
const LINKS: &str = "app_studio.links";

async fn open(home: Home) -> Kernel {
    let k = testkit::open(
        home,
        Clock::manual(testkit::START),
        vec![
            Box::new(chausar_providers::testkit::module(Scripted::new([]))),
            Box::new(chausar_files::FilesModule::default()),
            Box::new(chausar_agents::Agents),
            Box::new(chausar_server::ServerModule::default()),
        ],
    );
    k.start().await.unwrap();
    k
}

fn blueprint(title: &str) -> Value {
    json!({"schemaVersion":1,"title":title,"initialState":{"boxes":2,"private":"not public","input":"never sent",
        "filter":"open","items":[{"label":"Tea","done":false,"id":"original_id"},{"label":"Coffee","done":true}]},
        "blocks":[{"id":"secret_id","type":"counter","stateKey":"boxes","label":"Boxes","min":0,"max":6},
        {"id":"input","type":"text_input","label":"Add","stateKey":"input","addToListKey":"items"},
        {"id":"choice","type":"choice","label":"Filter","stateKey":"filter","options":[{"value":"open","label":"Open"},{"value":"all","label":"All"}]},
        {"id":"pack","type":"checklist","stateKey":"items","filterKey":"filter","label":"Orders"},
        {"id":"summary","type":"note","text":"Count {{boxes}}"}],
        "checks":[{"name":"private check","steps":[],"assertions":[]}]})
}

async fn write(c: &Ctx, name: &str, doc: Value) -> Value {
    let f = c
        .call("files.write", json!({"path":format!("App Studio/orders/{name}.json"),"text":doc.to_string()}))
        .await
        .unwrap();
    json!({"id":f["id"],"version":f["version"]})
}

async fn seed(c: &Ctx) -> (Value, String) {
    let chat = c
        .call(
            "conversations.create",
            json!({"kind":"direct","title":"Orders","about":{"type":"app_studio","id":"orders"}}),
        )
        .await
        .unwrap();
    let metadata = write(
        c,
        "project",
        json!({"schemaVersion":1,"slug":"orders","runtime":"declarative","conversationId":chat["id"]}),
    )
    .await;
    let app = write(c, "app", blueprint("Orders")).await;
    (json!({"slug":"orders","app":app,"metadata":metadata}), chat["agent_ids"][0].as_str().unwrap().into())
}

async fn reviewed(c: &Ctx, source: &Value) -> Value {
    let preview = c.call(REVIEW, source.clone()).await.unwrap();
    let body = preview["page"].to_string();
    assert!(body.contains("Tea"));
    for field in [
        "Coffee",
        "never sent",
        "original_id",
        "secret_id",
        "private",
        "not public",
        "conversationId",
        "{{boxes}}",
    ] {
        assert!(!body.contains(field), "{field}");
    }
    json!({"source":source,"content":preview["content"]})
}

async fn revoke(c: &Ctx) -> Value {
    let links = c.call(LINKS, json!({})).await.unwrap();
    assert_eq!(links.as_array().unwrap().len(), 1);
    let link = &links[0];
    assert!(link.get("passcode").is_none() && link.get("token").is_none());
    json!({"app_id":link["app_id"],"generation":link["generation"]})
}

async fn denied(c: Ctx, share: &Value, close: &Value) {
    for (op, input) in [
        (LINKS, json!({})),
        (REVIEW, share["source"].clone()),
        (SHARE, share.clone()),
        (CLOSE, close.clone()),
    ] {
        assert!(c.call(op, input).await.is_err(), "{op}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn host_only_and_closed_to_untrusted_fields() {
    let k = open(testkit::temp_home()).await;
    let c = testkit::owner(&k);
    let (mut source, agent) = seed(&c).await;
    let share = reviewed(&c, &source).await;
    c.call(SHARE, share).await.unwrap();
    let share = reviewed(&c, &source).await;
    let close = revoke(&c).await;
    for role in [Role::Viewer, Role::Member, Role::Owner] {
        denied(c.clone().with_actor(Actor::Person { device_id: "paired".into(), role }), &share, &close)
            .await;
    }
    denied(c.clone().with_remote_origin(true), &share, &close).await;
    denied(c.clone().with_local_script(), &share, &close).await;
    for level in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        c.call("agents.update", json!({"id":agent,"autonomy":level})).await.unwrap();
        denied(testkit::agent(&k, &agent), &share, &close).await;
        denied(
            c.clone().with_actor(Actor::Workflow {
                workflow_id: "w".into(),
                run_id: "r".into(),
                step: None,
                reach: Some(Reach {
                    autonomy: level,
                    agents: vec![agent.clone()],
                    tools: None,
                    author: None,
                }),
            }),
            &share,
            &close,
        )
        .await;
    }
    assert_eq!(revoke(&c).await, close);
    for (field, value) in [
        ("text", "{{private}}"),
        ("text", "<script>"),
        ("text", "https://example.invalid"),
        ("text", "api_key"),
        ("type", "script"),
    ] {
        let mut app = blueprint("Unsafe");
        app["blocks"][4][field] = json!(value);
        source["app"] = write(&c, "app", app).await;
        assert!(c.call(REVIEW, source.clone()).await.is_err());
    }
    c.call(CLOSE, close).await.unwrap();
    assert_eq!(c.call(LINKS, json!({})).await.unwrap(), json!([]));
}

#[tokio::test(flavor = "multi_thread")]
async fn pinned_link_survives_restart_update_revert_and_revocation() {
    let home = testkit::temp_home();
    let k = open(home.clone()).await;
    let c = testkit::owner(&k);
    let (mut source, _) = seed(&c).await;
    let share = reviewed(&c, &source).await;
    let link = c.call(SHARE, share.clone()).await.unwrap();
    assert!(c.call(SHARE, share.clone()).await.is_err());
    let old = revoke(&c).await;
    c.read(|db| {
        for query in [
            "SELECT request||ifnull(response,'') FROM receipts",
            "SELECT data FROM events WHERE topic='app_studio'",
            "SELECT token_hash||code_hash FROM app_studio_links",
        ] {
            let mut q = db.prepare(query)?;
            for row in q.query_map([], |r| r.get::<_, String>(0))? {
                let text = row?;
                assert!(!text.contains(link["passcode"].as_str().unwrap()));
                assert!(!text.contains(link["path"].as_str().unwrap().trim_start_matches("/app-view/")));
                assert!(!text.contains("never sent"));
            }
        }
        Ok(())
    })
    .unwrap();
    k.shutdown().await;
    drop(c);
    drop(k);
    let k = open(home).await;
    let c = testkit::owner(&k);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}{}", listener.local_addr().unwrap(), link["path"].as_str().unwrap());
    let router = chausar_agents::AppViewer.routes(&k);
    let task = tokio::spawn(async move {
        axum::serve(listener, router.into_make_service_with_connect_info::<SocketAddr>()).await.unwrap()
    });
    let http = reqwest::Client::builder().no_proxy().build().unwrap();
    let read = || http.post(&url).form(&json!({"passcode":link["passcode"]})).send();
    let locked = http.get(&url).send().await.unwrap().text().await.unwrap();
    assert!(!locked.contains("Tea") && !locked.contains("Orders"));
    assert_eq!(http.post(&url).form(&json!({"passcode":"wrong"})).send().await.unwrap().status(), 403);
    let opened = read().await.unwrap();
    assert_eq!(opened.status(), 200);
    let policy = opened.headers()["content-security-policy"].to_str().unwrap();
    for word in ["sandbox allow-scripts", "connect-src 'none'", "script-src 'sha256-", "form-action 'none'"] {
        assert!(policy.contains(word));
    }
    assert!(!policy.contains("allow-same-origin"));
    assert_eq!(opened.headers()["cache-control"], "no-store");
    let html = opened.text().await.unwrap();
    assert!(html.contains("Tea") && !html.contains("Coffee") && !html.contains("never sent"));
    let pending = reviewed(&c, &source).await;
    source["app"] = write(&c, "app", blueprint("Winter")).await;
    assert!(c.call(SHARE, pending).await.is_err());
    assert!(!read().await.unwrap().text().await.unwrap().contains("Winter"));
    let replace = reviewed(&c, &source).await;
    let store = chausar_files::Store::new(k.clone());
    let mark = |draft| {
        store.mark(c.workspace().unwrap(), source["app"]["id"].as_str().unwrap(), draft, &[], None).unwrap()
    };
    mark(true);
    assert_eq!(read().await.unwrap().status(), 404);
    assert!(c.call(SHARE, replace.clone()).await.is_err());
    mark(false);
    let done = c.call(SHARE, replace).await.unwrap();
    assert!(done["path"].is_null() && done["passcode"].is_null());
    assert_eq!(done["expires_at"], link["expires_at"]);
    assert!(read().await.unwrap().text().await.unwrap().contains("Winter"));
    assert!(c.call(CLOSE, old).await.is_err());
    let mut restore = source.clone();
    restore["change"] = json!({"kind":"restore","version":1});
    let file = c.call("app_studio.change", restore).await.unwrap();
    source["app"]["version"] = file["version"].clone();
    assert!(read().await.unwrap().text().await.unwrap().contains("Winter"));
    c.call(SHARE, reviewed(&c, &source).await).await.unwrap();
    assert!(!read().await.unwrap().text().await.unwrap().contains("Winter"));
    let pending = reviewed(&c, &source).await;
    c.call(CLOSE, revoke(&c).await).await.unwrap();
    assert_eq!(read().await.unwrap().status(), 404);
    assert!(c.call(SHARE, pending).await.is_err());
    let fresh = c.call(SHARE, reviewed(&c, &source).await).await.unwrap();
    assert_ne!(fresh["path"], link["path"]);
    assert_eq!(read().await.unwrap().status(), 404);
    let new_url = format!("{}{}", url.split("/app-view/").next().unwrap(), fresh["path"].as_str().unwrap());
    let reopen = || http.post(&new_url).form(&json!({"passcode":fresh["passcode"]})).send();
    assert_eq!(reopen().await.unwrap().status(), 200);
    k.clock().advance(7 * DAY);
    assert_eq!(reopen().await.unwrap().status(), 404);
    assert_eq!(c.call(LINKS, json!({})).await.unwrap(), json!([]));
    task.abort();
}

#[tokio::test]
async fn updates_require_each_new_control_since_the_shared_snapshot_and_the_same_owner_session() {
    let k = open(testkit::temp_home()).await;
    let c = testkit::owner(&k);
    let (mut source, _) = seed(&c).await;
    let initial = reviewed(&c, &source).await;
    let link = c.call(SHARE, initial).await.unwrap();
    let first = revoke(&c).await;
    let mut doc = blueprint("More options");
    doc["blocks"][0]["max"] = json!(12);
    doc["initialState"]["urgent"] = json!(false);
    doc["blocks"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id":"local_toggle","type":"toggle","label":"Urgent","stateKey":"urgent"}));
    write(&c, "app", doc.clone()).await;
    doc["title"] = json!("Third draft");
    source["app"] = write(&c, "app", doc.clone()).await;
    let preview = c.call(REVIEW, source.clone()).await.unwrap();
    assert_eq!(preview["previous_version"], 1);
    assert_eq!(preview["generation"], first["generation"]);
    assert_eq!(preview["added_controls"], json!(["b0", "b5"]));
    assert!(!preview.to_string().contains("local_toggle"));
    let mut share = json!({"source":source,"content":preview["content"]});
    assert!(c.call(SHARE, share.clone()).await.is_err());
    for wrong in [json!(["b0"]), json!(["b5", "b5"]), json!(["b0", "b5", "b1"])] {
        share["approved_controls"] = wrong;
        assert!(c.call(SHARE, share.clone()).await.is_err());
    }
    share["approved_controls"] = preview["added_controls"].clone();
    k.db()
        .write(|tx| chausar_kernel::base::set_setting(tx, "account:desktop_revision", &json!("new-session")))
        .unwrap();
    assert!(c.call(SHARE, share.clone()).await.is_err());
    assert!(c.call(CLOSE, first).await.is_err());
    let first = revoke(&c).await;
    share["content"] = c.call(REVIEW, source.clone()).await.unwrap()["content"].clone();
    doc["blocks"][5]["label"] = json!("New label");
    source["app"] = write(&c, "app", doc).await;
    assert!(c.call(SHARE, share.clone()).await.is_err());
    assert_eq!(first, revoke(&c).await);
    share["source"] = source.clone();
    share["content"] = c.call(REVIEW, source.clone()).await.unwrap()["content"].clone();
    assert_eq!(c.call(SHARE, share).await.unwrap()["expires_at"], link["expires_at"]);
    assert_eq!(c.call(REVIEW, source).await.unwrap()["added_controls"], json!([]));
    assert!(c.call(CLOSE, first).await.is_err());
    c.call(CLOSE, revoke(&c).await).await.unwrap();
}
