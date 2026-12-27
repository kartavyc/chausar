use chausar_dashboards::Dashboards;
use chausar_kernel::{
    Code, Ctx, Kernel, Module, Op, Setup, base,
    testkit::{self, agent, owner},
};
use chausar_server::ServerModule;
use serde_json::{Value, json};

struct Questions;

#[async_trait::async_trait]
impl Module for Questions {
    fn name(&self) -> &'static str {
        "desktop_page_questions"
    }

    fn register(&self, s: &mut Setup) {
        s.ops.add(Op::write("agents.ask", "Fixture question"), |c: Ctx, i: Value| async move {
            assert_eq!(i["tools"], json!([]));
            assert_eq!(i["context"], json!({"page": "First page"}));
            assert_eq!(i["background"], true);
            if i["prompt"] == "change the scope before writing" {
                // This is a write from another caller while the outer operation is in flight.
                c.k.db().write(|tx| base::set_setting(tx, "account:desktop_revision", &json!("changed")))?;
            }
            c.write(|tx| base::set_setting(tx, "desktop_test_question", &i["prompt"]))?;
            Ok(json!({"run_id": "fixture", "text": ""}))
        });
    }
}

async fn start() -> (Kernel, Ctx, Value) {
    let k = testkit::kernel(vec![Box::new(Dashboards), Box::<ServerModule>::default(), Box::new(Questions)])
        .await;
    let c = owner(&k);
    let board = c.call("dashboards.save", json!({
        "title": "Example board",
        "pages": [
            {"id":"first","title":"First page","widgets":[{"kind":"text","title":"A note","options":{"text":"A safe <script> sample"}}]},
            {"id":"second","title":"Second page","widgets":[{"kind":"text","title":"Sibling","options":{"text":"Sibling page data"}}]}
        ]
    })).await.unwrap();
    let target = json!({"id": board["id"], "page": "first", "version": board["version"]});
    (k, c, target)
}

async fn view(c: &Ctx, target: &Value, render: bool) -> chausar_kernel::Result<Value> {
    c.call("dashboards.desktop_page", json!({"target": target, "render": render})).await
}

async fn grant(c: &Ctx, target: &mut Value) {
    let preview = view(c, target, false).await.unwrap();
    assert!(preview["html"].is_null());
    assert_ne!(preview["launcher"], view(c, target, false).await.unwrap()["launcher"]);
    target["scope"] = preview["scope"].clone();
}

#[tokio::test]
async fn shows_only_one_exact_page_and_refuses_ambient_or_stale_access() {
    let (k, c, mut target) = start().await;
    assert_eq!(view(&c, &target, true).await.unwrap_err().code, Code::NotFound);
    assert!(view(&agent(&k, "agent"), &target, false).await.is_err());
    assert!(view(&c.clone().with_paired(true), &target, false).await.is_err());
    assert!(view(&c.clone().with_remote_origin(true), &target, false).await.is_err());

    grant(&c, &mut target).await;
    let shown = view(&c, &target, true).await.unwrap();
    let html = shown["html"].as_str().unwrap();
    assert!(html.contains("A safe &lt;script&gt; sample"));
    assert!(html.contains("default-src 'none'"));
    assert!(!html.contains("Sibling page data"));
    assert!(shown["launcher"].is_null());

    let (_, page_scope) = target["scope"].as_str().unwrap().split_once(':').unwrap();
    let mut legacy = target.clone();
    legacy["scope"] = json!(page_scope);
    assert_eq!(view(&c, &legacy, true).await.unwrap()["scope"], legacy["scope"]);
    let mut different_account = target.clone();
    different_account["scope"] = json!(format!("different-account:{page_scope}"));
    assert_eq!(view(&c, &different_account, true).await.unwrap_err().code, Code::NotFound);

    let mut sibling = target.clone();
    sibling["page"] = json!("second");
    assert_eq!(view(&c, &sibling, true).await.unwrap_err().code, Code::NotFound);

    let board = c.call("dashboards.get", json!({"id": target["id"]})).await.unwrap();
    c.call("dashboards.save", json!({
        "id": target["id"], "version": target["version"], "title": "Changed board", "pages": board["pages"]
    })).await.unwrap();
    assert_eq!(view(&c, &target, true).await.unwrap_err().code, Code::NotFound);

    target["version"] = json!(2);
    target.as_object_mut().unwrap().remove("scope");
    grant(&c, &mut target).await;
    c.call("dashboards.archive", json!({"id": target["id"]})).await.unwrap();
    assert_eq!(view(&c, &target, true).await.unwrap_err().code, Code::NotFound);
}

fn install_question_grant(c: &Ctx, target: &Value) {
    let root = c.k.home().dir("desktop-pages").unwrap();
    let id = "pageapp_00000000000000000000000000000001";
    std::fs::write(
        root.join(format!("{id}.json")),
        json!({
            "id": id, "workspace": c.workspace().unwrap(), "target": {
                "id": target["id"], "page": target["page"], "version": target["version"]
            }, "scope": target["scope"], "approved": ["ask"]
        })
        .to_string(),
    )
    .unwrap();
}

#[tokio::test]
async fn checks_the_account_scope_inside_the_question_write() {
    let (k, c, mut target) = start().await;
    grant(&c, &mut target).await;
    install_question_grant(&c, &target);
    assert_eq!(
        c.call(
            "dashboards.desktop_ask",
            json!({"target": target, "question": "change the scope before writing", "key": "pageapp_00000000000000000000000000000001:00000000000000000000000000000001"})
        )
        .await
        .unwrap_err()
        .code,
        Code::NotFound,
    );
    assert!(k.db().read(|db| base::setting(db, "desktop_test_question")).unwrap().is_none());
    assert_eq!(view(&c, &target, true).await.unwrap_err().code, Code::NotFound);

    target.as_object_mut().unwrap().remove("scope");
    grant(&c, &mut target).await;
    install_question_grant(&c, &target);
    let answer = c
        .call(
            "dashboards.desktop_ask",
            json!({"target": target, "question": "Fresh question", "key": "pageapp_00000000000000000000000000000001:00000000000000000000000000000002"}),
        )
        .await
        .unwrap();
    assert_eq!(answer["run_id"], "fixture");
}
