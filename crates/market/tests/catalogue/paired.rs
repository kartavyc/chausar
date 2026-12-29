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
    let replies = Arc::new(Mutex::new(vec![
        (200, None, "\"one\"", catalog("")),
        (304, Some("\"one\""), "\"one\"", String::new()),
        (200, Some("\"one\""), "\"bad\"", incomplete.to_string()),
        (503, Some("\"one\""), "\"bad\"", String::new()),
        (200, Some("\"one\""), "\"bad\"", r#"{"format":"chausar.catalog/1"}"#.into()),
        (200, Some("\"one\""), "\"bad\"", r#"{"format":"chausar.catalog/1","packages":[{}]}"#.into()),
        (200, Some("\"one\""), "W/\"two\"", catalog("\nCheck the date too.")),
        (304, Some("W/\"two\""), "W/\"two\"", String::new()),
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
    for _ in 0..4 {
        assert!(c.call("market.source_refresh", id.clone()).await.is_err());
        let sources = c.call("market.sources", json!({})).await.unwrap();
        assert!(sources[0]["problem"].is_string());
        assert_eq!(sources[0]["read_at"], read["read_at"]);
        assert_eq!(c.call("market.get", item.clone()).await.unwrap()["content"], first["content"]);
    }
    assert!(c.call("market.source_refresh", id.clone()).await.unwrap()["problem"].is_null());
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
