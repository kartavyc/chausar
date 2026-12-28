//! Archiving one task of a team chat: what it keeps, what it waits for, and that nothing starts it.
mod common;
use chausar_kernel::{Actor, Code, testkit};
use chausar_providers::testkit::{Scripted, Step, answer, call, fail};
use common::*;
use serde_json::{Value, json};

const RESULT: &str = "The venue list is ready.";

/// A team chat with both agents, Asha first.
async fn room(d: &Desk) -> (String, String, String) {
    let (asha, ravi) = (d.agent("Asha").await, d.agent("Ravi").await);
    let chat = d
        .ok("conversations.create", json!({"title":"Launch plan","kind":"group","agent_ids":[asha,ravi]}))
        .await;
    (id(&chat), asha, ravi)
}
fn about(chat: &str) -> Value {
    json!({"type":"conversation","id":chat})
}
async fn task(d: &Desk, id: &str) -> Value {
    d.ok("tasks.get", json!({ "id": id })).await
}
async fn jobs(d: &Desk, chat: &str, focus: Option<&str>) -> Value {
    d.ok("tasks.chat_jobs", json!({"id":chat,"focus":focus})).await
}
/// Titles on the plan of the chat, or in its archive.
async fn plan(d: &Desk, chat: Option<&str>, archived: bool) -> Vec<String> {
    let page = d.ok("tasks.board", json!({"conversation_id":chat,"archived":archived})).await;
    page["tasks"].as_array().unwrap().iter().map(|t| text(t, "title")).collect()
}
async fn archive(d: &Desk, id: &str) -> chausar_kernel::Result<Value> {
    let seen = task(d, id).await["updated_at"].clone();
    d.call("tasks.archive", json!({"id":id,"expected_update":seen})).await
}
async fn refused(d: &Desk, id: &str, why: &str) {
    let before = task(d, id).await;
    let e = archive(d, id).await.unwrap_err();
    assert_eq!(e.code, Code::NotAllowedNow, "{e:?}");
    assert!(e.message.contains(why), "{e:?}");
    assert_eq!(task(d, id).await, before);
}

#[tokio::test(flavor = "multi_thread")]
async fn archived_work_keeps_its_result_and_owner_through_restarts_and_stays_unchanged_until_restored() {
    let d = Desk::new(Scripted::replying(|_| vec![answer(RESULT)])).await;
    let (chat, asha, ravi) = room(&d).await;
    let made =
        d.ok("tasks.create", json!({"title":"Find a venue","agent_id":asha,"about":about(&chat)})).await;
    d.until(&text(&made, "run_id"), "done").await;
    d.ok("tasks.create", json!({"title":"Book the date","about":about(&chat)})).await;
    let work = id(&made);
    let (done, listed) = (task(&d, &work).await, jobs(&d, &chat, None).await);
    assert_eq!((&listed["completed"], &listed["archived"]), (&json!(1), &json!(0)));

    d.clock.advance(1000);
    let put_away = archive(&d, &work).await.unwrap();
    assert!(put_away["archived_at"].as_i64().unwrap() > done["updated_at"].as_i64().unwrap());
    // A second click, or a lost reply, changes nothing more.
    let again = d.ok("tasks.archive", json!({"id":work,"expected_update":0})).await;
    assert_eq!(again, put_away);

    let d = d.restart().await;
    let d = d.crash().await;
    assert_eq!(task(&d, &work).await, put_away);
    for key in ["state", "result", "agent_id", "run_id", "conversation_id", "evidence", "updated_at"] {
        assert_eq!(put_away[key], done[key], "{key}");
    }
    let main = jobs(&d, &chat, None).await;
    assert_eq!((&main["completed"], &main["archived"]), (&json!(0), &json!(1)));
    assert_eq!(main["jobs"], json!([]));
    assert_eq!(d.ok("tasks.chat_activity", json!({"ids":[chat]})).await, json!([]));
    let kept = jobs(&d, &chat, Some("archived")).await;
    assert_eq!(kept["jobs"][0]["id"], work);
    assert_eq!(kept["jobs"][0]["result"], RESULT);
    assert_eq!(kept["jobs"][0]["archived_at"], put_away["archived_at"]);
    for place in [Some(chat.as_str()), None] {
        assert_eq!(plan(&d, place, false).await, ["Book the date"]);
        assert_eq!(plan(&d, place, true).await, ["Find a venue"]);
    }

    let turns = d.brain.seen().len();
    for (op, input) in [
        ("tasks.update", json!({"id":work,"title":"Renamed"})),
        ("tasks.update", json!({"id":work,"event":"reopen"})),
        ("tasks.update", json!({"id":work,"agent_id":""})),
        ("tasks.delegate", json!({"id":work,"agent":ravi})),
        ("tasks.delegate", json!({"id":work,"agent":asha,"brief":"Once more"})),
        ("tasks.handoff_options", json!({"id":work,"agent_id":ravi})),
        ("tasks.restore_set_aside", json!({"id":work})),
    ] {
        let e = d.call(op, input).await.unwrap_err();
        assert_eq!(e.code, Code::NotAllowedNow, "{op}: {e:?}");
        assert_eq!(e.message, "This task is archived.");
    }
    assert_eq!(task(&d, &work).await, put_away);
    // A finished result can still be the start of something new.
    let next = d.ok("tasks.create", json!({"title":"Compare prices","depends_on":[work]})).await;
    assert_eq!(next["state"], "todo");

    d.clock.advance(1000);
    let back = d.ok("tasks.restore", json!({ "id": work })).await;
    assert_eq!(back, done);
    assert_eq!(d.ok("tasks.restore", json!({ "id": work })).await, done);
    // Same place, same review mark: nothing calls it a new result.
    assert_eq!(jobs(&d, &chat, None).await, listed);
    assert_eq!(d.brain.seen().len(), turns);
    let history = d.ok("activity.states", json!({ "id": work })).await;
    let moves: Vec<&str> = history
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|x| x["event"].as_str())
        .filter(|e| ["archive", "restore"].contains(e))
        .collect();
    assert_eq!(moves, ["archive", "restore"]);

    let passed = d.ok("tasks.delegate", json!({"id":work,"agent":ravi})).await;
    assert_eq!(passed["agent_id"], ravi);
    d.until(&text(&passed, "run_id"), "done").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn work_under_way_and_old_views_are_refused() {
    let d = Desk::new(Scripted::replying(|_| vec![Step::Hang])).await;
    let (chat, asha, _) = room(&d).await;
    let made =
        d.ok("tasks.create", json!({"title":"Find a venue","agent_id":asha,"about":about(&chat)})).await;
    let work = id(&made);
    d.turns(1).await;
    refused(&d, &work, "still going on").await;

    let first = id(&d.ok("tasks.create", json!({"title":"Agree a budget"})).await);
    let next = id(&d
        .ok(
            "tasks.create",
            json!({"title":"Book it","agent_id":asha,"depends_on":[first],"about":about(&chat)}),
        )
        .await);
    refused(&d, &next, "starts by itself").await;
    refused(&d, &first, "Another task").await;

    // Stopping returns the owner's task to the list, where it can be archived.
    let seen = task(&d, &work).await["updated_at"].clone();
    d.clock.advance(1000);
    d.ok("runs.stop", json!({"id":made["run_id"]})).await;
    d.until(&text(&made, "run_id"), "stopped").await;
    assert_eq!(task(&d, &work).await["state"], "todo");
    let old = d.call("tasks.archive", json!({"id":work,"expected_update":seen})).await;
    assert_eq!(old.unwrap_err().code, Code::Conflict);
    archive(&d, &work).await.unwrap();
    assert_eq!(jobs(&d, &chat, None).await["active"], 1);

    // It would never finish there, so nothing new may wait for it.
    let e = d.call("tasks.create", json!({"title":"Send invitations","depends_on":[work]})).await;
    assert_eq!(e.unwrap_err().message, "This task is archived.");
    let e = d.call("tasks.archive", json!({"id":"tsk_none","expected_update":0})).await;
    assert_eq!(e.unwrap_err().code, Code::NotFound);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_agent_waiting_for_delegated_work_holds_it_open_and_agents_cannot_archive() {
    let d = Desk::new(Scripted::replying(|s| {
        if s.system.lines().next().unwrap_or_default().contains("Ravi") {
            vec![Step::Hang]
        } else if s.text().contains("was cancelled") {
            vec![answer("I will leave that out.")]
        } else {
            vec![
                call("tasks.delegate", json!({"agent":"Ravi","title":"Collect quotes"})),
                answer("Ravi is on it."),
            ]
        }
    }))
    .await;
    let (chat, asha, _) = room(&d).await;
    let parent =
        d.ok("tasks.create", json!({"title":"Prepare an offer","agent_id":asha,"about":about(&chat)})).await;
    let (parent, run) = (id(&parent), text(&parent, "run_id"));
    d.until(&run, "waiting").await;
    let all = d.ok("tasks.list", json!({})).await;
    let child = id(all.as_array().unwrap().iter().find(|t| t["title"] == "Collect quotes").unwrap());
    refused(&d, &parent, "still going on").await;
    refused(&d, &child, "still going on").await;

    // Stuck work has no turn of its own any more, but the agent who asked is told only when it ends.
    d.ok("tasks.update", json!({"id":child,"event":"stick","problem":"No prices"})).await;
    let work = text(&task(&d, &child).await, "run_id");
    d.ok("runs.stop", json!({ "id": work })).await;
    d.until(&work, "stopped").await;
    assert_eq!(task(&d, &child).await["state"], "stuck");
    refused(&d, &child, "agent is still waiting").await;

    let seen = task(&d, &child).await["updated_at"].clone();
    for who in [asha.as_str(), "agt_none"] {
        for (op, input) in [
            ("tasks.archive", json!({"id":child,"expected_update":seen})),
            ("tasks.restore", json!({ "id": child })),
        ] {
            assert!(testkit::agent(&d.k, who).call(op, input).await.is_err(), "{op}");
        }
    }
    d.ok("tasks.update", json!({"id":child,"event":"cancel"})).await;
    d.until(&run, "done").await;
    archive(&d, &child).await.unwrap();
    archive(&d, &parent).await.unwrap();
    assert_eq!(jobs(&d, &chat, Some("archived")).await["jobs"][0]["id"], parent);
}

#[tokio::test(flavor = "multi_thread")]
async fn finishing_a_prerequisite_never_starts_archived_work_and_restoring_leaves_the_start_to_a_person() {
    let d = Desk::new(Scripted::echo()).await;
    let (chat, asha, _) = room(&d).await;
    let first = id(&d.ok("tasks.create", json!({"title":"Agree a budget"})).await);
    let next = id(&d
        .ok(
            "tasks.create",
            json!({"title":"Book it","agent_id":asha,"depends_on":[first],"about":about(&chat)}),
        )
        .await);
    d.ok("tasks.update", json!({"id":first,"event":"cancel"})).await;
    assert_eq!(task(&d, &next).await["state"], "stuck");
    archive(&d, &next).await.unwrap();
    assert!(d.ok("tasks.board", json!({"focus":"needs_help"})).await["tasks"].as_array().unwrap().is_empty());

    d.ok("tasks.update", json!({"id":first,"event":"reopen"})).await;
    let done = d.ok("tasks.update", json!({"id":first,"event":"finish"})).await;
    assert_eq!(done["state"], "done");
    let kept = task(&d, &next).await;
    assert_eq!((&kept["state"], &kept["run_id"]), (&json!("stuck"), &Value::Null));

    let d = d.restart().await;
    let back = d.ok("tasks.restore", json!({ "id": next })).await;
    assert_eq!(
        (&back["state"], &back["problem"], &back["run_id"]),
        (&json!("todo"), &Value::Null, &Value::Null)
    );
    assert!(d.brain.seen().is_empty());
    let started = d.ok("tasks.delegate", json!({"id":next,"agent":asha})).await;
    d.until(&text(&started, "run_id"), "done").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_earlier_attempt_cannot_be_continued_while_its_task_is_archived() {
    let d = Desk::new(Scripted::new([fail(Code::InvalidInput, "Try again manually.")])).await;
    let (chat, asha, _) = room(&d).await;
    let made =
        d.ok("tasks.create", json!({"title":"Prepare a draft","agent_id":asha,"about":about(&chat)})).await;
    let (work, run) = (id(&made), text(&made, "run_id"));
    d.until(&run, "failed").await;
    archive(&d, &work).await.unwrap();
    let e = d.call("runs.resume", json!({ "id": run })).await.unwrap_err();
    assert_eq!(e.message, "This task is archived.");
    assert_eq!(d.run(&run).await["state"], "failed");
    assert_eq!(d.brain.seen().len(), 1);

    d.ok("tasks.restore", json!({ "id": work })).await;
    assert_eq!(jobs(&d, &chat, None).await["attention"], 1);
    d.brain.then([answer("Finished")]);
    d.ok("runs.resume", json!({ "id": run })).await;
    d.until(&run, "done").await;
    assert_eq!(task(&d, &work).await["state"], "done");
    let elsewhere = id(&d.ok("workspaces.create", json!({"name":"Other","kind":"business"})).await);
    let other = d.k.ctx(Actor::Owner, Some(&elsewhere));
    for (op, input) in
        [("tasks.archive", json!({"id":work,"expected_update":0})), ("tasks.restore", json!({ "id": work }))]
    {
        assert_eq!(other.call(op, input).await.unwrap_err().code, Code::NotFound, "{op}");
    }
}
