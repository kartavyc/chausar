//! What sets workflows off: web calls, the clock and events.

mod common;
use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::Request;
use chausar_kernel::{Actor, Autonomy, Code, DAY, HOUR, Role, Secret, testkit};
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
    let hooks = b.op("workflows.hooks", json!({"workflow_id": w["id"]})).await;
    assert_eq!(hooks[0]["path"], path, "publishing keeps the address");
    assert_eq!(hooks[0]["configured"], true);
    assert!(!hooks.to_string().contains(&secret));
    assert_eq!(
        b.owner()
            .call("workflows.hook_secret", json!({"workflow_id": w["id"], "node_id": "hook"}))
            .await
            .err()
            .unwrap()
            .code,
        Code::Conflict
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
async fn only_one_owner_setup_or_reviewed_replacement_can_win() {
    let b = Bench::new().await;
    let id = b.live(json!({"nodes":[node("in","trigger",json!({"on":"webhook"})),node("end","end",json!({}))],"edges":lines("in>end")})).await;
    let op = "workflows.hook_secret";
    let setup = json!({"workflow_id":id,"node_id":"in"});
    let owner = b.owner();
    let workflow = b.owner().with_actor(Actor::Workflow {
        workflow_id: id.clone(),
        run_id: "run_test".into(),
        step: None,
        reach: None,
    });
    let agent = testkit::agent(&b.k, "agt_x");
    for level in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        b.w.levels.lock().unwrap().insert("agt_x".into(), level);
        for caller in [&agent, &workflow] {
            assert_eq!(caller.call(op, setup.clone()).await.err().unwrap().code, Code::Denied);
            assert_eq!(
                caller.call("tools.call", json!({"name":op,"input":setup})).await.err().unwrap().code,
                Code::Denied
            );
        }
    }
    for role in [Role::Viewer, Role::Member] {
        let person = b.owner().with_actor(Actor::Person { role, device_id: "phone".into() });
        assert_eq!(person.call(op, setup.clone()).await.err().unwrap().code, Code::Denied);
    }
    let system = b.owner().with_actor(Actor::System { name: "test".into() });
    assert_eq!(system.call(op, setup.clone()).await.err().unwrap().code, Code::Denied);
    let race = async |input: Value| {
        let (a, b) = tokio::join!(owner.call(op, input.clone()), owner.call(op, input));
        match (a, b) {
            (Ok(reply), Err(e)) | (Err(e), Ok(reply)) if e.code == Code::Conflict => reply,
            _ => panic!("exactly one request should succeed"),
        }
    };
    let first = race(setup.clone()).await;
    let original = first["secret"].as_str().unwrap();
    let mut replacement = setup.clone();
    replacement["renew"] = json!(true);
    assert_eq!(owner.call(op, replacement.clone()).await.err().unwrap().code, Code::Conflict);
    let mut implicit = setup.clone();
    implicit["secret"] = json!(uuid::Uuid::new_v4().simple().to_string());
    assert!(b.k.ops().get(op).unwrap().shown(&owner, &implicit).await.is_empty());
    assert_eq!(owner.call(op, implicit).await.err().unwrap().code, Code::Conflict);
    let before = b.op("workflows.get", json!({"id":id})).await;
    replacement["revision"] = before["revision"].clone();
    b.op("workflows.save", json!({"id":id,"title":"Renamed","revision":before["revision"]})).await;
    assert_eq!(owner.call(op, replacement.clone()).await.err().unwrap().code, Code::Conflict);
    let app = chausar_workflows::Hooks.routes(&b.k);
    let path = first["path"].as_str().unwrap();
    let headers = [("x-chausar-secret", original.into())];
    assert_eq!(post(&app, path, &headers, "{}").await.0, 202);
    replacement["revision"] = b.op("workflows.get", json!({"id":id})).await["revision"].clone();
    assert_eq!(agent.call(op, replacement.clone()).await.err().unwrap().code, Code::Denied);
    let second = race(replacement).await;
    let next = second["secret"].as_str().unwrap();
    assert!(original != next);
    assert_eq!(second["path"], path);
    assert_eq!(post(&app, path, &headers, "{}").await.0, 401);
    assert_eq!(post(&app, path, &[("x-chausar-secret", next.into())], "{}").await.0, 202);
    let err = owner.call(op, setup).await.err().unwrap();
    assert_eq!(err.code, Code::Conflict);
    for result in [
        format!("{err:?}"),
        agent.call("workflows.get", json!({"id":id})).await.unwrap().to_string(),
        agent.call("workflows.hooks", json!({})).await.unwrap().to_string(),
        b.op("activity.list", json!({})).await.to_string(),
        runs(&b).join(""),
    ] {
        assert!(!result.contains(original) && !result.contains(next));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn existing_vault_keys_keep_verifying_and_supplied_replacements_are_never_echoed() {
    let b = Bench::new().await;
    let id = b.live(json!({"nodes":[node("in","trigger",json!({"on":"webhook","check":"body_signature"})),node("end","end",json!({}))],"edges":lines("in>end")})).await;
    let hook = &b.op("workflows.hooks", json!({"workflow_id":id})).await[0];
    let path = hook["path"].as_str().unwrap();
    let old = Secret::new(uuid::Uuid::new_v4().simple().to_string());
    let name = format!("hook:{}:secret", hook["id"].as_str().unwrap());
    b.k.db().write(|tx| b.k.vault().put(tx, &name, &old)).unwrap();
    let view = b.op("workflows.get", json!({"id":id})).await;
    assert_eq!(view["hooks"][0]["configured"], true);
    let op = "workflows.hook_secret";
    let setup = json!({"workflow_id":id,"node_id":"in"});
    assert_eq!(b.owner().call(op, setup.clone()).await.err().unwrap().code, Code::Conflict);
    let app = chausar_workflows::Hooks.routes(&b.k);
    let sign = |key: &Secret| {
        let mut mac = Hmac::<sha2::Sha256>::new_from_slice(key.expose().as_bytes()).unwrap();
        mac.update(b"{}");
        [("x-hub-signature-256", format!("sha256={}", hex::encode(mac.finalize().into_bytes())))]
    };
    assert_eq!(post(&app, path, &sign(&old), "{}").await.0, 202);
    let new = Secret::new(uuid::Uuid::new_v4().simple().to_string());
    let response = b
        .owner()
        .call(
            op,
            json!({
                "workflow_id": id, "node_id": "in", "renew": true,
                "revision": view["revision"], "secret": new.expose()
            }),
        )
        .await
        .unwrap();
    assert!(response.get("secret").is_none());
    assert_eq!(post(&app, path, &sign(&old), "{}").await.0, 401);
    assert_eq!(post(&app, path, &sign(&new), "{}").await.0, 202);
    assert!(b.owner().call(op, setup).await.is_err());
    let activity = b.op("activity.list", json!({})).await.to_string();
    assert!(!activity.contains(new.expose()) && !activity.contains(old.expose()));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_webhook_draft_can_be_set_up_without_replacing_the_live_schedule() {
    let b = Bench::new().await;
    let definition = |config| {
        json!({
            "nodes": [node("start", "trigger", config), node("done", "end", json!({}))],
            "edges": lines("start>done")
        })
    };
    let id = b.live(definition(json!({"on":"schedule","schedule":{"every":"1h"}}))).await;
    b.k.clock().advance(HOUR + 1000);
    testkit::eventually("a scheduled run", || !runs(&b).is_empty()).await;
    let before = b.op("workflows.get", json!({"id":id})).await;
    assert!(before["next_at"].is_number());
    b.op("workflows.save", json!({"id":id,"definition":definition(json!({"on":"webhook"}))})).await;
    let reply = b.op("workflows.hook_secret", json!({"workflow_id":id,"node_id":"start"})).await;
    let view = b.op("workflows.get", json!({"id":id})).await;
    assert_eq!(view["next_at"], before["next_at"]);
    assert_eq!(view["hooks"][0]["path"], reply["path"]);
    assert_eq!(view["hooks"][0]["configured"], true);
    assert_eq!(view["hooks"][0]["enabled"], false);
    let app = chausar_workflows::Hooks.routes(&b.k);
    let path = reply["path"].as_str().unwrap();
    let headers = [("x-chausar-secret", reply["secret"].as_str().unwrap().into())];
    assert_eq!(post(&app, path, &headers, "{}").await.0, 404);
    b.op("workflows.publish", json!({"id":id})).await;
    let active = b.op("workflows.get", json!({"id":id})).await;
    assert_eq!(active["hooks"][0]["enabled"], true);
    assert!(active["hooks"][0]["last_at"].is_null());
    assert_eq!(post(&app, path, &headers, "{}").await.0, 202);
    let delivered = b.op("workflows.get", json!({"id":id})).await;
    assert!(delivered["hooks"][0]["last_at"].is_number());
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
    let view = b.op("workflows.get", json!({"id": id})).await;
    let rotated = b
        .op(
            "workflows.hook_secret",
            json!({"workflow_id":id,"node_id":"inbound","renew":true, "revision":view["revision"]}),
        )
        .await;
    assert_eq!(rotated["path"], path);
    let new_headers = [
        ("x-chausar-secret", rotated["secret"].as_str().unwrap().into()),
        ("webhook-id", "charge-31".into()),
    ];
    assert_eq!(post(&app, path, &new_headers, body).await.1["duplicate"], true);
    assert_eq!(runs(&b).len(), 1);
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

#[tokio::test]
async fn a_workspace_pause_refuses_authenticated_webhooks_without_reserving_the_delivery() {
    let b = Bench::new().await;
    let def = json!({"nodes":[node("in","trigger",json!({"on":"webhook"})),node("end","end",json!({}))],"edges":lines("in>end")});
    let workflow = b.op("workflows.save", json!({"title":"Orders","definition":def})).await;
    let hook = b.op("workflows.hook_secret", json!({"workflow_id":workflow["id"],"node_id":"in"})).await;
    b.op("workflows.publish", json!({"id":workflow["id"]})).await;
    let path = hook["path"].as_str().unwrap();
    let app = chausar_workflows::Hooks.routes(&b.k);
    let headers = [
        ("authorization", format!("Bearer {}", hook["secret"].as_str().unwrap())),
        ("idempotency-key", "order-9".into()),
    ];
    let review = b.op("workspaces.pause_status", json!({})).await;
    let paused = b.op("workspaces.set_paused", json!({"revision":review["revision"],"paused":true})).await;
    assert_eq!(post(&app, path, &[], "{}").await.0, 401);
    assert_eq!(
        post(&app, path, &headers, "{}").await,
        (409, json!({"ok":false,"accepted":false,"paused":true}))
    );
    b.op("workspaces.set_paused", json!({"revision":paused["revision"],"paused":false})).await;
    assert!(runs(&b).is_empty());
    assert_eq!(post(&app, path, &headers, "{}").await.0, 202);
    assert_eq!(runs(&b).len(), 1);
}

#[tokio::test]
async fn a_draft_in_the_routines_list_does_not_borrow_a_schedules_status() {
    let b = Bench::new().await;
    let start = "incoming_event";
    let id = b
        .live(json!({
            "nodes": [node(start, "trigger", json!({"on":"schedule","schedule":{"every":"1h"}})),
                      node("done", "end", json!({}))],
            "edges": lines("incoming_event>done")
        }))
        .await;
    let before = b.op("workflows.get", json!({"id": id})).await;
    assert!(before["next_at"].is_number());
    let definition = json!({
        "nodes": [node(start, "trigger", json!({"on":"webhook","check":"signature"})),
                  node("respond", "agent", json!({"agent_id":"agt_demo","prompt":"Read the enquiry.",
                        "context":"{{ trigger.body }}"}))],
        "edges": lines("incoming_event>respond")
    });
    b.op("workflows.save", json!({"id":id,"definition":definition})).await;
    let setup = b.op("workflows.hook_secret", json!({"workflow_id":id,"node_id":start})).await;
    let rows = b.op("routines.webhooks", json!({})).await;
    assert_eq!(rows[0]["id"], id);
    assert_eq!(rows[0]["path"], setup["path"]);
    assert_eq!(rows[0]["configured"], true);
    assert_eq!(rows[0]["enabled"], false);
    assert!(rows[0]["last_at"].is_null());
    let after = b.op("workflows.get", json!({"id":id})).await;
    assert_eq!(after["next_at"], before["next_at"]);
}

#[tokio::test]
async fn pausing_an_old_webhook_cannot_stop_the_schedule_that_replaced_it() {
    let b = Bench::new().await;
    let definition = |config| {
        json!({
            "nodes": [node("start", "trigger", config), node("done", "end", json!({}))],
            "edges": lines("start>done")
        })
    };
    let id = b.live(definition(json!({"on":"webhook"}))).await;
    let old = b.op("workflows.get", json!({"id":id})).await;
    let schedule = definition(json!({"on":"schedule","schedule":{"every":"1h"}}));
    b.op("workflows.save", json!({"id":id,"definition":schedule})).await;
    let new = b.op("workflows.publish", json!({"id":id})).await;
    let stale = json!({"id":id,"revision":old["revision"]});
    let err = b.owner().call("workflows.pause", stale).await.unwrap_err();
    assert_eq!(err.code, Code::Conflict);
    let live = b.op("workflows.get", json!({"id":id})).await;
    assert_eq!(live["state"], "live");
    assert!(live["next_at"].is_number());
    let current = json!({"id":id,"revision":new["revision"]});
    let paused = b.op("workflows.pause", current.clone()).await;
    assert_eq!(paused["state"], "paused");
    assert_eq!(b.op("workflows.pause", current).await, paused);
}
