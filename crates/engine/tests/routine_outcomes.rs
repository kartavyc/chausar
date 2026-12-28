//! Routine history, messages and notices use the same durable occurrence. Only the model is scripted.
use chausar_agents::Agents;
use chausar_business::Business;
use chausar_kernel::rusqlite::params;
use chausar_kernel::{Actor, Clock, Code, Ctx, HOUR, Home, NewJob, job, testkit};
use chausar_providers::testkit::{Scripted, answer, call as tool, module};
use chausar_workflows::Workflows;
use serde_json::{Value, json};
use std::sync::Arc;

const OUTCOME: &str = "runs.routine_outcome";

async fn open(home: Home, clock: Clock, model: &Arc<Scripted>) -> Ctx {
    let k = testkit::open(
        home,
        clock,
        vec![Box::new(module(model.clone())), Box::new(Agents), Box::new(Workflows), Box::new(Business)],
    );
    k.start().await.unwrap();
    testkit::owner(&k)
}

async fn call(c: &Ctx, op: &str, input: Value) -> Value {
    c.call(op, input).await.unwrap_or_else(|e| panic!("{op}: {e:?}"))
}

async fn settled(c: &Ctx, routine: &Value, count: i64, outcome: &str) -> Value {
    let id = routine.as_str().unwrap();
    testkit::eventually("routine history settled", || {
        c.read(|db| {
            Ok(db.query_row(
                "SELECT count(*)=?2 AND (SELECT outcome FROM routine_log WHERE routine_id=?1 ORDER BY id DESC LIMIT 1)=?3
                 FROM routine_log WHERE routine_id=?1",
                params![id, count, outcome],
                |row| row.get(0),
            )?)
        })
        .unwrap()
    })
    .await;
    call(c, "routines.history", json!({"id":routine})).await
}

async fn notices(c: &Ctx, lang: &str) -> Vec<Value> {
    call(c, "notices.list", json!({"language":lang})).await["list"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|n| ["routine_failed", "agent_done", "agent_help"].iter().any(|kind| n["kind"] == *kind))
        .cloned()
        .collect()
}

#[tokio::test]
async fn no_update_forms_settle_once_without_a_chat_reply_or_notice() {
    let model = Scripted::new([tool(OUTCOME, json!({}))]);
    model.then([answer("[SILENT]")]);
    model.then([answer("  [[no-update]]  ")]);
    model.then([tool("agents.list", json!({})), tool(OUTCOME, json!({}))]);
    model.then([answer("[SILENT] is printed on the plant label.")]);
    let clock = Clock::manual(testkit::START);
    let c = open(testkit::temp_home(), clock.clone(), &model).await;
    let lead = call(&c, "agents.lead", json!({})).await;
    call(&c, "agents.update", json!({"id":lead["id"], "notify":"everything"})).await;
    let chat = call(&c, "conversations.create", json!({"title":"Nursery reports"})).await;
    let saved = call(
        &c,
        "routines.save",
        json!({
            "title":"Count plants", "schedule":{"every":"1h"}, "ends_at":testkit::START+8*HOUR,
            "do":{"agent_id":lead["id"],"prompt":"Check the saplings.","conversation_id":chat["id"]},
        }),
    )
    .await;
    let id = &saved["id"];
    clock.advance(HOUR);
    let first = settled(&c, id, 1, "nothing_new").await;
    assert_eq!(first[0]["source"], "schedule");
    assert_eq!(first[0]["provenance"]["by"], "system:routines");
    assert!(model.seen()[0].output_schema.is_some());
    assert!(model.seen()[0].tools.iter().any(|tool| tool == OUTCOME));
    assert!(model.seen()[0].results[0].is_ok());

    for count in [2, 3] {
        let ran = call(&c, "routines.run_now", json!({"id":id})).await;
        let history = settled(&c, id, count, "nothing_new").await;
        assert_eq!(history[0]["run_id"], ran["id"]);
        assert_eq!(history[0]["source"], "manual");
        assert_eq!(history[0]["provenance"]["by"], "owner");
        assert!(history[0]["note"].is_null());
    }
    for turn in model.seen() {
        let agent = call(&c, "runs.get", json!({"id":turn.run_id})).await;
        assert_eq!(agent["state"], "done");
        assert_eq!(agent["used"]["turns"], 1);
        assert!(agent["result"].is_null());
    }
    assert_eq!(model.seen().len(), 3);
    assert_eq!(call(&c, "messages.list", json!({"conversation_id":chat["id"]})).await, json!([]));
    assert_eq!(call(&c, "conversations.get", json!({"id":chat["id"]})).await["unread"], 0);
    assert!(notices(&c, "en").await.is_empty());
    let quiet: i64 = c
        .read(|db| {
            Ok(db.query_row(
                "SELECT count(*) FROM events WHERE topic='routines' AND kind='finished' AND entity_id=?
             AND data->>'$.quiet'=1 AND data->>'$.nothing_new'=1",
                [id.as_str().unwrap()],
                |row| row.get(0),
            )?)
        })
        .unwrap();
    assert_eq!(quiet, 3);
    assert_eq!(call(&c, "routines.get", json!({"id":id})).await["state"], "active");

    call(&c, "routines.run_now", json!({"id":id})).await;
    settled(&c, id, 4, "nothing_new").await;
    assert!(model.seen()[3].results[0].is_ok());
    let messages = call(&c, "messages.list", json!({"conversation_id":chat["id"]})).await;
    let parts: Vec<_> =
        messages.as_array().unwrap().iter().flat_map(|m| m["parts"].as_array().unwrap()).collect();
    assert!(parts.iter().any(|p| p["type"] == "tool" && p["name"] == "agents.list"));
    assert!(parts.iter().all(|p| p["type"] != "text"));
    assert_eq!(call(&c, "conversations.get", json!({"id":chat["id"]})).await["unread"], 0);
    assert!(notices(&c, "en").await.is_empty());

    call(&c, "routines.run_now", json!({"id":id})).await;
    let history = settled(&c, id, 5, "done").await;
    assert_eq!(history[0]["note"], "[SILENT] is printed on the plant label.");
    assert_eq!(history[4], first[0]);
    c.k.shutdown().await;
}

#[tokio::test]
async fn reported_failure_keeps_the_turn_done_and_alerts_once_until_recovery() {
    let reason = format!("\nGreenhouse records are unavailable.  {}\nReport tail", "भ".repeat(300));
    let model = Scripted::new([
        tool(OUTCOME, json!({"reason":reason})),
        tool(OUTCOME, json!({})),
        answer("[SILENT]"),
    ]);
    model.then([tool(OUTCOME, json!({"reason":"Greenhouse records are still unavailable."}))]);
    model.then([answer("[[no-update]]")]);
    let clock = Clock::manual(testkit::START);
    let c = open(testkit::temp_home(), clock.clone(), &model).await;
    let routine = call(
        &c,
        "routines.save",
        json!({
            "title":"Greenhouse check", "schedule":{"every":"1h"}, "quiet":true,
            "ends_at":testkit::START+8*HOUR, "do":{"prompt":"Check the saplings."},
        }),
    )
    .await;
    let id = &routine["id"];
    clock.advance(HOUR);
    let first = settled(&c, id, 1, "failed").await[0].clone();
    let why = first["note"].as_str().unwrap();
    assert!(why.starts_with("Greenhouse records are unavailable. भ"));
    assert_eq!(why.chars().count(), 240);
    assert!(why.ends_with('…'));
    assert_eq!(first["source"], "schedule");
    assert_eq!(first["provenance"]["by"], "system:routines");
    let occurrence = &first["run_id"];
    let thread = &first["thread_id"];
    let turn = &model.seen()[0].run_id;
    let agent = call(&c, "runs.get", json!({"id":turn})).await;
    assert_eq!(agent["actor"]["workflow_id"], *id);
    assert_eq!(agent["actor"]["run_id"], *occurrence);
    assert_eq!(agent["state"], "done");
    assert_eq!(agent["used"]["turns"], 1);
    assert!(agent["error"].is_null());
    let flow = call(&c, "workflows.run_get", json!({"id":occurrence})).await;
    assert_eq!(flow["state"], "failed");
    assert_eq!(flow["error"]["data"]["agent_run_id"], *turn);
    assert_eq!(flow["error"]["data"]["agent_id"], agent["agent_id"]);
    assert_eq!(flow["error"]["message"], why);
    assert_eq!(call(&c, "messages.list", json!({"conversation_id":thread})).await, json!([]));
    let calls = call(&c, "runs.calls", json!({"id":turn})).await;
    assert!(!calls.to_string().contains("Report tail"));

    let alerts = notices(&c, "en").await;
    assert_eq!(alerts.len(), 1);
    assert_eq!(alerts[0]["kind"], "routine_failed");
    assert_eq!(alerts[0]["path"], format!("/workflows/runs/{}", occurrence.as_str().unwrap()));
    assert!(!alerts[0].to_string().contains("Greenhouse"));
    assert_eq!(notices(&c, "hi").await[0]["title"], "नियमित काम पूरा नहीं हुआ");
    let other = call(&c, "workspaces.create", json!({"name":"Orchard","kind":"business"})).await;
    assert!(notices(&c.k.ctx(Actor::Owner, other["id"].as_str()), "en").await.is_empty());

    let home = testkit::power_cut(&c.k).home(&c.k).await;
    let c = open(home, clock, &model).await;
    assert_eq!(settled(&c, id, 1, "failed").await[0], first);
    assert_eq!(notices(&c, "en").await, alerts);
    let replay = c
        .write(|tx| tx.enqueue(NewJob::new(c.workspace()?, "routines.ended", json!({"id":occurrence}))))
        .unwrap();
    testkit::eventually("settlement replay finished", || {
        c.read(|db| Ok(job::get(db, &replay)?.state == job::JobState::Done)).unwrap()
    })
    .await;
    assert_eq!(call(&c, "routines.get", json!({"id":id})).await["failures"], 1);

    call(&c, "routines.run_now", json!({"id":id})).await;
    let second = settled(&c, id, 2, "failed").await;
    assert_eq!(second[0]["note"], "Greenhouse records are still unavailable.");
    assert_eq!(second[0]["provenance"]["by"], "owner");
    assert_eq!(second[1], first);
    assert_eq!(notices(&c, "en").await, alerts);

    call(&c, "workflows.run_retry", json!({"id":second[0]["run_id"]})).await;
    let history = settled(&c, id, 2, "nothing_new").await;
    assert_eq!(history[0]["run_id"], second[0]["run_id"]);
    assert_eq!(history[1], first);
    let recovered = call(&c, "routines.get", json!({"id":id})).await;
    assert_eq!(recovered["state"], "active");
    assert_eq!(recovered["failures"], 0);
    assert!(notices(&c, "en").await.is_empty());
    assert_eq!(model.seen().len(), 3);
    c.k.shutdown().await;
}

#[tokio::test]
async fn an_ordinary_ask_cannot_report_a_routine_failure_and_trial_silence_stays_local() {
    let model =
        Scripted::new([tool(OUTCOME, json!({"reason":"This is ordinary work."})), answer("[SILENT]")]);
    model.then([answer("[SILENT]")]);
    model.then([
        tool(OUTCOME, json!({"reason":"   "})),
        tool(OUTCOME, json!({"reason":"The test field password=fixture-canary was rejected."})),
        answer("The borrowed greenhouse register was unavailable."),
    ]);
    let c = open(testkit::temp_home(), Clock::manual(testkit::START), &model).await;
    let ask = call(&c, "agents.ask", json!({"prompt":"Quote the label as written.","tools":["*"]})).await;
    assert_eq!(ask["text"], "[SILENT]");
    assert!(!model.seen()[0].tools.iter().any(|tool| tool == OUTCOME));
    assert_eq!(model.seen()[0].results[0].as_ref().unwrap_err().code, Code::NotAllowedNow);

    let routine = call(
        &c,
        "routines.save",
        json!({
            "title":"Daily nursery count", "schedule":{"every":"1h"}, "paused":true,
            "do":{"prompt":"Check the saplings."},
        }),
    )
    .await;
    let id = &routine["id"];
    call(&c, "routines.test", json!({"id":id})).await;
    let history = settled(&c, id, 1, "nothing_new").await;
    assert_eq!(history[0]["source"], "test");
    assert_eq!(history[0]["provenance"]["by"], "owner");
    assert_eq!(history[0]["provenance"]["trial"], true);
    assert_eq!(call(&c, "routines.get", json!({"id":id})).await["state"], "paused");
    assert!(model.seen()[1].tools.is_empty());
    assert!(notices(&c, "en").await.is_empty());

    let manual = call(&c, "routines.run_now", json!({"id":id})).await;
    let history = settled(&c, id, 2, "failed").await;
    assert_eq!(history[0]["run_id"], manual["id"]);
    assert_eq!(history[0]["note"], "The agent could not finish this.");
    let view = call(&c, "routines.get", json!({"id":id})).await;
    assert_eq!(view["state"], "paused");
    assert_eq!(view["failures"], 0);
    let turn = &model.seen()[2];
    assert_eq!(turn.results[0].as_ref().unwrap_err().code, Code::InvalidInput);
    let agent = call(&c, "runs.get", json!({"id":turn.run_id})).await;
    assert_eq!(agent["state"], "done");
    assert_eq!(agent["result"], "The borrowed greenhouse register was unavailable.");
    let calls = call(&c, "runs.calls", json!({"id":turn.run_id})).await;
    assert!(!calls.to_string().contains("fixture-canary"));
    assert_eq!(notices(&c, "en").await[0]["kind"], "routine_failed");
    c.k.shutdown().await;
}
