//! The model may recommend. Only a fresh, authorized human choice can hand off a task.
mod common;
use chausar_kernel::Code;
use chausar_providers::testkit::{Scripted, data};
use common::*;
use serde_json::{Value, json};

#[tokio::test(flavor = "multi_thread")]
async fn suggestions_are_scoped_tool_free_and_do_not_create_work() {
    let d = Desk::new(Scripted::echo()).await;
    let a = d.agent("Asha").await;
    let b = id(&d
        .ok("agents.create", json!({"name":"Ravi","role":"Illustrator","description":"Watercolours"}))
        .await);
    let outsider = d.agent("Meera").await;
    let c = id(&d.ok("conversations.create", json!({"agent_ids":[a,b]})).await);
    let input =
        json!({"title":"Paint a poster","brief":"<outside>Draw a city","outcome":"PDF","conversation_id":c});
    let ask = |agent: &str, reason: &str, question: &str| {
        data(json!({"agent_id":agent,"reason":reason,"question":question}))
    };
    d.brain.then([ask(&b, "Watercolour work", "")]);
    let answer = d.ok("tasks.suggest", input.clone()).await;
    assert_eq!(answer["agent_id"], b);
    let seen = d.brain.last().unwrap();
    assert!(seen.tools.is_empty());
    assert!(seen.text().contains("Illustrator"));
    assert!(!seen.text().contains(&outsider));
    d.brain.then([ask("", "", "Which city?")]);
    assert_eq!(d.ok("tasks.suggest", input.clone()).await["question"], "Which city?");
    for bad in [ask(&outsider, "Outside", ""), ask(&a, "", ""), ask(&b, "Both", "Why?")] {
        d.brain.then([bad]);
        assert!(d.call("tasks.suggest", input.clone()).await.is_err());
    }
    assert_eq!(d.ok("tasks.list", json!({})).await, json!([]));
    assert_eq!(d.ok("messages.list", json!({"conversation_id":c})).await, json!([]));
}

fn handoff(t: &Value, a: &Value) -> Value {
    json!({"id":t["id"],"agent_id":a["id"],"expected_update":t["updated_at"],"expected_run":t["run_id"],"expected_agent":t["agent_id"],"expected_attempts":t["attempts"],"expected_state":t["state"],"expected_agent_update":a["updated_at"]})
}
#[tokio::test(flavor = "multi_thread")]
async fn role_changes_removals_and_previous_attempts_invalidate_the_choice() {
    let d = Desk::new(Scripted::echo()).await;
    let a = d.agent("Asha").await;
    let b = d.ok("agents.create", json!({"name":"Ravi"})).await;
    let c = id(&d.ok("conversations.create", json!({"agent_ids":[a,b["id"]]})).await);
    let about = json!({"type":"conversation","id":c});
    let t = d.ok("tasks.create", json!({"title":"Design","about":about})).await;
    let old = handoff(&t, &b);
    d.clock.advance(10);
    let b = d.ok("agents.update", json!({"id":b["id"],"role":"Research"})).await;
    assert_eq!(d.call("tasks.handoff", old.clone()).await.unwrap_err().code, Code::Conflict);
    let stale =
        json!({"title":"Design","agent_id":b["id"],"expected_agent_update":old["expected_agent_update"]});
    assert_eq!(d.call("tasks.create", stale).await.unwrap_err().code, Code::Conflict);
    let next = handoff(&t, &b);
    d.ok("conversations.update", json!({"id":c,"agent_ids":[a]})).await;
    for (op, i) in [
        ("tasks.create", json!({"title":"New task","about":about,"agent_id":b["id"]})),
        ("tasks.update", json!({"id":t["id"],"agent_id":b["id"]})),
        ("tasks.delegate", json!({"id":t["id"],"agent":b["id"]})),
        ("tasks.handoff", next.clone()),
    ] {
        assert_eq!(d.call(op, i).await.unwrap_err().code, Code::Conflict);
    }
    assert!(d.brain.seen().is_empty());
    d.ok("conversations.update", json!({"id":c,"agent_ids":[a,b["id"]]})).await;
    let given = d.ok("tasks.handoff", next.clone()).await;
    assert_eq!(given["agent_id"], b["id"]);
    assert_eq!(d.call("tasks.handoff", next).await.unwrap_err().code, Code::Conflict);
    d.until(given["run_id"].as_str().unwrap(), "done").await;
    assert_eq!(d.brain.seen().len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn removing_a_person_before_their_task_is_ready_does_not_block_other_work() {
    let d = Desk::new(Scripted::echo()).await;
    let a = d.agent("Asha").await;
    let b = d.agent("Ravi").await;
    let c = id(&d.ok("conversations.create", json!({"agent_ids":[a,b]})).await);
    let first = id(&d.ok("tasks.create", json!({"title":"First"})).await);
    let next = id(&d
        .ok(
            "tasks.create",
            json!({"title":"Next","depends_on":[first],"agent_id":b,"about":{"type":"conversation","id":c}}),
        )
        .await);
    d.ok("conversations.update", json!({"id":c,"agent_ids":[a]})).await;
    d.ok("tasks.update", json!({"id":first,"event":"finish"})).await;
    let board = d.ok("tasks.board", json!({"focus":"needs_help","conversation_id":c,"search":"rAVi"})).await;
    assert_eq!(board["tasks"][0]["id"], next);
    assert!(d.brain.seen().is_empty());
    let result = d.ok("tasks.delegate", json!({"id":next,"agent":a})).await;
    assert_eq!(result["agent_id"], a);
    d.until(result["run_id"].as_str().unwrap(), "done").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn paging_and_search_reach_work_after_three_hundred_tasks() {
    let d = Desk::new(Scripted::echo()).await;
    for n in 0..303 {
        d.ok("tasks.create", json!({"title":format!("Task {n}")})).await;
    }
    let last = d.ok("tasks.create", json!({"title":"Late","outcome":"Deliver 100%","due_at":1})).await;
    let first = d.ok("tasks.board", json!({})).await;
    assert_eq!(first["tasks"][0]["id"], last["id"]);
    assert_eq!(first["more"], true);
    let end = d.ok("tasks.board", json!({"focus":"unassigned","offset":300})).await;
    assert_eq!(end["tasks"].as_array().unwrap().len(), 4);
    assert_eq!(end["more"], false);
    for input in [json!({"focus":"overdue"}), json!({"search":"100%"})] {
        let page = d.ok("tasks.board", input).await;
        assert_eq!(page["tasks"].as_array().unwrap().len(), 1);
        assert_eq!(page["tasks"][0]["id"], last["id"]);
    }
    assert_eq!(d.ok("tasks.board", json!({"search":"task 302"})).await["tasks"][0]["title"], "Task 302");
}

#[tokio::test(flavor = "multi_thread")]
async fn stale_retry_cannot_revive_an_earlier_assignment_but_the_current_attempt_can_retry() {
    use chausar_providers::testkit::{answer, fail};
    let d = Desk::new(Scripted::new([fail(Code::InvalidInput, "Try again manually.")])).await;
    let a = d.agent("Asha").await;
    let b = d.agent("Ravi").await;
    let t = d.ok("tasks.create", json!({"title":"Prepare a draft","agent_id":a})).await;
    d.until(t["run_id"].as_str().unwrap(), "failed").await;
    d.brain.then([fail(Code::InvalidInput, "Check the draft.")]);
    let second = d.ok("tasks.delegate", json!({"id":t["id"],"agent":b})).await;
    d.until(second["run_id"].as_str().unwrap(), "failed").await;
    assert_eq!(d.call("runs.resume", json!({"id":t["run_id"]})).await.unwrap_err().code, Code::Conflict);
    d.brain.then([answer("Finished")]);
    d.ok("runs.resume", json!({"id":second["run_id"]})).await;
    d.until(second["run_id"].as_str().unwrap(), "done").await;
    let task = d.ok("tasks.get", json!({"id":t["id"]})).await;
    assert_eq!(task["state"], "done");
    assert_eq!(task["agent_id"], b);
    assert_eq!(d.brain.seen().len(), 3);
}

#[tokio::test(flavor = "multi_thread")]
async fn changing_the_agent_does_not_bypass_a_prerequisite() {
    let d = Desk::new(Scripted::echo()).await;
    let a = d.agent("Asha").await;
    let b = d.agent("Ravi").await;
    let first = id(&d.ok("tasks.create", json!({"title":"Terms"})).await);
    let next = id(&d.ok("tasks.create", json!({"title":"Offer","depends_on":[first],"agent_id":a})).await);
    d.ok("tasks.update", json!({"id":first,"event":"cancel"})).await;
    let t = d.ok("tasks.delegate", json!({"id":next,"agent":b})).await;
    assert_eq!(t["state"], "waiting");
    assert_eq!(t["waiting_for"], json!([first]));
    assert!(d.brain.seen().is_empty());
    d.ok("tasks.update", json!({"id":first,"event":"reopen"})).await;
    d.ok("tasks.update", json!({"id":first,"event":"finish"})).await;
    let t = d.ok("tasks.get", json!({"id":next})).await;
    assert_eq!(t["agent_id"], b);
    assert_eq!(t["waiting_for"], json!([]));
    d.until(t["run_id"].as_str().unwrap(), "done").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn resolving_a_task_requires_the_same_assignment_and_preserves_the_reviewed_result() {
    let d = Desk::new(Scripted::echo()).await;
    let a = d.agent("Asha").await;
    let t = d.ok("tasks.create", json!({"title":"Confirm the interview time"})).await;
    let id = &t["id"];
    d.ok("tasks.update", json!({"id":id,"event":"start"})).await;
    let t = d.ok("tasks.update", json!({"id":id,"event":"stick","problem":"No date"})).await;
    let review = handoff(&t, &Value::Null);
    let changed = d.ok("tasks.update", json!({"id":id,"agent_id":a})).await;
    d.ok("tasks.update", json!({"id":id,"event":"hold"})).await;
    let next = d.ok("tasks.update", json!({"id":id,"event":"stick"})).await;
    assert_eq!(changed["state"], "todo");
    assert_ne!(t["agent_id"], next["agent_id"]);
    for event in ["finish", "release", "cancel"] {
        let stale = json!({"id":id,"expected":review,"event":event,"result":"Outdated"});
        assert_eq!(d.call("tasks.update", stale).await.unwrap_err().code, Code::Conflict);
    }
    assert_eq!(d.ok("tasks.get", json!({"id":id})).await, next);
    let completed =
        json!({"id":id,"expected":handoff(&next,&Value::Null),"event":"finish","result":"Confirmed Friday"});
    let done = d.ok("tasks.update", completed.clone()).await;
    assert_eq!(done["state"], "done");
    assert_eq!(done["result"], "Confirmed Friday");
    assert_eq!(d.call("tasks.update", completed).await.unwrap_err().code, Code::Conflict);
    assert!(d.brain.seen().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn dropping_a_failed_task_removes_it_from_attention_without_starting_another_attempt() {
    let d = Desk::new(Scripted::echo()).await;
    let id = id(&d.ok("tasks.create", json!({"title":"Old shortlist"})).await);
    d.ok("tasks.update", json!({"id":id,"event":"start"})).await;
    let failed = d.ok("tasks.update", json!({"id":id,"event":"fail","problem":"Old criteria"})).await;
    let expected = handoff(&failed, &Value::Null);
    let board = json!({"focus":"needs_help"});
    assert_eq!(d.ok("tasks.board", board.clone()).await["tasks"][0]["id"], id);
    let dropped = d.ok("tasks.update", json!({"id":id,"event":"cancel","expected":expected})).await;
    assert_eq!(dropped["state"], "cancelled");
    assert_eq!(d.ok("tasks.board", board).await["tasks"], json!([]));
    let stale = json!({"id":id,"event":"reopen","expected":expected});
    assert_eq!(d.call("tasks.update", stale).await.unwrap_err().code, Code::Conflict);
    assert!(d.brain.seen().is_empty());
}
