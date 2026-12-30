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
            if i["prompt"] == "Ask the author" || i["prompt"] == "Leave before writing" {
                assert_eq!(i["conversation_id"], "cnv_paper");
                assert_eq!(i["agent_id"], "agt_ira");
                assert!(i.get("about").is_none());
                assert_eq!(i["background"] == true, c.desktop_question().is_some());
            } else {
                assert_eq!(i["background"], true);
                assert!(i.get("conversation_id").is_none());
            }
            if i["prompt"] == "Leave before writing" {
                c.k.db().write(|tx| {
                    tx.execute("DELETE FROM conversation_agents", [])?;
                    Ok(())
                })?;
            }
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

// The real agent and its transcript are exercised by dashboard-question.spec.ts.
// Here a minimal chat fixture lets a real grant change between review and write.
async fn authored(group: bool) -> (Kernel, Ctx, Value) {
    let (k, c, target) = start().await;
    let ws = c.workspace().unwrap();
    let kind = if group { "group" } else { "direct" };
    let room = if group { "cnv_room" } else { "cnv_paper" };
    k.db().write(|tx| {
        tx.execute_batch(
            "CREATE TABLE agents(id,name,workspace_id,state,hidden,lead);
             CREATE TABLE conversations(id,title,workspace_id,kind,state,origin,channel_id,
                 channel_revision DEFAULT '',parent_id,about,routine_run_id);
             CREATE TABLE conversation_agents(conversation_id,agent_id);
             CREATE TABLE runs(id,agent_id,workspace_id,conversation_id,state,people,actor);"
        )?;
        tx.execute("INSERT INTO agents VALUES('agt_ira','Ira',?,'active',0,0)", [ws])?;
        tx.execute(
            "INSERT INTO conversations(id,title,workspace_id,kind,state,origin,channel_id)
             VALUES('cnv_paper','Paper',?1,?2,'open','owner',?3),
                   ('cnv_room','Room',?1,'group','open','owner',NULL)",
            rusqlite::params![ws, kind, group.then_some(room)],
        )?;
        tx.execute("INSERT INTO conversation_agents VALUES(?,'agt_ira')", [room])?;
        tx.execute(
            "INSERT INTO runs VALUES('run_made','agt_ira',?,'cnv_paper','done','[]',json_object('kind','owner'))",
            [ws],
        )?;
        tx.emit(chausar_kernel::NewEvent::new(
            ws, "runs", "created", "run_made",
            json!({"conversation_id":"cnv_paper","agent_id":"agt_ira"}),
        ))?;
        let id = target["id"].as_str().unwrap();
        tx.execute("UPDATE dashboard_versions SET actor='agent:agt_ira' WHERE dashboard_id=?", [id])?;
        tx.execute(
            "INSERT INTO dashboard_page_origins VALUES(?,?,'first',1,'agt_ira','run_made')",
            [id,ws],
        )?;
        tx.execute(
            "INSERT INTO devices(id,name,role,token_hash,created_at,workspaces)
             VALUES('member','Sample','member','test',?,?)",
            (tx.now,json!([ws]).to_string()),
        )?;
        Ok(())
    }).unwrap();
    (k, c, target)
}

#[tokio::test]
async fn review_belongs_to_the_reader_and_exact_source_and_version() {
    for group in [false, true] {
        let (k, c, target) = authored(group).await;
        assert!(agent(&k, "agt_ira").call("dashboards.page_question", target.clone()).await.is_err());
        assert!(
            c.clone()
                .with_remote_origin(true)
                .call("dashboards.page_question", target.clone())
                .await
                .is_err()
        );
        let review = c.call("dashboards.page_question", target.clone()).await.unwrap();
        assert_eq!(review["group"], group);
        assert_eq!(review["conversation_id"], "cnv_paper");
        let input =
            json!({"target":target,"binding":review["binding"],"question":"Ask the author","key":"one"});
        let member = k
            .ctx(
                chausar_kernel::Actor::Person {
                    device_id: "member".into(),
                    role: chausar_kernel::Role::Member,
                },
                Some(c.workspace().unwrap()),
            )
            .with_device(Some("member"), true);
        assert!(member.call("dashboards.page_ask", input.clone()).await.is_err());
        let theirs = member.call("dashboards.page_question", target.clone()).await;
        if group {
            let mut own = input.clone();
            own["binding"] = theirs.unwrap()["binding"].clone();
            member.call("dashboards.page_ask", own.clone()).await.unwrap();
            k.db()
                .write(|tx| Ok(tx.execute("UPDATE devices SET revoked_at=? WHERE id='member'", [tx.now])?))
                .unwrap();
            assert!(member.call("dashboards.page_ask", own).await.is_err());
        } else {
            assert!(theirs.is_err());
        }
        let mut forged = input.clone();
        forged["agent_id"] = json!("agt_other");
        assert!(c.call("dashboards.page_ask", forged).await.is_err());
        c.call("dashboards.page_ask", input.clone()).await.unwrap();
        host_login(&k, "next", "changed");
        assert!(c.call("dashboards.page_ask", input.clone()).await.is_err());
        let now = c.call("dashboards.page_question", target.clone()).await.unwrap();
        let mut fresh = input;
        fresh["binding"] = now["binding"].clone();
        let board = c.call("dashboards.get", json!({"id":target["id"]})).await.unwrap();
        c.call(
            "dashboards.save",
            json!({"id":target["id"],"version":1,"pages":board["pages"],"title":"New"}),
        )
        .await
        .unwrap();
        assert_eq!(c.call("dashboards.page_ask", fresh).await.unwrap_err().code, Code::Conflict);
    }
}

#[tokio::test]
async fn launchers_bind_the_author_and_room_and_reject_missing_origins() {
    let (k, c, mut target) = authored(true).await;
    grant(&c, &mut target).await;
    install_question_grant(&c, &target);
    let ask = json!({"target":target,"question":"Ask the author","key":"pageapp_00000000000000000000000000000001:00000000000000000000000000000003"});
    c.call("dashboards.desktop_ask", ask.clone()).await.unwrap();
    let mut race = ask.clone();
    race["question"] = json!("Leave before writing");
    assert_eq!(c.call("dashboards.desktop_ask", race).await.unwrap_err().code, Code::NotFound);
    assert_eq!(
        k.db().read(|db| base::setting(db, "desktop_test_question")).unwrap(),
        Some(json!("Ask the author"))
    );
    assert_eq!(c.call("dashboards.desktop_ask", ask.clone()).await.unwrap_err().code, Code::NotFound);
    k.db().write(|tx| Ok(tx.execute("DELETE FROM dashboard_page_origins", [])?)).unwrap();
    target.as_object_mut().unwrap().remove("scope");
    assert!(c.call("dashboards.page_question", target.clone()).await.is_err());
    grant(&c, &mut target).await;
    install_question_grant(&c, &target);
    let mut after = ask;
    after["target"] = target;
    assert_eq!(c.call("dashboards.desktop_ask", after).await.unwrap_err().code, Code::NotFound);
}

#[tokio::test]
async fn identical_copies_have_separate_abilities_and_revoking_one_preserves_the_page() {
    let (k, c, mut target) = start().await;
    host_login(&k, "first-owner", "first-session");
    grant(&c, &mut target).await;
    let folder = k.home().dir("desktop-pages").unwrap();
    let ask = "pageapp_00000000000000000000000000000001";
    let notify = "pageapp_00000000000000000000000000000002";
    let view_only = "pageapp_00000000000000000000000000000003";
    let path = |id: &str| folder.join(format!("{id}.json"));
    let save = |id: &str, approved: Value| {
        std::fs::write(
            path(id),
            json!({
                "id":id,"workspace":c.workspace().unwrap(),"scope":target["scope"],"approved":approved,
                "target":{"id":target["id"],"page":"first","version":target["version"]}
            })
            .to_string(),
        )
        .unwrap();
    };
    save(ask, json!(["ask"]));
    save(notify, json!(["notify"]));
    save(view_only, json!([]));
    let op = "dashboards.desktop_launcher_access";
    let input = json!({"targets":[],"launchers":[ask,notify,view_only,"../missing"]});
    let permissions = || c.call(op, input.clone());
    let before = permissions().await.unwrap();
    assert_eq!(
        before["permissions"],
        json!([
            {"launcher":ask,"version":1,"current":true,"ask":true,"notify":false},
            {"launcher":notify,"version":1,"current":true,"ask":false,"notify":true},
            {"launcher":view_only,"version":1,"current":true,"ask":false,"notify":false}
        ])
    );
    for caller in [
        c.clone().with_local_script(),
        c.clone().with_paired(true),
        c.clone().with_remote_origin(true),
        agent(&k, "test"),
    ] {
        assert!(caller.call(op, input.clone()).await.is_err());
    }
    let question = |id: &str| {
        c.call("dashboards.desktop_ask",json!({"target":target,"question":"Collect boxes","key":format!("{id}:00000000000000000000000000000001")}))
    };
    assert!(question(notify).await.is_err());
    assert!(question(view_only).await.is_err());
    question(ask).await.unwrap();
    // The native registry removes the copy. Neither a cached target nor another grant can revive it.
    std::fs::remove_file(path(ask)).unwrap();
    assert!(question(ask).await.is_err());
    assert_eq!(permissions().await.unwrap()["permissions"].as_array().unwrap().len(), 2);
    assert_eq!(view(&c, &target, true).await.unwrap()["title"], "First page");
    host_login(&k, "first-owner", "second-session");
    assert_eq!(permissions().await.unwrap()["permissions"][0]["current"], false);
    host_login(&k, "second-owner", "third-session");
    assert!(permissions().await.unwrap().get("permissions").is_none());
}

#[path = "desktop_page/upgrade.rs"]
mod upgrade;
