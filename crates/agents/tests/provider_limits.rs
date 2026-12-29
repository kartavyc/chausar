//! Real agent jobs and provider configuration, with only synthetic loopback accounts.
use axum::{
    Json, Router,
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::post,
};
use chausar_agents::Agents;
use chausar_kernel::{
    Actor, Clock, Ctx, Kernel,
    testkit::{self, eventually},
};
use chausar_providers::manage::Providers;
use serde_json::{Value, json};
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::sync::Notify;

#[derive(Clone, Default)]
struct Server {
    url: String,
    work: Arc<Mutex<Vec<String>>>,
    hold: Option<Arc<Notify>>,
}

impl Server {
    async fn start(hold: Option<Arc<Notify>>) -> Self {
        let tcp = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let s = Self { url: format!("http://{}", tcp.local_addr().unwrap()), hold, ..Default::default() };
        let app = Router::new().route("/chat/completions", post(reply)).with_state(s.clone());
        tokio::spawn(async move { axum::serve(tcp, app).await.unwrap() });
        s
    }
    fn count(&self) -> usize {
        self.work.lock().unwrap().len()
    }
    async fn add(&self, c: &Ctx, name: &str) -> String {
        let p = c
            .call(
                "providers.add",
                json!({"name":name,"base_url":self.url,"key":"test-busy","manual_model":"small"}),
            )
            .await
            .unwrap();
        assert_eq!(p["state"], "ready");
        p["id"].as_str().unwrap().to_string()
    }
    async fn replace(&self, c: &Ctx, id: &str, key: &str) {
        let p = c
            .call("providers.connect", json!({"id":id,"key":key,"base_url":self.url,"manual_model":"small"}))
            .await
            .unwrap();
        assert_eq!(p["state"], "ready");
    }
}
async fn reply(State(s): State<Server>, headers: axum::http::HeaderMap, Json(body): Json<Value>) -> Response {
    let key = headers["authorization"].to_str().unwrap();
    if key == "Bearer test-bad" {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let messages = body["messages"].to_string();
    if !messages.contains("This is a connection test.") {
        s.work.lock().unwrap().push(messages);
        if key == "Bearer test-down" {
            return StatusCode::NOT_IMPLEMENTED.into_response();
        }
        if key == "Bearer test-busy" {
            if let Some(hold) = s.hold {
                hold.notified().await;
            }
            return (
                StatusCode::TOO_MANY_REQUESTS,
                [("retry-after", "3600")],
                Json(json!({"error":{"code":"rate_limit_exceeded"}})),
            )
                .into_response();
        }
    }
    let chunk = json!({"id":"one","model":"small","choices":[{"index":0,"delta":{"role":"assistant","content":"ready"},"finish_reason":"stop"}]});
    ([("content-type", "text/event-stream")], format!("data: {chunk}\n\ndata: [DONE]\n\n")).into_response()
}
async fn start() -> (Kernel, Ctx) {
    let k = testkit::open(
        testkit::temp_home(),
        Clock::manual(Clock::System.now()),
        vec![Box::new(Providers::known(&[])), Box::new(Agents)],
    );
    k.start().await.unwrap();
    let c = testkit::owner(&k);
    (k, c)
}
async fn ask(c: &Ctx, id: &str, text: &str) -> String {
    let r = c
        .call("agents.ask", json!({"background":true,"prompt":text,"choice":{"provider_id":id}}))
        .await
        .unwrap();
    r["run_id"].as_str().unwrap().to_string()
}
async fn run(c: &Ctx, id: &str) -> Value {
    c.call("runs.get", json!({"id":id})).await.unwrap()
}
async fn until(c: &Ctx, id: &str, state: &str) -> Value {
    tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            let r = run(c, id).await;
            if r["state"] == state {
                return r;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("never reached {state}"))
}

async fn parked(k: &Kernel, key: &str, count: i64) {
    eventually("the exact number of sleeping jobs", || {
        k.db()
            .read(|db| {
                Ok(db.query_row(
                    "SELECT count(*) FROM jobs WHERE state='waiting' AND wait_for=?",
                    [key],
                    |r| r.get::<_, i64>(0),
                )? == count)
            })
            .unwrap()
    })
    .await;
}

#[tokio::test]
async fn only_the_replaced_account_and_authorized_workspace_continue_once() {
    let (k, c) = start().await;
    let old = Server::start(None).await;
    let new = Server::start(None).await;
    let a = old.add(&c, "First").await;
    let b = old.add(&c, "Second").await;
    let ws = c.call("workspaces.create", json!({"kind":"business","name":"Studio"})).await.unwrap();
    let other = k.ctx(Actor::Owner, ws["id"].as_str());
    other.call("providers.allow_work", json!({"id":a,"allowed":true})).await.unwrap();
    let first = ask(&c, &a, "First draft").await;
    let second = ask(&c, &b, "Other account").await;
    let private = ask(&other, &a, "Studio secret").await;
    let waiting = until(&c, &first, "waiting").await;
    let deadline = waiting["waiting"][0]["until"].as_i64().unwrap();
    let other_deadline = until(&c, &second, "waiting").await["waiting"][0]["until"].as_i64().unwrap();
    let private_deadline = until(&other, &private, "waiting").await["waiting"][0]["until"].as_i64().unwrap();

    c.call("providers.detect", json!({"id":a})).await.unwrap();
    c.call("providers.test", json!({"id":a})).await.unwrap();
    old.replace(&c, &a, "test-busy").await;
    assert!(c.call("providers.connect", json!({"id":a,"key":"test-bad"})).await.is_err());
    let limit = format!("provider-limit:{a}");
    k.db().write(|tx| tx.wake_jobs(&limit)).unwrap();
    parked(&k, &limit, 2).await;
    assert_eq!(run(&c, &first).await["waiting"], waiting["waiting"]);
    new.replace(&c, &a, "test-new").await;
    until(&c, &first, "done").await;
    assert_eq!(run(&c, &second).await["state"], "waiting");
    assert_eq!(run(&other, &private).await["state"], "waiting");
    assert!(new.work.lock().unwrap()[0].contains("First draft"));
    assert_eq!(old.count(), 3);
    assert!(k.now() < deadline);
    k.clock().advance(deadline.max(other_deadline).max(private_deadline) - k.now() + 1);
    eventually("the other timer", || old.count() > 3).await;
    parked(&k, &format!("provider:{a}"), 1).await;
    let review = until(&other, &private, "waiting").await;
    assert!(review["waiting"][0]["until"].is_null());
    assert_eq!(new.count(), 1);
    other.call("providers.allow_work", json!({"id":a,"allowed":true})).await.unwrap();
    until(&other, &private, "done").await;
    assert_eq!(new.count(), 2);
    assert!(new.work.lock().unwrap()[1].contains("Studio secret"));
    k.shutdown().await;
}

#[tokio::test]
async fn a_late_limit_from_the_retired_client_does_not_park_the_replacement() {
    let (k, c) = start().await;
    let release = Arc::new(Notify::new());
    let s = Server::start(Some(release.clone())).await;
    let id = s.add(&c, "Design").await;
    let job = ask(&c, &id, "Delayed draft").await;
    eventually("first attempt", || s.count() == 1).await;
    // No timer exists yet. Both clients see the same kernel clock reading.
    s.replace(&c, &id, "test-next").await;
    release.notify_one();
    let done = until(&c, &job, "done").await;
    assert_eq!(done["turn"], 2);
    assert_eq!(s.count(), 2);
    assert!(s.work.lock().unwrap()[1].contains("Delayed draft"));
    k.shutdown().await;
}

#[tokio::test]
async fn a_second_limit_and_a_plain_timer_keep_their_own_deadlines() {
    use chausar_agents::run::{
        get,
        waits::{self, WaitKind},
    };
    let (k, c) = start().await;
    let s = Server::start(None).await;
    let id = s.add(&c, "Limited").await;
    let request = c.call("agents.ask", json!({"background":true,"prompt":"Hold this"})).await.unwrap();
    let job = request["run_id"].as_str().unwrap().to_string();
    let first = until(&c, &job, "waiting").await;
    let at = first["waiting"][0]["until"].as_i64().unwrap();
    let timer = k
        .db()
        .write(|tx| {
            let run = get(tx, &job)?;
            waits::on(tx, &run, WaitKind::Time, "time:later", "Later", Some(at + 100_000))
        })
        .unwrap();
    let next = Server::start(None).await;
    // Neither a different default nor a newly selected backup gets this retry.
    let backup = Server::start(None).await;
    let b = backup.add(&c, "Backup").await;
    c.call("providers.set_default", json!({"id":b})).await.unwrap();
    c.call("providers.set_fallback", json!({"providers":[{"id":b}]})).await.unwrap();
    // The address alone changes. Its probe works, but the new client also limits work.
    next.replace(&c, &id, "test-busy").await;
    eventually("one retry", || next.count() == 1).await;
    let again = until(&c, &job, "waiting").await;
    let waits = again["waiting"].as_array().unwrap();
    assert_eq!(waits.len(), 2);
    assert!(waits.iter().any(|w| w["id"] == timer));
    assert!(waits.iter().any(|w| w["kind"] == "provider" && w["id"] != first["waiting"][0]["id"]));
    c.call("providers.test", json!({"id":id})).await.unwrap();
    next.replace(&c, &id, "test-busy").await;
    k.db().write(|tx| tx.wake_jobs(&format!("provider-limit:{id}"))).unwrap();
    parked(&k, &format!("provider-limit:{id}"), 1).await;
    assert_eq!(run(&c, &job).await["waiting"], again["waiting"]);
    assert_eq!(next.count(), 1);
    assert_eq!(backup.count(), 0);
    k.shutdown().await;
}

#[tokio::test]
async fn replacement_does_not_shortcut_an_outage_or_replay_stopped_work() {
    let (k, c) = start().await;
    let s = Server::start(None).await;
    let a = s.add(&c, "Server").await;
    let stopped = ask(&c, &a, "Cancel me").await;
    until(&c, &stopped, "waiting").await;
    c.call("runs.stop", json!({"id":stopped})).await.unwrap();
    s.replace(&c, &a, "test-down").await;
    let run_id = ask(&c, &a, "After the outage").await;
    let outage = until(&c, &run_id, "waiting").await;
    let at = outage["waiting"][0]["until"].as_i64().unwrap();
    s.replace(&c, &a, "test-next").await;
    assert_eq!(run(&c, &run_id).await["waiting"], outage["waiting"]);
    assert_eq!(s.count(), 2);
    k.clock().advance(at - k.now() + 1);
    until(&c, &run_id, "done").await;
    assert_eq!(s.count(), 3);
    assert_eq!(run(&c, &stopped).await["state"], "stopped");
    k.shutdown().await;
}

#[tokio::test]
async fn reconnecting_after_a_restart_does_not_erase_the_original_limit() {
    let (k, c) = start().await;
    let s = Server::start(None).await;
    let id = s.add(&c, "Primary").await;
    let job = ask(&c, &id, "Keep this private").await;
    let first = until(&c, &job, "waiting").await;
    let key = format!("provider-limit:{id}");
    parked(&k, &key, 1).await;
    let home = k.home().clone();
    let clock = k.clock().clone();
    k.shutdown().await;
    drop((k, c));

    let k = testkit::open(home, clock, vec![Box::new(Providers::known(&[])), Box::new(Agents)]);
    k.start().await.unwrap();
    let c = testkit::owner(&k);
    c.call("providers.disconnect", json!({"id":id})).await.unwrap();
    s.replace(&c, &id, "test-busy").await;
    k.db().write(|tx| tx.wake_jobs(&key)).unwrap();
    parked(&k, &key, 1).await;
    assert_eq!(run(&c, &job).await["waiting"], first["waiting"]);
    assert_eq!(s.count(), 1);
    k.shutdown().await;
}

#[tokio::test]
async fn an_agents_backup_survives_restart_detection_and_a_failed_primary_trial() {
    let (k, c) = start().await;
    let primary = Server::start(None).await;
    let backup = Server::start(None).await;
    let a = primary.add(&c, "Primary").await;
    let b = backup.add(&c, "Backup").await;
    backup.replace(&c, &b, "test-ok").await;
    let agent = c
        .call(
            "agents.create",
            json!({
                "name":"Fixture desk", "provider_id":a, "model":"small", "fallbacks":[{"provider_id":b}],
            }),
        )
        .await
        .unwrap();
    let chat = c.call("conversations.create", json!({"agent_ids":[agent["id"]]})).await.unwrap();
    let id = chat["id"].as_str().unwrap();
    let reply = |c: Ctx, text: &'static str| async move {
        let sent = c.call("messages.send", json!({"conversation_id":id,"text":text})).await.unwrap();
        until(&c, sent["run_id"].as_str().unwrap(), "done").await
    };
    assert_eq!(reply(c.clone(), "First").await["choice"]["provider_id"], b);
    assert_eq!(primary.count(), 1);
    let home = k.home().clone();
    let clock = k.clock().clone();
    k.shutdown().await;
    drop((k, c));
    let k = testkit::open(home, clock, vec![Box::new(Providers::known(&[])), Box::new(Agents)]);
    k.start().await.unwrap();
    let c = testkit::owner(&k);
    c.call("providers.detect", json!({"id":a})).await.unwrap();
    c.call("providers.test", json!({"id":a})).await.unwrap();
    assert_eq!(reply(c.clone(), "Still limited").await["choice"]["provider_id"], b);
    assert_eq!(
        c.call("agents.get", json!({"id":agent["id"]})).await.unwrap()["fallback_ai"]["provider_id"],
        b
    );
    assert_eq!(primary.count(), 1);

    k.clock().advance(3601 * 1000);
    let trial = reply(c.clone(), "Primary is still limiting").await;
    assert_eq!(trial["choice"]["provider_id"], b);
    assert_eq!(trial["turn"], 2);
    assert_eq!(primary.count(), 2);
    assert_eq!(reply(c.clone(), "Keep using the backup").await["choice"]["provider_id"], b);
    assert_eq!(primary.count(), 2);

    primary.replace(&c, &a, "test-ok").await;
    assert_eq!(reply(c.clone(), "A connection test is not work").await["choice"]["provider_id"], b);
    k.clock().advance(3601 * 1000);
    assert_eq!(reply(c.clone(), "The primary really answered").await["choice"]["provider_id"], a);
    assert_eq!(reply(c.clone(), "Stay on the primary").await["choice"]["provider_id"], a);
    assert_eq!(primary.count(), 4);
    assert_eq!(backup.count(), 5);
    let ended = c.call("agents.get", json!({"id":agent["id"]})).await.unwrap();
    assert_eq!(ended["provider_id"], a);
    assert!(ended["fallback_ai"].is_null());
    k.shutdown().await;
}

/// A named key goes for good, or only loses this workspace, while its answer is still on the way.
#[tokio::test(flavor = "multi_thread")]
async fn a_named_account_taken_away_mid_answer_hands_over_only_to_a_listed_backup() {
    let held = Server::start(Some(Arc::default())).await;
    let (k, c) = start().await;
    let spare = c
        .call(
            "providers.add",
            json!({"name":"Spare","base_url":held.url,"key":"test-ok","manual_model":"small"}),
        )
        .await
        .unwrap()["id"]
        .clone();
    let (gone, shut) = (held.add(&c, "Studio").await, held.add(&c, "Office").await);

    // Nobody listed a backup: it stays with the account that was picked, and waits.
    let kept = ask(&c, &shut, "Count the open orders.").await;
    eventually("the first answer to be on its way", || held.count() == 1).await;
    c.call("providers.allow_work", json!({"id":shut,"allowed":false})).await.unwrap();
    let r = until(&c, &kept, "waiting").await;
    assert_eq!(r["waiting"][0]["key"], format!("provider:{shut}"));
    assert_eq!(held.count(), 1);

    let lone = ask(&c, &gone, "Count the late orders.").await;
    eventually("the second answer to be on its way", || held.count() == 2).await;
    c.call("providers.set_fallback", json!({"providers":[{"id":spare}]})).await.unwrap();
    c.call("providers.remove", json!({"id":gone})).await.unwrap();
    let r = until(&c, &lone, "done").await;
    assert_eq!((&r["result"], &r["choice"]["provider_id"]), (&json!("ready"), &spare));
    assert_eq!(held.count(), 3, "asked once of each account");
    assert_eq!(run(&c, &kept).await["state"], "waiting");
    k.shutdown().await;
}

#[path = "provider_limits/reply_recovery.rs"]
mod reply_recovery;
