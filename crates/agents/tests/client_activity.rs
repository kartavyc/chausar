//! No sockets, OS input or real providers. Exercise the pairing handler and
//! authenticate its result before originating work from each fictional client.
mod common;
use axum::{
    Json,
    extract::{ConnectInfo, State},
};
use chausar_kernel::{Actor, Autonomy, Clock, Ctx, DAY, MINUTE, Reach, Role, testkit};
use chausar_providers::runtime::TurnEvent;
use chausar_providers::testkit::{Scripted, Step, answer, call};
use chausar_server::{App, ConnectionGuard, Gate, ServerModule, devices, guard::RateLimit};
use common::*;
use serde_json::{Value, json};
use std::sync::Arc;

const REPORT: &str = "computer.client_activity";

async fn desk(previous: Option<Desk>) -> Desk {
    let (home, clock, brain, world) = match previous {
        Some(Desk { k, home, clock, brain, world }) => {
            k.shutdown().await;
            (home, clock, brain, world)
        }
        None => (
            testkit::temp_home(),
            Clock::manual(testkit::START),
            Scripted::echo(),
            Arc::new(World::default()),
        ),
    };
    let mut all = modules(&brain, &world);
    all.push(Box::new(ServerModule::default()));
    let k = testkit::open(home.clone(), clock.clone(), all);
    k.start().await.unwrap();
    Desk { k, home, clock, brain, world }
}

async fn pair(d: &Desk, role: &str, name: Option<&str>) -> (String, Ctx, ConnectionGuard) {
    let invite = d.ok("devices.pair_start", json!({"role":role,"name":name})).await;
    let gate = Arc::new(devices::DeviceGate { owner: "synthetic-host".into() });
    let app = App { k: d.k.clone(), gate: gate.clone() };
    let req = devices::PairRequest {
        code: text(&invite, "code"),
        name: Some("Spoofed host".into()),
        platform: Some("/private/platform".into()),
        revision: None,
        panel_protocol: None,
    };
    let Json(joined) = devices::pair(
        State((app, Arc::new(RateLimit::pairing()))),
        ConnectInfo("127.0.0.1:1234".parse().unwrap()),
        Default::default(),
        Json(req),
    )
    .await
    .map_err(|e| e.0)
    .unwrap();
    let auth = gate.admit(&d.k, joined["ok"]["token"].as_str().unwrap()).unwrap();
    let id = auth.device.unwrap();
    let connection = ConnectionGuard::track(&d.k, &id, Some(&auth.actor)).unwrap();
    (id.clone(), d.owner().with_actor(auth.actor).with_device(Some(&id), true), connection)
}

async fn send(c: &Ctx, chat: &str) -> String {
    text(
        &c.call("messages.send", json!({"conversation_id":chat,"text":"Private prompt"})).await.unwrap(),
        "run_id",
    )
}

fn client<'a>(report: &'a Value, device: &str) -> &'a Value {
    report["clients"].as_array().unwrap().iter().find(|d| d["device_id"] == device).unwrap()
}

async fn file_request(d: &Desk, c: &Ctx, agent: &str) -> (String, Value) {
    let chat = id(&d.ok("conversations.create", json!({"agent_ids":[agent]})).await);
    d.brain.then([
        call("messages.ask", json!({"question":"Private reason","file_name":"private-sample.txt"})),
        answer("Private answer"),
    ]);
    let run = send(c, &chat).await;
    d.until(&run, "waiting").await;
    let messages = d.ok("messages.list", json!({"conversation_id":chat})).await;
    let (message, part) = messages
        .as_array()
        .unwrap()
        .iter()
        .find_map(|m| {
            m["parts"]
                .as_array()?
                .iter()
                .find(|p| p["id"].as_str().is_some_and(|id| id.starts_with("lfr_")))
                .map(|p| (m, p))
        })
        .unwrap();
    (run, json!({"id":part["id"],"conversation_id":chat,"message_id":message["id"]}))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn two_clients_real_work_restart_scope_and_privacy() {
    let d = desk(None).await;
    let (a, first, first_link) = pair(&d, "member", Some("East desk")).await;
    let (b, second, second_link) = pair(&d, "member", None).await;
    let lead = id(&d.lead().await);
    let helper = d.agent("Paper samples").await;
    let (r, request) = file_request(&d, &first, &helper).await;
    d.brain.then([Step::Hang]);
    let working = send(&second, &d.chat().await).await;
    d.until(&working, "working").await;
    let report = d.ok(REPORT, json!({})).await;
    assert_eq!(report["clients"].as_array().unwrap().len(), 2);
    let one = client(&report, &a);
    let two = client(&report, &b);
    assert_eq!(one["invitation"], "East desk");
    assert_eq!(two["invitation"], Value::Null);
    assert_eq!(one["connected"], true);
    assert_eq!(two["connected"], true);
    assert_eq!(
        one["work"],
        json!([{"agent_id":helper,"state":"waiting","file":"requested","updated_at":testkit::START}])
    );
    assert_eq!(
        two["work"],
        json!([{"agent_id":lead,"state":"active","file":null,"updated_at":testkit::START}])
    );
    for private in ["private", "spoofed", "question", "msg_", "cnv_", "run_", "lfr_", "127.0.0.1", "cd_"] {
        assert!(!report.to_string().to_lowercase().contains(private));
    }
    drop(second_link);
    let disconnected = d.ok(REPORT, json!({})).await;
    assert_eq!(client(&disconnected, &b)["connected"], false);
    assert_eq!(client(&disconnected, &b)["work"], two["work"]);
    d.brain.then([answer("Reviewed")]);
    first
        .call(
            "messages.answer_local_file",
            json!({"request":request,"file":{
                "name":"private-sample.txt","bytes_hex":hex::encode("private bytes")
            }}),
        )
        .await
        .unwrap();
    d.until(&r, "done").await;
    d.clock.advance(10 * MINUTE);
    let report = d.ok(REPORT, json!({})).await;
    assert_eq!(client(&report, &b)["work"][0]["state"], "stale");
    assert_eq!(client(&report, &a)["work"][0]["file"], "submitted");
    assert_eq!(client(&report, &a)["work"][0]["state"], "ended");
    assert!(!report.to_string().contains("private"));
    d.ok("runs.stop", json!({"id":working})).await;
    drop((first, second, first_link));
    let d = desk(Some(d)).await;
    let report = d.ok(REPORT, json!({})).await;
    assert_eq!(client(&report, &a)["connected"], false);
    assert_eq!(client(&report, &a)["work"][0]["file"], "submitted");
    assert_eq!(client(&report, &b)["work"][0]["state"], "stopped");
    assert_eq!(client(&report, &b)["current"], json!([]));
    assert!(client(&report, &b)["disconnected_at"].is_null());
    assert_eq!(client(&report, &b)["last_seen_at"], testkit::START);
    let other = id(&d.ok("workspaces.create", json!({"kind":"business","name":"Other shop"})).await);
    let elsewhere = d.k.ctx(Actor::Owner, Some(&other));
    assert_eq!(elsewhere.call(REPORT, json!({})).await.unwrap()["clients"], json!([]));
    d.ok("devices.set_workspaces", json!({"id":a,"workspaces":[other]})).await;
    let isolated = elsewhere.call(REPORT, json!({})).await.unwrap();
    assert_eq!(client(&isolated, &a)["work"], json!([]));
    assert!(!d.ok(REPORT, json!({})).await.to_string().contains(&a));
    d.ok("devices.revoke", json!({"id":b})).await;
    assert_eq!(d.ok(REPORT, json!({})).await["clients"], json!([]));
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn only_the_host_reads_and_only_local_visible_origins_count() {
    let d = desk(None).await;
    let (a, first, _link) = pair(&d, "member", Some("/private/name")).await;
    let (b, paired_owner, _other) = pair(&d, "owner", None).await;
    let agent = d.agent("Guide").await;
    for ctx in [
        first.clone(),
        paired_owner.clone(),
        d.owner().with_remote_origin(true),
        d.owner().with_actor(Actor::Person { device_id: a.clone(), role: Role::Viewer }),
        d.owner().with_actor(Actor::system("job")),
        d.k.ctx(Actor::Owner, None),
    ] {
        assert!(ctx.call(REPORT, json!({})).await.is_err());
    }
    for level in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        d.ok("agents.update", json!({"id":agent,"autonomy":level})).await;
        let workflow = Actor::Workflow {
            workflow_id: "flow".into(),
            run_id: "run".into(),
            step: None,
            reach: Some(Reach { autonomy: level, tools: None, agents: vec![agent.clone()], author: None }),
        };
        for ctx in [testkit::agent(&d.k, &agent), d.owner().with_actor(workflow)] {
            assert!(ctx.call(REPORT, json!({})).await.is_err());
            assert!(ctx.call("tools.call", json!({"name":REPORT,"input":{}})).await.is_err());
        }
    }
    for spoof in [json!({"device_id":a}), json!({"name":"East desk"}), json!({"workspace_id":"other"})] {
        assert!(d.call(REPORT, spoof).await.is_err());
    }
    let (r, request) = file_request(&d, &first, &agent).await;
    d.brain.then([answer("Declined")]);
    first.call("messages.answer_local_file", json!({"request":request})).await.unwrap();
    d.until(&r, "done").await;
    let chat = d.chat().await;
    let owner_run = send(&paired_owner, &chat).await;
    d.until(&owner_run, "done").await;
    let host_run = send(&d.owner(), &d.chat().await).await;
    d.until(&host_run, "done").await;
    let report = d.ok(REPORT, json!({})).await;
    assert!(client(&report, &a)["invitation"].is_null());
    assert_eq!(client(&report, &a)["work"][0]["file"], "declined");
    assert_eq!(client(&report, &b)["work"].as_array().unwrap().len(), 1);
    // A copied run with no local creation event cannot impersonate this device.
    // Reader-private records never reach the host, even with a matching owner origin.
    d.k.db()
        .write(|tx| {
            tx.execute("DELETE FROM events WHERE entity_id=? AND topic='runs' AND kind='created'", [&r])?;
            tx.execute(
                "UPDATE conversations SET origin=? WHERE id=?",
                [&format!("{}private", chausar_server::MODEL_CHAT_PREFIX), &chat],
            )?;
            Ok(())
        })
        .unwrap();
    let hidden = d.ok(REPORT, json!({})).await;
    for id in [a, b] {
        assert_eq!(client(&hidden, &id)["work"], json!([]));
    }
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_open_request_survives_busier_chats_and_each_page_rechecks_grants() {
    let d = desk(None).await;
    let (first, member, _link) = pair(&d, "member", Some("Studio")).await;
    let lead = id(&d.lead().await);
    let (r, _) = file_request(&d, &member, &lead).await;
    for _ in 0..6 {
        d.clock.advance(100);
        let run = send(&member, &d.chat().await).await;
        d.until(&run, "done").await;
    }
    let report = d.ok(REPORT, json!({})).await;
    let device = client(&report, &first);
    assert_eq!(device["more"], true);
    assert_eq!(device["work"].as_array().unwrap().len(), 5);
    assert_eq!(device["work"][0]["file"], "requested");
    d.clock.advance(10 * MINUTE);
    d.until(&r, "done").await;
    let report = d.ok(REPORT, json!({})).await;
    assert_eq!(client(&report, &first)["work"][0]["file"], "expired");
    d.clock.advance(30 * DAY + 1);
    assert_eq!(client(&d.ok(REPORT, json!({})).await, &first)["work"], json!([]));
    for _ in 0..12 {
        pair(&d, "member", Some("Studio")).await;
    }
    let page = d.ok(REPORT, json!({})).await;
    let clients = page["clients"].as_array().unwrap();
    assert_eq!(clients.len(), 12);
    let before = json!({"before":page["before"]});
    let next = d.ok(REPORT, before.clone()).await;
    let last = next["clients"].as_array().unwrap();
    assert_eq!(last.len(), 1);
    assert!(next["before"].is_null());
    assert!(clients.iter().all(|a| a["device_id"] != last[0]["device_id"]));
    d.ok("devices.revoke", json!({"id":last[0]["device_id"]})).await;
    assert_eq!(d.ok(REPORT, before).await["clients"], json!([]));
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_last_connection_sets_the_disconnect_time_and_only_runtime_progress_renews_work() {
    let d = desk(None).await;
    let (device, member, link) = pair(&d, "member", Some("Counter")).await;
    let second = ConnectionGuard::track(&d.k, &device, Some(&member.actor)).unwrap();
    let chat = d.chat().await;
    let part = |word: &str| Step::Emit(TurnEvent::Text { item: word.into(), text: word.into(), last: false });
    d.brain.then([part("Opening"), Step::AwaitSteer, part("Continuing"), Step::Hang]);
    let run = send(&member, &chat).await;
    // Wait for a saved piece of runtime output before moving the engine clock.
    let observed = |word: &'static str| {
        let k = d.k.clone();
        let run = run.clone();
        testkit::eventually(word, move || {
            k.db()
                .read(|db| {
                    Ok(db
                        .prepare(
                            "SELECT 1 FROM messages m JOIN message_parts p ON m.id=p.message_id
                             WHERE m.run_id=? AND p.body->>'$.text'=?",
                        )?
                        .exists([run.as_str(), word])?)
                })
                .unwrap()
        })
    };
    observed("Opening").await;
    drop(link);
    d.clock.advance(9 * MINUTE);
    let report = d.ok(REPORT, json!({})).await;
    let desk = client(&report, &device);
    assert_eq!(desk["connected"], true);
    assert_eq!(desk["disconnected_at"], Value::Null);
    assert_eq!(desk["current"][0]["work"]["updated_at"], testkit::START);
    let correction = member
        .call(
            "messages.send",
            json!({
                "conversation_id":chat,"mode":"steer","text":"Private addition"
            }),
        )
        .await
        .unwrap();
    assert_eq!(correction["delivery"], "steered");
    observed("Continuing").await;
    drop(second);
    d.clock.advance(MINUTE);
    let report = d.ok(REPORT, json!({})).await;
    let desk = client(&report, &device);
    assert_eq!(desk["connected"], false);
    assert_eq!(desk["disconnected_at"], testkit::START + 9 * MINUTE);
    assert_eq!(desk["last_seen_at"], testkit::START);
    assert_eq!(desk["current"][0]["work"]["state"], "active");
    assert_eq!(desk["current"][0]["work"]["updated_at"], testkit::START + 9 * MINUTE);
    assert!(!desk.to_string().contains("Continuing"));

    let next = ConnectionGuard::track(&d.k, &device, Some(&member.actor)).unwrap();
    d.clock.advance(9 * MINUTE);
    let report = d.ok(REPORT, json!({})).await;
    let desk = client(&report, &device);
    assert!(desk["disconnected_at"].is_null());
    assert_eq!(desk["current"][0]["work"]["state"], "stale");
    d.ok("runs.stop", json!({"id":run})).await;
    assert_eq!(client(&d.ok(REPORT, json!({})).await, &device)["current"], json!([]));
    drop(next);
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn all_open_agents_stay_visible_through_tied_history_and_revocation() {
    let d = desk(None).await;
    let (device, member, _link) = pair(&d, "member", Some("Studio")).await;
    let (another, other, _other_link) = pair(&d, "member", Some("Studio")).await;
    let mut expected = Vec::new();
    // All six have the same time. An offset or a timestamp alone loses rows
    // when more work finishes between the two page reads.
    for index in 0..6 {
        let agent = d.agent(&format!("Sample {index}")).await;
        let chat = id(&d.ok("conversations.create", json!({"agent_ids":[agent]})).await);
        let run = send(&member, &chat).await;
        d.until(&run, "done").await;
        expected.push(agent);
    }
    let lead = id(&d.lead().await);
    let helper = d.agent("Samples").await;
    let (question, _) = file_request(&d, &member, &helper).await;
    let mut runs = vec![];
    for _ in 0..6 {
        d.clock.advance(10);
        d.brain.then([Step::Hang]);
        let run = send(&member, &d.chat().await).await;
        testkit::eventually("running on the server", || d.brain.seen().iter().any(|s| s.run_id == run)).await;
        runs.push(run);
    }
    let other_run = send(&other, &d.chat().await).await;
    d.until(&other_run, "done").await;
    let report = d.ok(REPORT, json!({})).await;
    let first = client(&report, &device);
    assert_eq!(first["work"].as_array().unwrap().len(), 5);
    assert_eq!(first["current"].as_array().unwrap().len(), 2);
    assert_eq!(first["current"][0]["requests"], 6);
    assert_eq!(first["current"][0]["work"]["agent_id"], lead);
    assert_eq!(first["current"][1]["work"]["agent_id"], helper);
    assert_eq!(first["current"][1]["work"]["file"], "requested");
    let page = d.ok(REPORT, json!({"history":first["older"]})).await;
    let older = client(&page, &device);
    assert_eq!(older["current"], first["current"]);
    assert_eq!(older["work"].as_array().unwrap().len(), 5);
    assert_eq!(client(&page, &another), client(&report, &another));
    let next = json!({"history":older["older"]});
    assert!(!next.to_string().contains("run_"));
    d.ok("runs.stop", json!({"id":runs.pop().unwrap()})).await;
    let page = d.ok(REPORT, next.clone()).await;
    let last = client(&page, &device);
    assert_eq!(last["current"][0]["requests"], 5);
    assert!(last["older"].is_null());
    let mut actual: Vec<_> = [older, last]
        .into_iter()
        .flat_map(|page| page["work"].as_array().unwrap())
        .map(|work| text(work, "agent_id"))
        .collect();
    actual.sort();
    expected.sort();
    assert_eq!(actual, expected);
    for run in runs.into_iter().chain([question]) {
        d.ok("runs.stop", json!({"id":run})).await;
    }
    d.ok("devices.revoke", json!({"id":device})).await;
    assert!(!d.ok(REPORT, next).await.to_string().contains(&device));
    d.k.shutdown().await;
}
