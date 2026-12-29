//! Other engines of the owner's: how each is found (answering, not answering, another version,
//! refused) and what to do about it; work given to one and taken back, which this engine pulls,
//! because a server can seldom reach a desktop computer.

use chausar_kernel::machine::describe;
use chausar_kernel::{Actor, Kernel, testkit};
use chausar_server::devices::DeviceGate;
use chausar_server::{App, Config, ServerModule, owner_token, serve};
use serde_json::{Value, json};
use std::sync::Arc;
use tokio::task::JoinHandle;

async fn served(k: Kernel) -> (Kernel, String, JoinHandle<()>) {
    let owner = owner_token(&k).unwrap();
    let app = App { k: k.clone(), gate: Arc::new(DeviceGate { owner }) };
    let (tx, rx) = tokio::sync::oneshot::channel();
    let h = tokio::spawn(async move {
        let _ = serve(app, vec![], Config::local("127.0.0.1:0".parse().unwrap()), move |a| {
            let _ = tx.send(a);
        })
        .await;
    });
    (k, format!("http://{}", rx.await.unwrap()), h)
}
async fn engine() -> (Kernel, String, JoinHandle<()>) {
    served(testkit::kernel(vec![Box::new(ServerModule::default())]).await).await
}
async fn add(from: &Kernel, url: &str, token: &str) -> Value {
    testkit::owner(from)
        .call("servers.add", json!({ "name": "Rented server", "url": url, "token": token }))
        .await
        .unwrap()
}
fn state(k: &Kernel, table: &str, id: &str) -> String {
    k.db()
        .read(|c| Ok(c.query_row(&format!("SELECT state FROM {table} WHERE id=?"), [id], |r| r.get(0))?))
        .unwrap()
}

#[test]
fn the_lifecycles_have_no_loose_ends() {
    for problems in [
        describe::<chausar_server::servers::ServerMachine>().audit(),
        describe::<chausar_server::moving::MoveMachine>().audit(),
        describe::<chausar_server::workers::WorkerMachine>().audit(),
    ] {
        assert!(problems.is_empty(), "{problems:?}");
    }
}

/// A stand-in for an engine of another version: it answers health and nothing else.
async fn older_engine() -> String {
    use axum::routing::{get, post};
    let app = axum::Router::new()
        .route("/health", get(|| async { axum::Json(json!({ "ok": true, "version": "0.0.1" })) }))
        .route(
            "/api/op/{op}",
            post(|| async {
                axum::Json(json!({ "ok": { "version": "0.0.1", "database": "ok", "last_seq": 0, "jobs": [], "uncertain_receipts": 0, "pending_approvals": 0 } }))
            }),
        );
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    format!("http://{addr}")
}

#[tokio::test(flavor = "multi_thread")]
async fn each_server_says_whether_it_is_there_and_the_one_thing_to_do() {
    let (a, _, _) = engine().await;
    let (b, b_url, b_task) = engine().await;
    let me = testkit::owner(&a);

    // Added with a pairing code made there; what it issued is kept in the vault, not the table.
    let p = testkit::owner(&b).call("devices.pair_start", json!({ "role": "owner" })).await.unwrap();
    let s = me
        .call("servers.add", json!({ "name": "Rented server", "url": b_url, "code": p["code"] }))
        .await
        .unwrap();
    let id = s["id"].as_str().unwrap().to_string();
    assert_eq!(s["state"], "answering", "{s}");
    assert!(s["problem"].is_null());
    let token = a.vault().get(&format!("server:{id}:token")).unwrap().unwrap();
    let row: String = a
        .db()
        .read(|c| {
            Ok(c.query_row(
                "SELECT json_array(id,name,url,version,last_error,state) FROM servers WHERE id=?",
                [&id],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    assert!(!row.contains(token.expose()));

    let health = me.call("servers.health", json!({ "id": id })).await.unwrap();
    assert_eq!(health["health"]["version"], chausar_server::servers::VERSION);

    // Taken off this computer's reach: not answering, with what to do.
    b_task.abort();
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    let e = me.call("servers.health", json!({ "id": id })).await.unwrap_err();
    assert_eq!(e.code, chausar_kernel::Code::Unavailable);
    let list = me.call("servers.list", json!({})).await.unwrap();
    let s = &list[0];
    assert_eq!(s["state"], "not_answering", "{s}");
    assert_eq!(s["problem"], "Nothing answers at its address.");
    assert!(s["next_step"].as_str().unwrap().contains("chausar status"));
    assert!(s["last_ok_at"].as_i64().is_some(), "when it was last seen stays");

    // Back again, then it no longer accepts this computer.
    let (b, b_url, _b_task) = served(b).await;
    a.db().write(|tx| Ok(tx.execute("UPDATE servers SET url=? WHERE id=?", [&b_url, &id])?)).unwrap();
    me.call("servers.health", json!({ "id": id })).await.unwrap();
    assert_eq!(state(&a, "servers", &id), "answering");
    let devices = testkit::owner(&b).call("devices.list", json!({})).await.unwrap();
    let device = devices[0]["id"].as_str().unwrap().to_string();
    testkit::owner(&b).call("devices.revoke", json!({ "id": device })).await.unwrap();
    me.call("servers.health", json!({ "id": id })).await.unwrap_err();
    let s = me.call("servers.list", json!({})).await.unwrap()[0].clone();
    assert_eq!(s["state"], "refused", "{s}");
    assert_eq!(s["problem"], "It no longer accepts this computer.");
    assert!(s["next_step"].as_str().unwrap().contains("chausar pair"));

    // Another version: said, with both numbers.
    let old = older_engine().await;
    let s = add(&a, &old, "a-token-it-would-have-issued").await;
    assert_eq!(s["state"], "other_version", "{s}");
    assert!(s["problem"].as_str().unwrap().contains("0.0.1"), "{s}");

    // Every change went through its lifecycle.
    let changes: Vec<String> = a
        .db()
        .read(|c| {
            let mut q = c.prepare(
                "SELECT to_state FROM transitions WHERE machine='server' AND entity_id=? ORDER BY id",
            )?;
            Ok(q.query_map([&id], |r| r.get(0))?.collect::<chausar_kernel::rusqlite::Result<_>>()?)
        })
        .unwrap();
    assert_eq!(changes, ["not_answering", "answering", "refused"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn work_given_to_a_server_runs_there_and_comes_back_though_the_server_cannot_reach_here() {
    let (a, _a_url, _ta) = engine().await;
    let (b, b_url, _tb) = engine().await;
    // Only this computer knows the server, as with a tunnel to a rented one: it never knows us.
    let s = add(&a, &b_url, &owner_token(&b).unwrap()).await;
    let server = s["id"].as_str().unwrap().to_string();
    let me = testkit::owner(&a);
    let ws = me.call("workspaces.create", json!({ "name": "Night work", "kind": "business" })).await.unwrap();
    let ws = ws["id"].as_str().unwrap().to_string();
    a.ctx(Actor::Owner, Some(&ws))
        .call(
            "permissions.save",
            json!({ "policy": { "title": "Never pay", "rule": "deny", "scope": { "effects": ["spend"] } } }),
        )
        .await
        .unwrap();

    let seen = me.call("transfer.waking", json!({ "workspace_id": ws })).await.unwrap();
    let w = me
        .call("servers.give", json!({ "server_id": server, "workspace_id": ws, "seen": seen["content"] }))
        .await
        .unwrap();
    let worker = w["id"].as_str().unwrap().to_string();
    assert_eq!(w["state"], "working", "{w}");
    assert!(!b.is_held(&ws) && a.is_held(&ws), "awake there only");

    // What runs there, from here.
    let there = me.call("servers.work", json!({ "id": server })).await.unwrap();
    let mine =
        there["workspaces"].as_array().unwrap().iter().find(|w| w["id"] == ws.as_str()).unwrap().clone();
    assert_eq!(mine["from_here"], true, "{there}");
    assert_eq!(mine["name"], "Night work");

    // Changed there while given.
    b.ctx(Actor::Owner, Some(&ws))
        .call(
            "permissions.save",
            json!({ "policy": { "title": "Never send", "rule": "deny", "scope": { "effects": ["send"] } } }),
        )
        .await
        .unwrap();
    // Nothing else can take it back from here while it is given, and the server cannot be removed.
    let e = me.call("servers.remove", json!({ "id": server })).await.unwrap_err();
    assert_eq!(e.code, chausar_kernel::Code::NotAllowedNow);

    // Taking back: shown what would start, then pulled.
    let list = me.call("servers.take_back_list", json!({ "worker_id": worker })).await.unwrap();
    let back =
        me.call("servers.take_back", json!({ "worker_id": worker, "seen": list["content"] })).await.unwrap();
    assert_eq!(back["state"], "back", "{back}");
    assert!(!a.is_held(&ws) && b.is_held(&ws), "awake here only");
    assert_eq!(state(&a, "workspaces", &ws), "active");
    assert_eq!(state(&b, "workspaces", &ws), "archived");
    let rules: i64 = a
        .db()
        .read(|c| {
            Ok(c.query_row(
                "SELECT count(*) FROM policies WHERE workspace_id=? AND rule='deny'",
                [&ws],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    assert_eq!(rules, 2, "what changed there came back");
    let steps: Vec<String> = a
        .db()
        .read(|c| {
            let mut q = c.prepare(
                "SELECT to_state FROM transitions WHERE machine='worker' AND entity_id=? ORDER BY id",
            )?;
            Ok(q.query_map([&worker], |r| r.get(0))?.collect::<chausar_kernel::rusqlite::Result<_>>()?)
        })
        .unwrap();
    assert_eq!(steps, ["working", "releasing", "fetching", "checked", "waking_here", "back"]);
    // No download link was kept in a table.
    let links: i64 = a
        .db()
        .read(|c| {
            Ok(c.query_row(
                "SELECT count(*) FROM workers WHERE coalesce(file_id,'') LIKE '%transfer/out%'",
                [],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    assert_eq!(links, 0);

    // Given again and taken back again, the archived copy there is replaced.
    let seen = me.call("transfer.waking", json!({ "workspace_id": ws })).await.unwrap();
    let w = me
        .call("servers.give", json!({ "server_id": server, "workspace_id": ws, "seen": seen["content"] }))
        .await
        .unwrap();
    assert_eq!(w["state"], "working", "{w}");
    let worker = w["id"].as_str().unwrap().to_string();
    let list = me.call("servers.take_back_list", json!({ "worker_id": worker })).await.unwrap();
    let back =
        me.call("servers.take_back", json!({ "worker_id": worker, "seen": list["content"] })).await.unwrap();
    assert_eq!(back["state"], "back", "{back}");
    me.call("servers.remove", json!({ "id": server })).await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_changed_list_or_a_server_gone_quiet_leaves_it_working_there() {
    let (a, _, _ta) = engine().await;
    let (b, b_url, tb) = engine().await;
    let s = add(&a, &b_url, &owner_token(&b).unwrap()).await;
    let server = s["id"].as_str().unwrap().to_string();
    let me = testkit::owner(&a);
    let ws = me.call("workspaces.create", json!({ "name": "Night work", "kind": "business" })).await.unwrap();
    let ws = ws["id"].as_str().unwrap().to_string();
    let seen = me.call("transfer.waking", json!({ "workspace_id": ws })).await.unwrap();
    let w = me
        .call("servers.give", json!({ "server_id": server, "workspace_id": ws, "seen": seen["content"] }))
        .await
        .unwrap();
    let worker = w["id"].as_str().unwrap().to_string();

    // The owner saw a list that is not what would start: nothing comes back, it works there again.
    let e = me
        .call("servers.take_back", json!({ "worker_id": worker, "seen": "not-what-they-saw" }))
        .await
        .unwrap_err();
    assert_eq!(e.code, chausar_kernel::Code::Conflict, "{e:?}");
    assert_eq!(state(&a, "workers", &worker), "working");
    assert!(!b.is_held(&ws), "awake there again");
    assert!(a.is_held(&ws), "and not here");

    // The server goes quiet: taking back cannot begin, and nothing changes.
    tb.abort();
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    let e = me.call("servers.take_back", json!({ "worker_id": worker, "seen": "x" })).await.unwrap_err();
    assert_eq!(e.code, chausar_kernel::Code::Unavailable, "{e:?}");
    assert!(a.is_held(&ws), "never woken here while the server is quiet");
    assert_eq!(state(&a, "workers", &worker), "releasing", "said as it is: being taken back");
    let s = me.call("servers.list", json!({})).await.unwrap()[0].clone();
    assert_eq!(s["state"], "not_answering", "{s}");

    // It answers again (at a new address, as after a restarted tunnel): asked again by itself, the
    // work goes on there, and then it comes back.
    let (b, b_url, _tb) = served(b).await;
    a.db().write(|tx| Ok(tx.execute("UPDATE servers SET url=? WHERE id=?", [&b_url, &server])?)).unwrap();
    let started = std::time::Instant::now();
    while state(&a, "workers", &worker) != "working" {
        assert!(started.elapsed() < std::time::Duration::from_secs(30), "it was not asked again");
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    }
    assert!(!b.is_held(&ws) && a.is_held(&ws), "awake there only");
    let list = me.call("servers.take_back_list", json!({ "worker_id": worker })).await.unwrap();
    let back =
        me.call("servers.take_back", json!({ "worker_id": worker, "seen": list["content"] })).await.unwrap();
    assert_eq!(back["state"], "back", "{back}");
    assert!(!a.is_held(&ws) && b.is_held(&ws), "awake here only");
}

/// The other engine goes quiet after it put the work asleep and packed it: nothing is awake here,
/// and once it answers again the work wakes there again and goes on.
#[tokio::test(flavor = "multi_thread")]
async fn a_server_gone_quiet_after_packing_wakes_it_there_again_when_it_answers() {
    let (a, _, _ta) = engine().await;
    let (b, b_url, tb) = engine().await;
    let s = add(&a, &b_url, &owner_token(&b).unwrap()).await;
    let server = s["id"].as_str().unwrap().to_string();
    let me = testkit::owner(&a);
    let ws = me.call("workspaces.create", json!({ "name": "Night work", "kind": "business" })).await.unwrap();
    let ws = ws["id"].as_str().unwrap().to_string();
    let seen = me.call("transfer.waking", json!({ "workspace_id": ws })).await.unwrap();
    let w = me
        .call("servers.give", json!({ "server_id": server, "workspace_id": ws, "seen": seen["content"] }))
        .await
        .unwrap();
    let worker = w["id"].as_str().unwrap().to_string();

    // As if it went quiet right after packing: asleep there, and the file cannot be fetched.
    let ctx = b.ctx(Actor::Owner, None);
    let t = testkit::owner(&a).call("transfer.expect", json!({ "workspace_id": ws })).await.unwrap();
    ctx.call("transfer.release", json!({ "workspace_id": ws, "ticket": t["ticket"] })).await.unwrap();
    assert!(b.is_held(&ws) && a.is_held(&ws), "asleep in both, awake in neither");
    tb.abort();
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    let e = me.call("servers.take_back", json!({ "worker_id": worker, "seen": "x" })).await.unwrap_err();
    assert_eq!(e.code, chausar_kernel::Code::Unavailable, "{e:?}");
    assert!(a.is_held(&ws), "not woken here");

    let (b, b_url, _tb) = served(b).await;
    a.db().write(|tx| Ok(tx.execute("UPDATE servers SET url=? WHERE id=?", [&b_url, &server])?)).unwrap();
    let started = std::time::Instant::now();
    while state(&a, "workers", &worker) != "working" || b.is_held(&ws) {
        assert!(started.elapsed() < std::time::Duration::from_secs(30), "it was not woken there again");
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    }
    assert!(a.is_held(&ws), "awake there only");
}

#[path = "servers/reconnect.rs"]
mod reconnect;
