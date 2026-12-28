//! Synthetic calendar clients and disposable engines. No providers, jobs or real accounts.
use chausar_kernel::kernel::Reach;
use chausar_kernel::{Actor, Autonomy, Clock, Code, Ctx, HOUR, Role, testkit};
use chausar_server::{App, Config, OwnerToken, serve};
use reqwest::{Client, StatusCode, Url};
use serde_json::{Value, json};
use std::sync::Arc;

const STATUS: &str = "routines.calendar_feed";
const CHANGE: &str = "routines.change_calendar_feed";
const LINK: &str = "routines.calendar_link";

async fn status(c: &Ctx) -> Value {
    let state = c.call(STATUS, json!({})).await.unwrap();
    assert!(state.get("url").is_none());
    state
}

async fn change(c: &Ctx, state: &Value, action: &str) {
    let out = c.call(CHANGE, json!({"action":action,"revision":state["revision"]})).await.unwrap();
    assert_eq!(out, json!({"ok":true}));
}

async fn link(c: &Ctx, state: &Value) -> Url {
    let out = c.call(LINK, json!({"revision":state["revision"]})).await.unwrap();
    Url::parse(out["url"].as_str().unwrap()).unwrap()
}

async fn denied(c: Ctx) {
    for (name, args) in [
        (STATUS, json!({})),
        (LINK, json!({"revision":"initial"})),
        (CHANGE, json!({"action":"create","revision":"initial"})),
        (CHANGE, json!({"action":"revoke","revision":"initial"})),
    ] {
        assert_eq!(c.call(name, args).await.unwrap_err().code, Code::Denied);
    }
}

#[tokio::test]
async fn a_link_needs_the_host_owner_and_a_loopback_engine() {
    let k = testkit::open(testkit::temp_home(), Clock::manual(testkit::START), chausar_engine::modules());
    let ws = testkit::first_workspace(&k);
    let owner = testkit::owner(&k);
    denied(owner.clone().with_device(Some("paired-owner"), true)).await;
    denied(owner.clone().with_remote_origin(true)).await;
    denied(k.ctx(Actor::system("fixture"), Some(&ws))).await;
    for role in [Role::Member, Role::Viewer] {
        denied(k.ctx(Actor::Person { device_id: "fixture".into(), role }, Some(&ws))).await;
    }
    denied(testkit::agent(&k, "fixture")).await;
    for autonomy in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        let workflow = Actor::Workflow {
            workflow_id: "fixture".into(),
            run_id: "fixture".into(),
            step: None,
            reach: Some(Reach { autonomy, agents: vec![], tools: None, author: None }),
        };
        denied(k.ctx(workflow, Some(&ws))).await;
    }
    let reach = k.ext::<chausar_server::devices::Reach>().unwrap();
    for url in [None, Some("http://0.0.0.0:4680"), Some("http://192.0.2.1:4680")] {
        *reach.url.write().unwrap() = url.map(String::from);
        assert_eq!(status(&owner).await["available"], false);
        assert_eq!(
            owner.call(CHANGE, json!({"action":"create","revision":"initial"})).await.unwrap_err().code,
            Code::Unavailable
        );
    }
    k.shutdown().await;
}

#[tokio::test]
async fn a_normal_restart_keeps_the_link_and_a_revocation() {
    let home = testkit::temp_home();
    let open = || {
        let k = testkit::open(home.clone(), Clock::manual(testkit::START), chausar_engine::modules());
        *k.ext::<chausar_server::devices::Reach>().unwrap().url.write().unwrap() =
            Some("http://127.0.0.1:4680".into());
        testkit::owner(&k)
    };
    let first = open();
    change(&first, &status(&first).await, "create").await;
    let url = link(&first, &status(&first).await).await;
    first.k.shutdown().await;
    drop(first);
    let restarted = open();
    let current = status(&restarted).await;
    assert!(url == link(&restarted, &current).await);
    change(&restarted, &current, "revoke").await;
    restarted.k.shutdown().await;
    drop(restarted);
    let final_owner = open();
    assert_eq!(status(&final_owner).await["enabled"], false);
    assert!(final_owner.call(LINK, json!({"revision":current["revision"]})).await.is_err());
    final_owner.k.shutdown().await;
}

#[tokio::test]
async fn refreshing_a_private_feed_rechecks_the_workspace_schedule_and_current_grant() {
    let clock = Clock::manual(testkit::START);
    let k = testkit::open(testkit::temp_home(), clock.clone(), chausar_engine::modules());
    let owner = testkit::owner(&k);
    let ws = owner.call("workspaces.create", json!({"name":"Other","kind":"business"})).await.unwrap();
    let other = k.ctx(Actor::Owner, ws["id"].as_str());
    let app = App { k: k.clone(), gate: Arc::new(OwnerToken("fixture".into())) };
    let (tx, rx) = tokio::sync::oneshot::channel();
    let server = tokio::spawn(serve(
        app,
        chausar_engine::routes(),
        Config::local("127.0.0.1:0".parse().unwrap()),
        move |addr| {
            let _ = tx.send(addr);
        },
    ));
    let addr = rx.await.unwrap();
    let http = Client::builder().no_proxy().build().unwrap();
    let off = status(&owner).await;
    assert_eq!(off["enabled"], false);
    assert_eq!(owner.call(LINK, json!({"revision":off["revision"]})).await.unwrap_err().code, Code::Conflict);
    change(&owner, &off, "create").await;
    let on = status(&owner).await;
    let url = link(&owner, &on).await;
    assert_eq!(url.host_str(), Some("127.0.0.1"));
    assert_eq!(url.port(), Some(addr.port()));
    assert!(url.path().ends_with(".ics"));
    assert!(link(&owner, &on).await == url);
    let initial = http.get(url.clone()).send().await.unwrap();
    assert_eq!(initial.status(), StatusCode::OK);
    assert_eq!(initial.headers()["cache-control"], "no-store");
    assert_eq!(initial.headers()["content-type"], "text/calendar; charset=utf-8");
    assert!(!initial.text().await.unwrap().contains("BEGIN:VEVENT"));
    let save = |title: &str| {
        json!({
            "title": title, "schedule":{"every":"1h"}, "ends_at":testkit::START + 4 * HOUR,
            "do":{"prompt":"Hidden fixture instructions"}
        })
    };
    let routine = owner
        .call("routines.save", save("Review, A;\r\nATTENDEE:one\\two नमस्ते नमस्ते नमस्ते नमस्ते"))
        .await
        .unwrap();
    let mut frequent = save("Private other schedule");
    frequent["ends_at"] = Value::Null;
    other.call("routines.save", frequent).await.unwrap();
    let read = |url: Url| async { http.get(url).send().await.unwrap().text().await.unwrap() };
    let body = read(url.clone()).await;
    assert_eq!(body.matches("BEGIN:VEVENT").count(), 3);
    assert!(body.replace("\r\n ", "").contains("SUMMARY:Review\\, A\\;\\nATTENDEE:one\\\\two नमस्ते"));
    assert!(
        !body.contains("\r\nATTENDEE") && !body.contains("Hidden fixture") && !body.contains("Private other")
    );
    assert!(body.split("\r\n").all(|line| line.len() <= 75));
    assert!(body.contains(&format!(
        "UID:r-{}-{}@chausar.local",
        routine["id"].as_str().unwrap(),
        testkit::START + HOUR
    )));
    assert!(body.contains("DTSTART:") && body.contains("Z\r\nDURATION:PT15M"));
    let head = http.head(url.clone()).send().await.unwrap();
    assert_eq!(head.status(), StatusCode::OK);
    assert!(head.bytes().await.unwrap().is_empty());
    clock.advance(HOUR + 1);
    assert_eq!(read(url.clone()).await.matches("BEGIN:VEVENT").count(), 2);
    owner.call("routines.pause", json!({"id":routine["id"]})).await.unwrap();
    assert!(!read(url.clone()).await.contains("BEGIN:VEVENT"));

    for (header, value) in [
        ("origin", "null"),
        ("x-forwarded-for", "127.0.0.1"),
        ("x-chausar-relay", "local"),
        ("host", "localhost:1"),
    ] {
        let response = http.get(url.clone()).header(header, value).send().await.unwrap();
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
    }
    assert_eq!(http.post(url.clone()).send().await.unwrap().status(), StatusCode::METHOD_NOT_ALLOWED);
    let mut wrong = url.clone();
    wrong.path_segments_mut().unwrap().pop().push(&format!("{}.ics", "0".repeat(64)));
    assert_eq!(http.get(wrong).send().await.unwrap().status(), StatusCode::NOT_FOUND);
    change(&other, &status(&other).await, "create").await;
    let other_url = link(&other, &status(&other).await).await;
    let mut crossed = other_url.clone();
    let file = url.path_segments().unwrap().next_back().unwrap();
    crossed.path_segments_mut().unwrap().pop().push(file);
    assert_eq!(http.get(crossed).send().await.unwrap().status(), StatusCode::NOT_FOUND);
    let other_body = read(other_url.clone()).await;
    assert_eq!(other_body.matches("SUMMARY:Private other schedule").count(), 30 * 24);
    assert!(!other_body.contains("Hidden fixture"));
    owner.call("workspaces.archive", json!({"id":ws["id"]})).await.unwrap();
    assert_eq!(http.get(other_url).send().await.unwrap().status(), StatusCode::NOT_FOUND);
    change(&owner, &on, "replace").await;
    assert_eq!(http.get(url.clone()).send().await.unwrap().status(), StatusCode::NOT_FOUND);
    let changed = status(&owner).await;
    let replacement = link(&owner, &changed).await;
    assert!(replacement != url);
    assert_eq!(
        owner.call(CHANGE, json!({"revision":on["revision"],"action":"revoke"})).await.unwrap_err().code,
        Code::Conflict
    );
    assert_eq!(http.get(replacement.clone()).send().await.unwrap().status(), StatusCode::OK);
    change(&owner, &changed, "revoke").await;
    assert_eq!(http.get(replacement).send().await.unwrap().status(), StatusCode::NOT_FOUND);
    assert_eq!(status(&owner).await["enabled"], false);
    assert_eq!(
        owner.call(CHANGE, json!({"revision":off["revision"],"action":"create"})).await.unwrap_err().code,
        Code::Conflict
    );
    assert!(
        owner
            .read(|db| Ok(db.query_row(
                "SELECT NOT EXISTS(SELECT 1 FROM events WHERE instr(data,?1)>0 OR instr(data,?2)>0)",
                [file.trim_end_matches(".ics"), "Hidden fixture instructions"],
                |r| r.get::<_, bool>(0)
            )?))
            .unwrap()
    );
    k.shutdown().await;
    server.await.unwrap().unwrap();
}
