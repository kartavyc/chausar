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

async fn launcher_access(c: &Ctx, targets: &[&Value]) -> chausar_kernel::Result<Value> {
    c.call("dashboards.desktop_launcher_access", json!({"targets": targets})).await
}

fn host_login(k: &Kernel, account: &str, revision: &str) {
    k.db()
        .write(|tx| {
            tx.execute(
                "INSERT OR IGNORE INTO email_accounts(id,email,created_at) VALUES(?,?,?)",
                (account, format!("{account}@example.test"), tx.now),
            )?;
            tx.execute(
                "INSERT OR REPLACE INTO account_sessions(device,account_id,started_at,expires_at) VALUES('host',?,?,?)",
                (account, tx.now, tx.now + 60_000),
            )?;
            base::set_setting(tx, "account:desktop_revision", &json!(revision))
        })
        .unwrap();
}

#[tokio::test]
async fn launcher_management_keeps_ownership_when_the_page_or_dashboard_disappears() {
    let (k, c, mut missing) = start().await;
    host_login(&k, "first-owner", "first-login");
    grant(&c, &mut missing).await;
    let (account, page_scope) = missing["scope"].as_str().unwrap().split_once(':').unwrap();
    let mut legacy = missing.clone();
    legacy["scope"] = json!(page_scope);
    let access = launcher_access(&c, &[&missing, &legacy]).await.unwrap();
    assert_eq!(access["account"], account);
    assert_eq!(access["current"], json!([true, true]));
    assert!(launcher_access(&agent(&k, "agent"), &[&missing]).await.is_err());
    assert!(launcher_access(&c.clone().with_paired(true), &[&missing]).await.is_err());
    assert!(launcher_access(&c.clone().with_remote_origin(true), &[&missing]).await.is_err());

    host_login(&k, "first-owner", "second-login");
    assert_eq!(
        launcher_access(&c, &[&missing, &legacy]).await.unwrap(),
        json!({"account": account, "current": [false, false]})
    );
    assert_eq!(view(&c, &missing, true).await.unwrap_err().code, Code::NotFound);
    let account = account.to_owned();
    missing.as_object_mut().unwrap().remove("scope");
    grant(&c, &mut missing).await;

    let board = c.call("dashboards.get", json!({"id": missing["id"]})).await.unwrap();
    let board = c.call("dashboards.save", json!({
        "id": board["id"], "version": board["version"], "title": board["title"], "pages": [board["pages"][1]]
    })).await.unwrap();
    let mut archived = json!({"id": board["id"], "page": "second", "version": board["version"]});
    grant(&c, &mut archived).await;
    assert_eq!(launcher_access(&c, &[&missing, &archived]).await.unwrap()["current"], json!([false, true]));
    assert_eq!(view(&c, &missing, true).await.unwrap_err().code, Code::NotFound);

    c.call("dashboards.archive", json!({"id": board["id"]})).await.unwrap();
    let access = launcher_access(&c, &[&missing, &archived]).await.unwrap();
    assert_eq!(access, json!({"account": account, "current": [false, false]}));
    assert_eq!(view(&c, &archived, true).await.unwrap_err().code, Code::NotFound);

    c.call("account.sign_out", json!({})).await.unwrap();
    assert_ne!(launcher_access(&c, &[&missing, &archived]).await.unwrap()["account"], account);
    host_login(&k, "different-owner", "third-login");
    let access = launcher_access(&c, &[&missing, &archived]).await.unwrap();
    assert_ne!(access["account"], account);
    assert_eq!(access["current"], json!([false, false]));
}

#[tokio::test]
async fn an_archived_workspace_still_reports_the_installing_account_for_revocation() {
    let (k, c, mut target) = start().await;
    host_login(&k, "first-owner", "first-login");
    grant(&c, &mut target).await;
    let account = launcher_access(&c, &[&target]).await.unwrap()["account"].clone();
    let workspace = c.workspace().unwrap();
    c.call("workspaces.archive", json!({"id": workspace})).await.unwrap();

    let archived = k.ctx(chausar_kernel::Actor::Owner, Some(workspace));
    assert_eq!(
        launcher_access(&archived, &[&target]).await.unwrap(),
        json!({"account": account, "current": [false]})
    );
    assert_eq!(view(&archived, &target, true).await.unwrap_err().code, Code::NotFound);

    host_login(&k, "first-owner", "later-login");
    assert_eq!(
        launcher_access(&archived, &[&target]).await.unwrap(),
        json!({"account": account, "current": [false]})
    );
    host_login(&k, "different-owner", "third-login");
    assert_ne!(launcher_access(&archived, &[&target]).await.unwrap()["account"], account);
    archived.call("workspaces.restore", json!({"id": workspace})).await.unwrap();
    let board = archived.call("dashboards.get", json!({"id": target["id"]})).await.unwrap();
    assert_eq!(board["pages"][0]["id"], target["page"]);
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
