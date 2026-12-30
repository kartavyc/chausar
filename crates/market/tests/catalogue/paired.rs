use super::common::*;
use axum::{
    Router,
    http::{HeaderMap, StatusCode},
    routing::get,
};
use chausar_kernel::{Clock, Ctx, testkit};
use serde_json::json;
use std::sync::{Arc, Mutex};

async fn restart(d: &Desk) -> Ctx {
    let home = testkit::power_cut(&d.k).home(&d.k).await;
    let k = testkit::open(home, Clock::manual(testkit::START + 60_000), chausar_engine::modules());
    testkit::owner(&k)
}

fn catalog(extra: &str) -> String {
    let mut app = shipped("mcp", "notion");
    let mut skill = shipped("skills", "evidence-brief");
    for files in [&mut app, &mut skill] {
        edit(files, "package.yaml", |m| m["publisher"] = json!({"id":"cedar","name":"Cedar"}));
    }
    skill.get_mut("SKILL.md").unwrap().push_str(extra);
    json!({"format":"chausar.catalog/1","packages":[{"files":app},{"files":skill}]}).to_string()
}

#[tokio::test]
async fn refresh_revalidates_the_saved_apps_after_restart_and_keeps_the_last_good_copy() {
    let d = Desk::new().await;
    let mut incomplete: serde_json::Value = serde_json::from_str(&catalog("")).unwrap();
    incomplete["packages"].as_array_mut().unwrap().pop();
    let mut malformed: serde_json::Value = serde_json::from_str(&catalog("")).unwrap();
    malformed["packages"][1]["files"]["SKILL.md"] = json!("---\nname: incomplete\n---\n");
    let replies = Arc::new(Mutex::new(vec![
        (200, None, "\"one\"", catalog("")),
        (304, Some("\"one\""), "\"one\"", String::new()),
        (200, Some("\"one\""), "\"bad\"", incomplete.to_string()),
        (200, Some("\"one\""), "\"bad\"", malformed.to_string()),
        (304, Some("\"one\""), "\"wrong\"", String::new()),
        (304, Some("\"one\""), "invalid", String::new()),
        (503, Some("\"one\""), "\"bad\"", String::new()),
        (200, Some("\"one\""), "\"bad\"", r#"{"format":"chausar.catalog/1"}"#.into()),
        (200, Some("\"one\""), "\"bad\"", r#"{"format":"chausar.catalog/1","packages":[{}]}"#.into()),
        (200, Some("\"one\""), "W/\"two\"", catalog("\nCheck the date too.")),
        (304, Some("W/\"two\""), "W/\"two\"", String::new()),
        (200, None, "\"restored\"", catalog("\nCheck the date too.")),
    ]));
    let queue = replies.clone();
    let route = get(move |headers: HeaderMap| {
        let (status, prior, tag, body) = queue.lock().unwrap().remove(0);
        assert_eq!(headers.get("if-none-match").map(|v| v.to_str().unwrap()), prior);
        async move { (StatusCode::from_u16(status).unwrap(), [("etag", tag)], body) }
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let location = format!("http://{}/index.json", listener.local_addr().unwrap());
    let task = tokio::spawn(async move {
        axum::serve(listener, Router::new().route("/index.json", route)).await.unwrap()
    });
    let src = d.ok("market.source_add", json!({"kind":"address","location":location})).await;
    let id = json!({"id":src["id"]});
    let item = json!({"kind":"mcp","id":"notion","source":src["id"]});
    let first = d.ok("market.get", item.clone()).await;
    assert_eq!(first["parts"][0]["id"], "evidence-brief");
    assert_eq!(d.ok("mcp.list", json!({})).await, json!([]));
    let c = restart(&d).await;
    let read = c.call("market.source_refresh", id.clone()).await.unwrap();
    assert_ne!(read["read_at"], src["read_at"]);
    for _ in 0..7 {
        assert!(c.call("market.source_refresh", id.clone()).await.is_err());
        let sources = c.call("market.sources", json!({})).await.unwrap();
        assert!(sources[0]["problem"].is_string());
        assert_eq!(sources[0]["read_at"], read["read_at"]);
        assert_eq!(c.call("market.get", item.clone()).await.unwrap()["content"], first["content"]);
    }
    assert!(c.call("market.source_refresh", id.clone()).await.unwrap()["problem"].is_null());
    c.call("market.source_refresh", id.clone()).await.unwrap();
    // A lost companion row invalidates the local validator, even after a valid 304.
    c.write(|tx| {
        assert_eq!(
            tx.execute(
                "DELETE FROM market_kept WHERE source_id=? AND kind='skill'",
                [src["id"].as_str().unwrap()]
            )?,
            1
        );
        Ok(())
    })
    .unwrap();
    c.call("market.source_refresh", id.clone()).await.unwrap();
    assert!(replies.lock().unwrap().is_empty());
    task.abort();
    let _ = task.await;
    assert!(c.call("market.source_refresh", id).await.is_err());
    let second = c.call("market.get", item.clone()).await.unwrap();
    assert_ne!(second["content"], first["content"]);
    let mut install = item;
    install["content"] = first["content"].clone();
    assert!(c.call("market.install", install.clone()).await.is_err());
    assert_eq!(c.call("market.installed", json!({})).await.unwrap()["items"], json!([]));
    install["content"] = second["content"].clone();
    let done = c.call("market.install", install).await.unwrap();
    assert_eq!(done["with"], json!(["Evidence brief"]));
    assert_eq!(c.call("mcp.list", json!({})).await.unwrap()[0]["selection"]["tools"], json!([]));
}

async fn attempt(d: &Desk) -> chausar_kernel::Error {
    let page = d.get("mcp", "notion", Some("chausar")).await;
    assert_eq!(page["parts"][0]["id"], "evidence-brief");
    d.c.call(
        "market.install",
        json!({"kind":"mcp","id":"notion","source":"chausar","content":page["content"]}),
    )
    .await
    .unwrap_err()
}

#[tokio::test]
async fn failed_server_insert_undoes_only_fresh_skills_and_a_retry_starts_closed() {
    let d = Desk::new().await;
    let existing = d
        .ok(
            "mcp.add",
            json!({"name":"notion","transport":{"kind":"http","url":"https://example.invalid/mcp"}}),
        )
        .await;
    d.c.write(|tx| {
        tx.execute_batch("CREATE TEMP TRIGGER reject_app BEFORE INSERT ON mcp_servers BEGIN SELECT RAISE(ABORT,'fixture'); END;")?;
        Ok(())
    }).unwrap();
    let err = attempt(&d).await;
    assert!(err.recovery.as_deref().unwrap_or_default().contains("undone"), "{err:?}");
    assert_eq!(d.ok("market.app_installs", json!({})).await, json!([]));
    assert!(d.c.call("skills.get", json!({"id":"evidence-brief"})).await.is_err());
    d.c.write(|tx| {
        tx.execute_batch("DROP TRIGGER reject_app")?;
        Ok(())
    })
    .unwrap();
    let receipt = d.install("mcp", "notion", Some("chausar"), json!({})).await;
    let skill = d.ok("skills.get", json!({"id":"evidence-brief"})).await;
    assert_eq!(skill["state"], "draft");
    assert!(skill["current"].is_null());
    assert!(d.c.call("skills.read", json!({"name":"evidence-brief"})).await.is_err());
    assert_eq!(receipt["steps"][0]["target"], skill["id"]);
    let servers = d.ok("mcp.list", json!({})).await;
    let app = servers.as_array().unwrap().iter().find(|s| s["id"] == receipt["items"][0]["id"]).unwrap();
    assert_eq!(app["state"], "added");
    assert_eq!(app["selection"]["tools"], json!([]));
    assert_eq!(app["signed_in"], false);
    assert!(existing["selection"].is_null());
    let list = d.ok("market.installed", json!({"kind":"skill"})).await;
    let skill_id = &list["items"][0]["installed"]["installation"];
    assert!(d.c.call("market.remove", json!({"installation":skill_id})).await.is_err());
    let removed=d.ok("market.remove",json!({"installation":receipt["installation"],"expected_revision":receipt["removal"]["revision"]})).await;
    assert_eq!(removed["kept"], json!(["Evidence brief"]));
    let again = d.install("mcp", "notion", Some("chausar"), json!({})).await;
    assert_eq!(again["steps"][0]["target"], skill["id"]);
    assert_eq!(d.ok("skills.get", json!({"id":skill["id"]})).await["state"], "draft");
    d.ok("market.remove", json!({"installation":again["installation"]})).await;
    d.ok("market.remove", json!({"installation":skill_id})).await;
    assert_eq!(d.ok("mcp.list", json!({})).await[0]["id"], existing["id"]);
}

#[tokio::test]
async fn lost_receipt_and_failed_cleanup_are_reviewable_after_restart_even_if_source_is_gone() {
    let d = Desk::new().await;
    let (src, path) = d.folder("cedar").await;
    for (dir, id) in [("mcp", "notion"), ("skills", "evidence-brief")] {
        write(&path, shipped(dir, id), ("cedar", "Cedar"), "1.1.0", None);
    }
    d.c.write(|tx| {
        tx.execute_batch("CREATE TEMP TRIGGER lose_receipt BEFORE UPDATE OF items ON market_packages WHEN NEW.kind='mcp' BEGIN SELECT RAISE(ABORT,'fixture'); END;
            CREATE TEMP TRIGGER stop_cleanup BEFORE UPDATE OF state ON mcp_servers WHEN NEW.state='removed' BEGIN SELECT RAISE(ABORT,'fixture'); END;")?;
        Ok(())
    }).unwrap();
    let page = d.get("mcp", "notion", Some(&src)).await;
    let err = d
        .c
        .call("market.install", json!({"kind":"mcp","id":"notion","source":src,"content":page["content"]}))
        .await
        .unwrap_err();
    assert!(err.message.contains("attention"), "{err:?}");
    d.ok("market.source_remove", json!({"id":src})).await;
    let c = restart(&d).await;
    let pending = c.call("market.app_installs", json!({})).await.unwrap();
    let p = &pending[0];
    assert_eq!(p["saved"], json!(["Notion", "Evidence brief"]));
    assert_eq!(p["busy"], false);
    assert!(
        c.call("market.undo_app_install", json!({"installation":p["installation"],"revision":"stale"}))
            .await
            .is_err()
    );
    assert_eq!(c.call("mcp.list", json!({})).await.unwrap()[0]["selection"]["tools"], json!([]));
    let undo = json!({"installation":p["installation"],"revision":p["revision"]});
    let member = c.clone().with_actor(chausar_kernel::Actor::Person {
        device_id: "guest".into(),
        role: chausar_kernel::Role::Member,
    });
    assert!(member.call("market.app_installs", json!({})).await.is_err());
    assert!(member.call("market.undo_app_install", undo.clone()).await.is_err());
    c.call("market.undo_app_install", undo.clone()).await.unwrap();
    assert!(c.call("market.undo_app_install", undo).await.is_err());
    assert_eq!(c.call("mcp.list", json!({})).await.unwrap(), json!([]));
    assert!(c.call("skills.get", json!({"id":"evidence-brief"})).await.is_err());
    assert_eq!(c.call("market.app_installs", json!({})).await.unwrap(), json!([]));
}

#[tokio::test]
async fn search_and_suggestions_pin_each_shipped_apps_own_instructions() {
    let d = Desk::new().await;
    for (app, skill, query) in [
        ("notion", "evidence-brief", "unanswered questions"),
        ("github", "bug-triage", "reproducible issue"),
        ("stripe", "payment-match", "uncertain matches"),
    ] {
        let found = d.ok("market.search", json!({"kind":"mcp","query":query})).await;
        assert_eq!(found["items"].as_array().unwrap().len(), 1);
        let listing = &found["items"][0];
        let page = d.get("mcp", app, Some("chausar")).await;
        assert_eq!(listing["id"], app);
        assert_eq!(listing["app_review"]["skills"][0]["id"], skill);
        assert_eq!(listing["app_review"]["skills"][0]["status"], "new");
        assert_eq!(listing["app_review"]["content"], page["content"]);
        let purpose = listing["app_review"]["skills"][0]["description"].as_str().unwrap();
        assert!(shipped("skills", skill)["SKILL.md"].contains(purpose));
        assert_eq!(
            page["about"]["parts"][format!("skill/{skill}")]["files"]["SKILL.md"],
            shipped("skills", skill)["SKILL.md"]
        );
        let offer = d.ok("market.suggest", json!({"kind":"mcp","id":app})).await;
        assert_eq!(offer["reference"], format!("mcp/{app}@chausar~{}", page["content"].as_str().unwrap()));
    }
    assert_eq!(d.ok("market.installed", json!({})).await["items"], json!([]));
    assert_eq!(d.ok("mcp.list", json!({})).await, json!([]));
}

#[tokio::test]
async fn keep_the_source_and_review_each_companion_revision_separately() {
    let d = Desk::new().await;
    let (source, dir) = d.folder("paper").await;
    let publisher = ("paper", "Paper studio");
    let app = shipped("mcp", "notion");
    let mut skill = shipped("skills", "evidence-brief");
    edit(&mut skill, "package.yaml", |m| {
        m["title"] = json!("Paper checklist");
        m["summary"] = json!("Check the address on a packing slip.");
    });
    write(&dir, app.clone(), publisher, "1.0.0", None);
    let incomplete = d.get("mcp", "notion", Some(&source)).await;
    assert!(incomplete["app_review"].is_null());
    assert!(!incomplete["blocked"].as_array().unwrap().is_empty());
    assert_ne!(incomplete["needs"][0]["title"], "Evidence brief");
    write(&dir, skill.clone(), publisher, "1.0.0", None);
    let matches = d.ok("market.search", json!({"kind":"mcp","query":"packing slip"})).await;
    assert_eq!(matches["items"].as_array().unwrap().len(), 1);
    assert_eq!(matches["items"][0]["source"]["id"], source);
    let page = d.get("mcp", "notion", Some(&source)).await;
    assert_eq!(page["needs"][0]["title"], "Paper checklist");
    assert_eq!(page["app_review"]["skills"][0]["title"], "Paper checklist");
    let installed = d.install("mcp", "notion", Some(&source), json!({})).await;
    let id = &installed["steps"][0]["target"];
    assert_eq!(
        d.get("mcp", "notion", Some("chausar")).await["app_review"]["skills"][0]["status"],
        "conflict"
    );
    write(&dir, app.clone(), publisher, "2.0.0", None);
    let before = d.get("mcp", "notion", Some(&source)).await;
    let request = |p: &serde_json::Value| json!({"installation":installed["installation"],"content":p["update_changes"]["content"]});
    assert_eq!(before["update_changes"]["content"], before["content"]);
    skill.get_mut("SKILL.md").unwrap().push_str("\nRead the paper copy twice.");
    write(&dir, skill.clone(), publisher, "2.0.0", None);
    let pending = d.get("mcp", "notion", Some(&source)).await;
    assert_eq!(pending["app_review"]["skills"][0]["status"], "update");
    assert_ne!(pending["content"], before["content"]);
    assert!(d.c.call("market.update", request(&before)).await.is_err());
    assert!(d.c.call("market.update", request(&pending)).await.is_err());
    let s = d.get("skill", "evidence-brief", Some(&source)).await;
    assert_eq!(s["content"], pending["about"]["parts"]["skill/evidence-brief"]["content"]);
    let sid = &s["installed"]["installation"];
    let upgrade = json!({"installation":sid,"content":s["update_changes"]["content"]});
    let updated = d.ok("market.update", upgrade.clone()).await;
    assert_eq!(updated["items"][0]["id"], *id);
    assert_eq!(updated["items"][0]["version"], 2);
    let held = d.ok("skills.get", json!({"id":id})).await;
    assert_eq!(held["state"], "draft");
    assert!(held["current"].is_null());
    assert!(held["proposed"]["body"].as_str().unwrap().contains("Read the paper copy twice."));
    assert!(d.c.call("market.update", upgrade).await.is_err());
    let fresh = d.get("mcp", "notion", Some(&source)).await;
    assert_eq!(fresh["app_review"]["skills"][0]["status"], "saved");
    assert_eq!(fresh["installed"]["version"], "1.0.0");
    let (_, facts) = d.c.facts("market.update", &request(&fresh)).await.unwrap();
    assert_eq!(facts.content.as_deref(), fresh["content"].as_str());
    let changed = d.ok("market.update", request(&fresh)).await;
    assert_eq!(changed["version"], "2.0.0");
    assert_eq!(changed["items"], installed["items"]);
    assert_eq!(d.ok("mcp.list", json!({})).await[0]["selection"]["tools"], json!([]));

    // A silent same-version replacement is not an upgrade.
    skill.get_mut("SKILL.md").unwrap().push_str("\nOther instructions.");
    write(&dir, skill, publisher, "2.0.0", None);
    write(&dir, app, publisher, "3.0.0", None);
    let replaced = d.get("mcp", "notion", Some(&source)).await;
    assert_eq!(replaced["app_review"]["skills"][0]["status"], "conflict");
    assert!(d.c.call("market.update", request(&replaced)).await.is_err());
    d.ok("market.source_remove", json!({"id":source})).await;
    let offline = d.get("mcp", "notion", Some(&source)).await;
    assert_eq!(offline["source"]["kind"], "installed");
    assert_eq!(offline["app_review"]["skills"][0]["status"], "saved");
    assert!(!offline["about"].to_string().contains("Other instructions."));
    assert!(d.c.call("market.remove",json!({"installation":installed["installation"],"expected_revision":installed["removal"]["revision"]})).await.is_err());
    let removed = d.ok("market.remove",json!({"installation":installed["installation"],"expected_revision":changed["removal"]["revision"]})).await;
    assert_eq!(removed["kept"], json!(["Paper checklist"]));
    assert_eq!(d.ok("skills.get", json!({"id":id})).await["state"], "draft");
    d.ok("market.remove", json!({"installation":sid})).await;
    assert!(d.c.call("skills.get", json!({"id":id})).await.is_err());
}

#[tokio::test]
async fn stale_removal_cannot_follow_account_changes_or_delete_an_owners_later_revision() {
    let d = Desk::new().await;
    let app = d.install("mcp", "notion", Some("chausar"), json!({})).await;
    let server = &app["items"][0]["id"];
    let old = |r: &serde_json::Value| json!({"installation":r["installation"],"expected_revision":r["removal"]["revision"]});
    d.ok("mcp.set_enabled", json!({"id":server, "enabled":false})).await;
    assert!(d.c.call("market.remove", old(&app)).await.is_err());
    assert_eq!(d.ok("mcp.list", json!({})).await[0]["id"], *server);
    let now = d.ok("market.installation", json!({"installation":app["installation"]})).await;
    d.ok("market.remove", old(&now)).await;
    let list = d.ok("market.installed", json!({"kind":"skill"})).await;
    let saved = d
        .ok("market.installation", json!({"installation":list["items"][0]["installed"]["installation"]}))
        .await;
    let id = &saved["items"][0]["id"];
    d.ok("skills.save",json!({"id":id,"name":"evidence-brief","description":"Our shop checklist","body":"Check the owner's note."})).await;
    assert!(d.c.call("market.remove", old(&saved)).await.is_err());
    let page = d.get("mcp", "notion", Some("chausar")).await;
    assert_eq!(page["app_review"]["skills"][0]["status"], "conflict");
    assert!(!page["blocked"].as_array().unwrap().is_empty());
    assert_eq!(d.ok("skills.get", json!({"id":id})).await["current"]["body"], "Check the owner's note.");
}

#[tokio::test]
async fn a_local_namesake_blocks_the_companion_before_any_installation_starts() {
    let d = Desk::new().await;
    let before = d.get("mcp", "notion", Some("chausar")).await;
    assert_eq!(before["app_review"]["skills"][0]["status"], "new");
    let mine = d
        .ok(
            "skills.save",
            json!({"name":"Evidence Brief","description":"Our checklist","body":"Use the printed copy."}),
        )
        .await;
    let page = d.get("mcp", "notion", Some("chausar")).await;
    assert_eq!(page["app_review"]["skills"][0]["status"], "conflict");
    assert!(!page["blocked"].as_array().unwrap().is_empty());
    let found = d.ok("market.search", json!({"kind":"mcp","query":"unanswered questions"})).await;
    assert_eq!(found["items"][0]["app_review"]["skills"][0]["status"], "conflict");
    assert_eq!(d.get("mcp", "github", Some("chausar")).await["app_review"]["skills"][0]["status"], "new");

    // A second window might still hold the old review. It should get the same
    // explanation, without starting an install and then asking to retry it.
    let input = json!({"kind":"mcp","id":"notion","source":"chausar","content":before["content"]});
    let err = d.c.call("market.install", input).await.unwrap_err();
    assert_eq!(page["blocked"][0], err.message);
    assert_eq!(d.ok("skills.get", json!({"id":mine["id"]})).await["current"], mine["current"]);
    assert_eq!(d.ok("mcp.list", json!({})).await, json!([]));
    let receipts: i64 =
        d.c.read(|db| {
            Ok(db.query_row(
                "SELECT count(*) FROM market_packages WHERE workspace_id=?",
                [d.c.workspace()?],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    assert_eq!(receipts, 0);
}

#[tokio::test]
async fn an_unreviewed_suggestion_blocks_reusing_a_skill_even_after_app_review() {
    let d = Desk::new().await;
    let installed = d.install("skill", "evidence-brief", Some("chausar"), json!({})).await;
    let id = installed["items"][0]["id"].as_str().unwrap();
    let app = d.get("mcp", "notion", Some("chausar")).await;
    assert_eq!(app["app_review"]["skills"][0]["status"], "saved");
    let suggestion = chausar_agents::skill::SkillSave {
        id: Some(id.into()),
        name: "evidence-brief".into(),
        description: "Shop records".into(),
        body: "Check the printed receipt.".into(),
        ..Default::default()
    };
    let pending =
        d.c.write(|tx| chausar_agents::skill::save(tx, d.c.workspace()?, suggestion, false)).unwrap();
    let input = json!({"kind":"mcp","id":"notion","source":"chausar","content":app["content"]});
    assert!(d.c.call("market.install", input).await.is_err());
    assert_eq!(d.ok("mcp.list", json!({})).await, json!([]));
    assert_eq!(d.ok("skills.get", json!({"id":id})).await["proposed"]["id"], pending.proposed.unwrap().id);
}

#[tokio::test]
async fn reviewing_an_edited_companion_explains_why_the_update_is_unavailable() {
    let d = Desk::new().await;
    let (source, dir) = d.folder("our-tools").await;
    let app = shipped("mcp", "notion");
    let mut skill = shipped("skills", "evidence-brief");
    write(&dir, app, ("paper", "Paper studio"), "1.0.0", None);
    write(&dir, skill.clone(), ("paper", "Paper studio"), "1.0.0", None);
    let installed = d.install("mcp", "notion", Some(&source), json!({})).await;
    let id = &installed["steps"][0]["target"];
    d.ok("skills.accept", json!({"id":id,"version":1})).await;
    skill.get_mut("SKILL.md").unwrap().push_str("\nRead the printed copy.");
    write(&dir, skill, ("paper", "Paper studio"), "2.0.0", None);
    let before = d.get("skill", "evidence-brief", Some(&source)).await;
    assert!(before["blocked"].as_array().unwrap().is_empty());
    assert_eq!(before["update_changes"]["to"], "2.0.0");
    let request = json!({"installation":before["installed"]["installation"],"content":before["update_changes"]["content"]});
    let mine = d
        .ok(
            "skills.save",
            json!({"id":id,"name":"evidence-brief","description":"Our checklist","body":"Ask the owner."}),
        )
        .await;
    let after = d.get("skill", "evidence-brief", Some(&source)).await;
    assert_eq!(after["update_changes"], before["update_changes"]);
    let err = d.c.call("market.update", request).await.unwrap_err();
    assert_eq!(err.code, chausar_kernel::Code::Conflict);
    assert_eq!(after["blocked"][0], err.message);
    assert_eq!(d.ok("skills.get", json!({"id":id})).await["current"], mine["current"]);
}
