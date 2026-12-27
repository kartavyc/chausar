//! What sets workflows off: web calls, the clock and events.

mod common;
use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::Request;
use chausar_kernel::{DAY, HOUR, testkit};
use chausar_server::Routes;
use common::*;
use hmac::{Hmac, KeyInit, Mac};
use serde_json::{Value, json};
use tower::ServiceExt;

async fn post(app: &Router, path: &str, headers: &[(&str, String)], body: &str) -> (u16, Value) {
    let mut r = Request::post(path).header("content-type", "application/json");
    for (n, v) in headers {
        r = r.header(*n, v);
    }
    let r = app.clone().oneshot(r.body(Body::from(body.to_string())).unwrap()).await.unwrap();
    let code = r.status().as_u16();
    (code, serde_json::from_slice(&to_bytes(r.into_body(), 1 << 20).await.unwrap()).unwrap_or_default())
}
fn runs(b: &Bench) -> Vec<String> {
    b.sql("SELECT input FROM workflow_runs ORDER BY rowid")
}

#[tokio::test(flavor = "multi_thread")]
async fn the_same_web_call_twice_starts_one_run() {
    let b = Bench::new().await;
    let def = json!({"nodes": [node("hook", "trigger", json!({"on": "webhook"})), tool("put", "shop.put", json!({"text": "{{ trigger.body.n }}"}))], "edges": lines("hook>put")});
    let w = b.op("workflows.save", json!({"title": "Orders", "definition": def})).await;
    // The address and the secret are there before it is live, so the other side can be set up.
    let hook = b.op("workflows.hook_secret", json!({"workflow_id": w["id"], "node_id": "hook"})).await;
    let (path, secret) =
        (hook["path"].as_str().unwrap().to_string(), hook["secret"].as_str().unwrap().to_string());
    let app = chausar_workflows::Hooks.routes(&b.k);
    let bearer = ("authorization", format!("Bearer {secret}"));
    assert_eq!(post(&app, &path, std::slice::from_ref(&bearer), "{}").await.0, 404, "not live yet");
    b.op("workflows.publish", json!({"id": w["id"]})).await;
    assert_eq!(
        b.op("workflows.hook_secret", json!({"workflow_id": w["id"], "node_id": "hook"})).await,
        hook,
        "publishing keeps the address"
    );
    assert_eq!(post(&app, &path, &[], "{}").await.0, 401);
    let call = [bearer.clone(), ("idempotency-key", "order-7".into())];
    let (code, first) = post(&app, &path, &call, r#"{"n": 7}"#).await;
    assert_eq!(code, 202);
    assert_eq!(post(&app, &path, &call, r#"{"n": 7}"#).await, (200, json!({"ok": true, "duplicate": true})));
    b.until(first["run_id"].as_str().unwrap(), &["done"]).await;
    assert_eq!(b.w.done(), ["put 7"]);
    // The proof of who is calling is not shown to the workflow.
    assert!(!runs(&b)[0].contains(&secret));
    // Many at once, all the same.
    let call = [bearer.clone(), ("idempotency-key", "order-8".into())];
    let all = futures::future::join_all((0..10).map(|_| post(&app, &path, &call, r#"{"n": 8}"#))).await;
    assert_eq!(all.iter().filter(|r| r.0 == 202).count(), 1, "{all:?}");
    assert_eq!(runs(&b).len(), 2);
    // Paused, nobody is at home.
    b.op("workflows.pause", json!({"id": w["id"]})).await;
    assert_eq!(post(&app, &path, &[bearer], "{}").await.0, 404);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_signed_call_cannot_be_replayed() {
    let b = Bench::new().await;
    let def = json!({"nodes": [node("hook", "trigger", json!({"on": "webhook", "check": "signature"})), node("end", "end", json!({}))], "edges": lines("hook>end")});
    let id = b.live(def).await;
    let hook = b.op("workflows.hook_secret", json!({"workflow_id": id, "node_id": "hook"})).await;
    let path = hook["path"].as_str().unwrap();
    let app = chausar_workflows::Hooks.routes(&b.k);
    let sign = |t: i64, body: &str| {
        let mut m =
            Hmac::<sha2::Sha256>::new_from_slice(hook["secret"].as_str().unwrap().as_bytes()).unwrap();
        m.update(format!("{t}.{body}").as_bytes());
        ("x-chausar-signature", format!("t={t},v1={}", hex::encode(m.finalize().into_bytes())))
    };
    let now = b.k.now() / 1000;
    let good = sign(now, "{}");
    assert_eq!(post(&app, path, std::slice::from_ref(&good), "{}").await.0, 202);
    // The same signature under another delivery name is still the same call.
    assert_eq!(post(&app, path, &[good.clone(), ("idempotency-key", "other".into())], "{}").await.0, 200);
    assert_eq!(post(&app, path, &[good], r#"{"a":1}"#).await.0, 401, "other words, old signature");
    assert_eq!(post(&app, path, &[sign(now - 3600, "{}")], "{}").await.0, 401, "an old recording");
    assert_eq!(runs(&b).len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn missed_times_are_made_up_as_agreed() {
    for (policy, want) in [("once", 1), ("skip", 0), ("each", 3)] {
        let b = Bench::new().await;
        // 10:00 on a Monday in Kolkata; due at 18:00 every day.
        b.live(json!({"nodes": [node("clock", "trigger", json!({"on": "schedule", "schedule": {"cron": "0 18 * * *"}, "catch_up": policy})), node("end", "end", json!({}))], "edges": lines("clock>end")})).await;
        // Closed for three evenings, opened again on Thursday morning.
        let k = crash(&b.k, &b.w).await;
        let home = testkit::power_cut(&k).home(&k).await;
        let k =
            testkit::open(home, chausar_kernel::Clock::manual(testkit::START + 3 * DAY), modules(&b.w, 1));
        k.start().await.unwrap();
        testkit::eventually("the next time", || {
            sql(&k, "SELECT next_at FROM workflow_triggers")
                == [(testkit::START + 3 * DAY + 8 * HOUR).to_string()]
        })
        .await;
        let inputs = sql(&k, "SELECT input FROM workflow_runs ORDER BY rowid");
        assert_eq!(inputs.len(), want, "{policy}: {inputs:?}");
        if policy == "once" {
            let i: Value = serde_json::from_str(&inputs[0]).unwrap();
            assert_eq!(
                (i["missed"].clone(), i["scheduled_for"].clone()),
                (json!(3), json!("2026-01-07T18:00:00+05:30"))
            );
        }
        // And on time from then on, once.
        k.clock().advance(8 * HOUR + 1000);
        testkit::eventually("the evening run", || sql(&k, "SELECT id FROM workflow_runs").len() == want + 1)
            .await;
        k.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_event_starts_a_run_once_and_not_from_its_own_doing() {
    let b = Bench::new().await;
    let ws = testkit::first_workspace(&b.k);
    b.live(json!({"nodes": [node("news", "trigger", json!({"on": "event", "topic": "workspaces", "event": "updated"})), tool("put", "shop.put", json!({"text": "seen"}))], "edges": lines("news>put")})).await;
    b.op("workspaces.update", json!({"id": ws, "name": "One"})).await;
    testkit::eventually("a run", || b.w.done().len() == 1).await;
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert_eq!(runs(&b).len(), 1);
    // A crash right after the event does not lose it, and does not count it twice.
    let k = crash(&b.k, &b.w).await;
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert_eq!(sql(&k, "SELECT id FROM workflow_runs").len(), 1);
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_clock_change_moves_schedules() {
    let b = Bench::new().await;
    let ws = testkit::first_workspace(&b.k);
    b.op("workspaces.update", json!({"id": ws, "timezone": "Europe/Berlin"})).await;
    b.live(json!({"nodes": [node("clock", "trigger", json!({"on": "schedule", "schedule": {"cron": "30 2 * * *"}})), node("end", "end", json!({}))], "edges": lines("clock>end")})).await;
    // 2026-03-29: the clock jumps from 02:00 to 03:00, so 02:30 does not exist that night.
    let at = |s: &str| chrono::DateTime::parse_from_rfc3339(s).unwrap().timestamp_millis();
    let w = b.op("routines.schedule_preview", json!({"cron": "30 2 * * *"})).await;
    assert_eq!(w["timezone"], "Europe/Berlin");
    b.set_clock(at("2026-03-28T12:00:00+01:00"));
    testkit::eventually("the made up run", || runs(&b).len() == 1).await;
    b.set_clock(at("2026-03-29T12:00:00+02:00"));
    testkit::eventually("that night's run", || runs(&b).len() == 2).await;
    b.set_clock(at("2026-03-30T02:31:00+02:00"));
    testkit::eventually("the next night's run", || runs(&b).len() == 3).await;
    let for_: Vec<Value> =
        runs(&b).iter().map(|r| serde_json::from_str::<Value>(r).unwrap()["scheduled_for"].clone()).collect();
    assert_eq!(for_[1], "2026-03-29T03:00:00+02:00", "the first moment after the gap");
    assert_eq!(for_[2], "2026-03-30T02:30:00+02:00");
    // 2026-10-25: 02:30 happens twice and counts once.
    b.set_clock(at("2026-10-24T12:00:00+02:00"));
    testkit::eventually("summer", || runs(&b).len() == 4).await;
    b.set_clock(at("2026-10-25T02:31:00+02:00"));
    testkit::eventually("the first 02:30", || runs(&b).len() == 5).await;
    b.set_clock(at("2026-10-25T02:31:00+01:00"));
    tokio::time::sleep(std::time::Duration::from_millis(1300)).await;
    assert_eq!(runs(&b).len(), 5, "not again in the second 02:30");
}

#[tokio::test(flavor = "multi_thread")]
async fn unmatched_calls_neither_start_work_nor_spend_the_delivery_id() {
    let b = Bench::new().await;
    let def = json!({"nodes":[node("inbound","trigger",json!({"on":"webhook","only":[{"path":"type","equals":"sale"},{"path":"data.city","equals":"Pune"}]})),node("done","end",json!({}))],"edges":lines("inbound>done")});
    let id = b.live(def).await;
    let hook = b.op("workflows.hook_secret", json!({"workflow_id":id,"node_id":"inbound"})).await;
    let app = chausar_workflows::Hooks.routes(&b.k);
    let path = hook["path"].as_str().unwrap();
    let headers = [
        ("x-chausar-secret", hook["secret"].as_str().unwrap().into()),
        ("webhook-id", "charge-31".into()),
        ("x-api-key", "not-for-the-run".into()),
    ];
    assert_eq!(post(&app, path, &[], "{}").await.0, 401);
    for invalid in [
        json!({}),
        json!({"type":"sale","data":{"city":true}}),
        json!({"type":"sale","data":{"city":"pune"}}),
        json!({"fields":{"type":"sale"},"data":{"city":"Pune"}}),
    ] {
        assert_eq!(
            post(&app, path, &headers, &invalid.to_string()).await,
            (200, json!({"ok":true,"filtered":true}))
        );
    }
    assert!(runs(&b).is_empty());
    let body = r#"{"type":"sale","data":{"city":"Pune"}}"#;
    assert_eq!(post(&app, path, &headers, body).await.0, 202);
    assert_eq!(post(&app, path, &headers, body).await.1["duplicate"], true);
    assert_eq!(runs(&b).len(), 1);
    assert!(!runs(&b)[0].contains("not-for-the-run"));
    b.op("workflows.hook_secret", json!({"workflow_id":id,"node_id":"inbound","renew":true})).await;
    assert_eq!(post(&app, path, &headers, body).await.0, 401);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_team_post_does_not_start_a_workflow_even_on_the_whole_messages_topic() {
    let b = Bench::new().await;
    let ws = testkit::first_workspace(&b.k);
    b.live(json!({"nodes": [node("news","trigger",json!({"on":"event","topic":"messages"})),tool("put","shop.put",json!({"text":"seen"}))],"edges":lines("news>put")})).await;
    b.k.db()
        .write(|tx| {
            tx.emit(chausar_kernel::NewEvent::new(
                &ws,
                "messages",
                "created",
                "msg_post",
                json!({"team_post":true}),
            ))?;
            tx.emit(chausar_kernel::NewEvent::new(&ws, "messages", "created", "msg_ask", json!({})))?;
            Ok(())
        })
        .unwrap();
    testkit::eventually("the ordinary message", || runs(&b).iter().any(|s| s.contains("msg_ask"))).await;
    assert_eq!(runs(&b).len(), 1);
}
