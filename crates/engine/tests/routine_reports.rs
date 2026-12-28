//! A chat reads the reports through the real routine, workflow and agent jobs.
use chausar_agents::{Agents, run};
use chausar_kernel::job::{self, JobState};
use chausar_kernel::{Actor, Clock, Code, Ctx, DAY, HOUR, Home, Ms, NewJob, rusqlite::params, testkit};
use chausar_providers::runtime::{Capabilities, Runtime};
use chausar_providers::testkit::{self as scripted, Scripted, Seen, answer, module};
use chausar_workflows::Workflows;
use serde_json::{Value, json};
use std::sync::Arc;

const REPORT: &str = "Seven saplings are ready.";

#[tokio::test]
async fn a_routine_keeps_its_report_and_shows_only_fixed_guidance_for_private_input() {
    let model = Scripted::new([
        scripted::call("messages.ask", json!({"question":"Fictional private label","sensitive":true})),
        answer(REPORT),
    ]);
    let clock = Clock::manual(testkit::START);
    let c = open(testkit::temp_home(), clock.clone(), &model).await;
    let reports = call(&c, "conversations.create", json!({"title":"Nursery reports"})).await;
    let r = call(
        &c,
        "routines.save",
        json!({
            "title":"Count plants", "schedule":{"every":"1h"},
            "do":{"prompt":"Check the saplings.", "conversation_id":reports["id"]}
        }),
    )
    .await;
    let ran = call(&c, "routines.run_now", json!({"id":r["id"]})).await;
    report(&c, &r["id"], "manual").await;
    let home = testkit::power_cut(&c.k).home(&c.k).await;
    let c = open(home, clock, &model).await;
    let rows = call(&c, "routines.history", json!({"id":r["id"]})).await;
    assert_eq!(rows[0]["run_id"], ran["id"]);
    assert_eq!(rows[0]["outcome"], "done");
    assert_eq!(rows[0]["note"], REPORT);
    assert!(rows[0]["recovery"].as_str().unwrap().contains("Keep private information out of chat."));
    assert!(!rows.to_string().contains("Fictional private label"));
    let questions = call(&c, "workflows.questions", json!({"run_id":ran["id"]})).await;
    assert_eq!(questions, json!([]));
    c.k.shutdown().await;
}

async fn open(home: Home, clock: Clock, model: &Arc<Scripted>) -> Ctx {
    let k = testkit::open(
        home,
        clock,
        vec![Box::new(module(model.clone())), Box::new(Agents), Box::new(Workflows)],
    );
    k.start().await.unwrap();
    testkit::owner(&k)
}

async fn call(c: &Ctx, op: &str, input: Value) -> Value {
    c.call(op, input).await.unwrap_or_else(|e| panic!("{op}: {e:?}"))
}

async fn chat(c: &Ctx, model: &Scripted, conversation: &Value, reader: &Value, text: &str) -> Seen {
    let sent =
        call(c, "messages.send", json!({"conversation_id":conversation,"to":[reader],"text":text})).await;
    let id = sent["run_id"].as_str().unwrap();
    testkit::eventually("chat answer", || {
        c.read(|db| Ok(run::get(db, id)?.state == run::RunState::Done)).unwrap()
    })
    .await;
    model.seen().into_iter().find(|s| s.run_id == id).unwrap()
}

async fn report(c: &Ctx, routine: &Value, source: &str) -> Value {
    let id = routine.as_str().unwrap();
    testkit::eventually("routine report", || {
        c.read(|db| {
            Ok(db.query_row(
                "SELECT EXISTS(SELECT 1 FROM routine_log WHERE routine_id=? AND source=? AND outcome='done')",
                [id, source],
                |r| r.get(0),
            )?)
        })
        .unwrap()
    })
    .await;
    let r = call(c, "routines.get", json!({"id":routine})).await;
    assert_eq!(r["last"]["source"], source);
    let view = call(c, "workflows.run_get", json!({"id":r["last"]["run_id"]})).await;
    assert_eq!(view["output"]["text"], REPORT);
    view
}

async fn scheduled_history(c: &Ctx, id: &str, due: Ms, outcome: &str) -> Value {
    testkit::eventually(outcome, || {
        c.read(|db| {
            Ok(db
                .prepare("SELECT 1 FROM routine_log WHERE routine_id=? AND due_at=? AND outcome=?")?
                .exists(params![id, due, outcome])?)
        })
        .unwrap()
    })
    .await;
    let history = call(c, "routines.history", json!({"id":id})).await;
    assert_eq!(history[0]["outcome"], outcome);
    assert_eq!(history[0]["due_at"], due);
    assert_eq!(history[0]["source"], "schedule");
    assert_eq!(history[0]["provenance"]["by"], "system:routines");
    history
}

async fn check_report(c: &Ctx, entry: &Value, agent: &Value, text: &str) {
    assert_eq!(entry["note"], text);
    let occurrence = &entry["run_id"];
    let thread = &entry["thread_id"];
    assert!(thread.is_string());
    let flow = call(c, "workflows.run_get", json!({"id":occurrence})).await;
    assert_eq!(flow["routine_log"]["id"], entry["id"]);
    assert_eq!(flow["output"]["text"], text);
    assert_eq!(flow["receipts"], json!([]));
    let agent_run = call(c, "runs.get", json!({"id":flow["output"]["run_id"]})).await;
    assert_eq!(agent_run["state"], "done");
    assert_eq!(agent_run["agent_id"], *agent);
    assert_eq!(agent_run["conversation_id"], *thread);
    let chat = call(c, "conversations.get", json!({"id":thread})).await;
    assert_eq!(chat["routine_run_id"], *occurrence);
    let messages = call(c, "messages.list", json!({"conversation_id":thread})).await;
    let replies: Vec<_> =
        messages.as_array().unwrap().iter().filter(|m| m["sender"]["kind"] == "agent").collect();
    assert_eq!(replies.len(), 1, "{messages}");
    assert_eq!(replies[0]["sender"]["agent_id"], *agent);
    assert_eq!(replies[0]["run_id"], agent_run["id"]);
    assert_eq!(replies[0]["parts"][0]["text"], text);
}

async fn replay_job(c: &Ctx, job: NewJob) {
    let kind = job.kind.clone();
    let id = c.write(|tx| tx.enqueue(job)).unwrap();
    testkit::eventually(&kind, || c.read(|db| Ok(job::get(db, &id)?.state == JobState::Done)).unwrap()).await;
}

fn tick(c: &Ctx, id: &str, at: Ms) -> NewJob {
    NewJob::new(c.workspace().unwrap(), "routines.tick", json!({"id":id,"at":at}))
        .dedupe(format!("routine:{id}:{at}"))
}

#[tokio::test]
async fn unattended_check_ins_report_changed_work_once_across_restart_and_pause() {
    const FIRST: Ms = testkit::START + HOUR;
    const FIRST_REPORT: &str = "The nursery needs a decision on the small greenhouse.";
    const NEXT_REPORT: &str = "The larger greenhouse is now available for review.";
    let model = Scripted::replying(|turn| {
        let text = turn.text();
        if text.contains("Small greenhouse quote is ready") {
            vec![answer(FIRST_REPORT)]
        } else if text.contains("Larger greenhouse quote is ready") {
            vec![answer(NEXT_REPORT)]
        } else if text.contains("Quote is approved and filed") {
            vec![answer("[SILENT]")]
        } else {
            vec![scripted::fail(Code::InvalidInput, "Missing nursery task evidence.")]
        }
    });
    let clock = Clock::manual(testkit::START);
    let c = open(testkit::temp_home(), clock.clone(), &model).await;
    let agent = call(&c, "agents.create", json!({"name":"Mira","autonomy":"suggest"})).await;
    let task = call(
        &c,
        "tasks.create",
        json!({"title":"Greenhouse quote", "brief":"Small greenhouse quote is ready"}),
    )
    .await;
    let routine = call(
        &c,
        "routines.save",
        json!({
            "title":"Nursery check-in", "schedule":{"cron":"0 11 * * *", "timezone":"Asia/Kolkata"},
            "quiet":true, "catch_up":"skip",
            "check":{"op":"tasks.get", "input":{"id":task["id"]}, "look_at":"brief", "only_if":"changed"},
            "do":{"agent_id":agent["id"], "prompt":"Report any greenhouse decision that needs attention."}
        }),
    )
    .await;
    let id = routine["id"].as_str().unwrap();
    let by_id = json!({"id":id});
    assert_eq!(routine["next_at"], FIRST);
    assert!(model.seen().is_empty());

    clock.advance(HOUR);
    let first = scheduled_history(&c, id, FIRST, "done").await[0].clone();
    check_report(&c, &first, &agent["id"], FIRST_REPORT).await;
    assert_eq!(model.seen().len(), 1);

    // The engine is away at the second check-in. Reopening an hour later must not make it up.
    let home = testkit::power_cut(&c.k).home(&c.k).await;
    clock.advance(DAY + HOUR);
    let c = open(home, clock.clone(), &model).await;
    let history = scheduled_history(&c, id, FIRST + DAY, "missed").await;
    assert_eq!(history.as_array().unwrap().len(), 2);
    assert_eq!(history[0]["provenance"]["missed"], 1);
    assert!(history[0]["run_id"].is_null());
    assert_eq!(history[1], first);
    replay_job(&c, tick(&c, id, FIRST)).await;
    let ended = NewJob::new(c.workspace().unwrap(), "routines.ended", json!({"id":first["run_id"]}));
    replay_job(&c, ended).await;
    assert_eq!(call(&c, "routines.history", by_id.clone()).await, history);
    check_report(&c, &first, &agent["id"], FIRST_REPORT).await;
    let finished: i64 = c
        .read(|db| {
            Ok(db.query_row(
                "SELECT count(*) FROM events WHERE topic='routines' AND kind='finished' AND entity_id=?
                 AND data->>'$.run_id'=?",
                [id, first["run_id"].as_str().unwrap()],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    assert_eq!(finished, 1);

    // Persisted evidence suppresses the unchanged finding even on a fresh, on-time check.
    clock.advance(DAY - HOUR);
    let quiet = scheduled_history(&c, id, FIRST + 2 * DAY, "quiet").await;
    assert!(quiet[0]["run_id"].is_null());
    assert_eq!(&quiet.as_array().unwrap()[1..], history.as_array().unwrap());
    assert_eq!(model.seen().len(), 1);
    let current = call(&c, "routines.get", by_id.clone()).await;
    let paused = call(&c, "routines.pause", json!({"id":id,"expected":current["revision"]})).await;
    assert_eq!(paused["state"], "paused");
    assert!(paused["next_at"].is_null());
    call(&c, "tasks.update", json!({"id":task["id"],"brief":"Larger greenhouse quote is ready"})).await;
    clock.advance(2 * DAY);
    replay_job(&c, tick(&c, id, FIRST + 4 * DAY)).await;
    assert_eq!(call(&c, "routines.history", by_id.clone()).await, quiet);
    assert_eq!(model.seen().len(), 1);

    let paused = call(&c, "routines.get", by_id.clone()).await;
    let resumed =
        call(&c, "routines.resume", json!({"id":id,"expected":paused["revision"],"hash":paused["hash"]}))
            .await;
    assert_eq!(resumed["state"], "active");
    assert_eq!(resumed["next_at"], FIRST + 5 * DAY);
    clock.advance(DAY);
    let resumed = scheduled_history(&c, id, FIRST + 5 * DAY, "done").await;
    assert_eq!(&resumed.as_array().unwrap()[1..], quiet.as_array().unwrap());
    assert_ne!(resumed[0]["run_id"], first["run_id"]);
    assert_ne!(resumed[0]["thread_id"], first["thread_id"]);
    check_report(&c, &resumed[0], &agent["id"], NEXT_REPORT).await;
    assert_eq!(model.seen().len(), 2);
    assert_eq!(call(&c, "routines.get", by_id).await["last"]["note"], NEXT_REPORT);

    call(&c, "tasks.update", json!({"id":task["id"],"brief":"Quote is approved and filed"})).await;
    clock.advance(DAY);
    let silent = scheduled_history(&c, id, FIRST + 6 * DAY, "nothing_new").await;
    assert_eq!(&silent.as_array().unwrap()[1..], resumed.as_array().unwrap());
    assert!(silent[0]["note"].is_null());
    assert_eq!(model.seen().len(), 3);
    assert!(silent[0]["thread_id"].is_string());
    let messages = call(&c, "messages.list", json!({"conversation_id":silent[0]["thread_id"]})).await;
    assert_eq!(messages, json!([]));
    c.k.shutdown().await;
}

// Redeliver the agent step with its original identity, as when the worker lost
// the answer before it could record it. Waiting for the result reads it back.
async fn redeliver(c: &Ctx, view: &Value) {
    let id = view["output"]["run_id"].as_str().unwrap();
    let run = c.read(|db| run::in_workspace(db, c.workspace()?, id)).unwrap();
    let key: String = c
        .read(|db| {
            Ok(db.query_row(
                "SELECT key FROM runs WHERE workspace_id=? AND id=?",
                [c.workspace()?, id],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    let work = view["steps"].as_array().unwrap().iter().find(|s| s["node_id"] == "work").unwrap();
    let mut input = work["input"].clone();
    input["key"] = json!(key);
    input["tools"] = json!(["*"]);
    input["title"] = json!(run.title);
    let result = call(&c.clone().with_actor(run.actor), "agents.ask", input).await;
    assert_eq!(result["run_id"], id);
    assert_eq!(result["text"], REPORT);
}

#[tokio::test]
async fn equal_reports_keep_their_run_ids_in_chat_when_one_is_redelivered_after_restart() {
    let model = Scripted::new([answer("I will check later.")]);
    model
        .then([answer(REPORT)])
        .then([answer(REPORT)])
        .then([answer("Both noted.")])
        .then([answer("Checked.")]);
    let clock = Clock::manual(testkit::START);
    let c = open(testkit::temp_home(), clock.clone(), &model).await;
    let reader = call(&c, "agents.lead", json!({})).await;
    let reporter = call(&c, "agents.create", json!({"name":"Mira"})).await;
    let group = call(
        &c,
        "conversations.create",
        json!({
            "kind":"group","title":"Nursery","agent_ids":[reader["id"],reporter["id"]]
        }),
    )
    .await;
    let chat_id = &group["id"];
    chat(&c, &model, chat_id, &reader["id"], "Watch this chat for counts.").await;
    let routine = call(
        &c,
        "routines.save",
        json!({
            "title":"Count plants","schedule":{"every":"1h"},
            "do":{"agent_id":reporter["id"],"conversation_id":chat_id,"prompt":"Count the saplings."}
        }),
    )
    .await;
    clock.advance(HOUR);
    let first = report(&c, &routine["id"], "schedule").await;
    let request = json!({"id":routine["id"],"key":"second-count"});
    let manual = call(&c, "routines.run_now", request.clone()).await;
    let second = report(&c, &routine["id"], "manual").await;
    assert_eq!(second["id"], manual["id"]);
    assert_ne!(first["id"], second["id"]);
    assert_ne!(first["output"]["run_id"], second["output"]["run_id"]);

    let home = testkit::power_cut(&c.k).home(&c.k).await;
    let c = open(home, clock, &model).await;
    assert_eq!(call(&c, "routines.run_now", request.clone()).await["id"], second["id"]);
    redeliver(&c, &second).await;
    // Repeat the completion itself, even though the original start key was already recognised.
    let delivery = c
        .write(|tx| tx.enqueue(NewJob::new(c.workspace()?, "routines.ended", json!({"id":second["id"]}))))
        .unwrap();
    testkit::eventually("replayed delivery", || {
        c.read(|db| Ok(job::get(db, &delivery)?.state == JobState::Done)).unwrap()
    })
    .await;
    let events: i64 = c
        .read(|db| {
            Ok(db.query_row(
                "SELECT count(*) FROM events WHERE topic='routines' AND kind='finished'
                 AND entity_id=? AND data->>'$.run_id'=?",
                [routine["id"].as_str().unwrap(), second["id"].as_str().unwrap()],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    assert_eq!(events, 1);
    let messages = call(&c, "messages.list", json!({"conversation_id":chat_id})).await;
    let reports: Vec<_> = messages
        .as_array()
        .unwrap()
        .iter()
        .filter(|m| m["parts"][0]["text"] == REPORT)
        .map(|m| &m["run_id"])
        .collect();
    assert_eq!(reports, [&second["output"]["run_id"], &first["output"]["run_id"]]);

    let other = call(&c, "workspaces.create", json!({"name":"Orchard","kind":"business"})).await;
    let other = c.k.ctx(Actor::Owner, other["id"].as_str());
    for (op, input) in [("routines.run_now", request), ("messages.list", json!({"conversation_id":chat_id}))]
    {
        assert_eq!(other.call(op, input).await.unwrap_err().code, Code::NotFound);
    }

    // An existing reader sees new messages in its input. A fresh session gets them as history.
    let resumed = chat(&c, &model, chat_id, &reader["id"], "What came in?").await;
    assert!(resumed.session.is_some());
    model.can(Capabilities { sessions: false, ..model.capabilities() });
    let fresh = chat(&c, &model, chat_id, &reader["id"], "Check the counts again.").await;
    assert!(fresh.session.is_none());
    let turns = model.seen();
    assert_eq!(turns.len(), 5);
    let history: Vec<_> = fresh.history.iter().filter(|p| p.text.contains(REPORT)).collect();
    assert_eq!(history.len(), 2);
    assert!(!fresh.text().contains(REPORT));
    assert!(resumed.history.iter().all(|p| !p.text.contains(REPORT)));
    assert_eq!(resumed.text().matches(REPORT).count(), 2);
    for ((entry, view), writer) in history.iter().zip([first, second]).zip(&turns[1..3]) {
        let id = view["id"].as_str().unwrap();
        assert!(entry.text.contains(id), "missing {id} in {}", entry.text);
        assert_eq!(entry.text.matches(REPORT).count(), 1);
        assert_eq!(resumed.text().matches(id).count(), 1);
        assert!(entry.text.contains("<note from=\"Mira\">"));
        assert_eq!(writer.run_id, view["output"]["run_id"]);
        assert!(writer.text().contains(id));
    }
    c.k.shutdown().await;
}
