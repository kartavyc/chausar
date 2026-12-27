//! Conversations, messages and the queue.
mod common;
use chausar_kernel::Code;
use chausar_providers::runtime::{Capabilities, Usage};
use chausar_providers::testkit::{Scripted, Step, answer, call, say};
use common::*;
use serde_json::{Value, json};

#[tokio::test(flavor = "multi_thread")]
async fn a_message_gets_an_answer() {
    let note = call("fixture.note", json!({ "text": "x" }));
    let d = Desk::new(Scripted::new([say("Looking."), note, answer("Two leads.")])).await;
    let conv = d.chat().await;
    let sent = d.say(&conv, "How many leads?").await;
    assert_eq!(sent["delivery"], "started", "{sent}");
    let run = d.until(&text(&sent, "run_id"), "done").await;
    assert_eq!(run["result"], "Two leads.");
    assert_eq!(d.said(&conv).await, ["owner: How many leads?", "agent: Looking. | Two leads."]);
    let m = &d.ok("messages.list", json!({ "conversation_id": conv })).await[0];
    assert_eq!(m["provenance"], json!({ "provider": "scripted", "model": "scripted-1" }));
    assert_eq!(m["parts"][1]["state"], "done", "{m:#}");
    let c = d.ok("conversations.get", json!({ "id": conv })).await;
    assert_eq!((c["title"].as_str(), c["unread"].as_u64()), (Some("How many leads?"), Some(1)), "{c:#}");
    d.ok("conversations.read", json!({ "id": conv })).await;
    assert_eq!(d.ok("conversations.get", json!({ "id": conv })).await["unread"], 0);
}

async fn waiting(d: &Desk, conv: &str) -> Vec<String> {
    let q = d.ok("messages.queue", json!({ "conversation_id": conv })).await;
    q.as_array().into_iter().flatten().map(|m| text(m, "text")).collect()
}
#[tokio::test(flavor = "multi_thread")]
async fn the_queue_can_be_changed_and_survives_a_restart() {
    let d = Desk::new(Scripted::new([Step::Hang])).await;
    let conv = d.chat().await;
    let first = text(&d.say(&conv, "Begin").await, "run_id");
    d.turns(1).await;
    let mut ids = vec![];
    for t in ["one", "two", "three", "four"] {
        let q = json!({ "conversation_id": conv, "text": t, "mode": "queue" });
        let s = d.ok("messages.send", q).await;
        assert_eq!(s["delivery"], "queued");
        ids.push(text(&s, "message_id"));
    }
    assert_eq!(waiting(&d, &conv).await, ["one", "two", "three", "four"]);
    let order = json!({ "conversation_id": conv, "ids": [ids[2], ids[0], ids[1], ids[3]] });
    d.ok("messages.queue_reorder", order).await;
    d.ok("messages.queue_edit", json!({ "id": ids[0], "text": "one, but better" })).await;
    d.ok("messages.queue_cancel", json!({ "id": ids[1] })).await;
    d.brain.then([Step::Hang]);
    let d = d.restart().await;
    d.turns(2).await; // the first run was picked up again
    d.brain.then([answer("did three")]).then([answer("did one")]).then([answer("did four")]);
    assert_eq!(waiting(&d, &conv).await, ["three", "one, but better", "four"]);
    let r = d.run(&first).await;
    if r["state"] != "done" {
        d.ok("runs.stop", json!({ "id": first })).await;
    }
    let late = d.call("messages.queue_edit", json!({ "id": ids[1], "text": "too late" })).await;
    assert!(late.is_err());
    for i in [2, 0, 3] {
        d.ok("messages.queue_continue", json!({ "id": ids[i] })).await;
    }
    for _ in 0..300 {
        if waiting(&d, &conv).await.is_empty()
            && d.ok("conversations.get", json!({ "id": conv })).await["active"] == json!([])
        {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(15)).await;
    }
    let owner: Vec<String> = d.said(&conv).await.into_iter().filter(|s| s.starts_with("owner")).collect();
    assert_eq!(owner, ["owner: Begin", "owner: three", "owner: one, but better", "owner: four"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_paused_conversation_collects_messages_until_resumed() {
    let d = Desk::new(Scripted::echo()).await;
    let conv = d.chat().await;
    d.ok("conversations.pause", json!({ "id": conv })).await;
    let s = d.say(&conv, "Later").await;
    assert_eq!(
        (s["delivery"].as_str(), s["reason"].as_str()),
        (Some("queued"), Some("This conversation is paused."))
    );
    assert!(d.brain.seen().is_empty());
    d.ok("conversations.resume", json!({ "id": conv })).await;
    d.turns(1).await;
    assert!(d.heard().contains("Later"));
}

#[tokio::test(flavor = "multi_thread")]
async fn edits_keep_history_and_search_finds_words() {
    let d = Desk::new(Scripted::echo()).await;
    let conv = d.chat().await;
    let s = d.say(&conv, "The mango shipment leaves on Friday").await;
    d.until(&text(&s, "run_id"), "done").await;
    let m = text(&s, "message_id");
    d.ok("messages.edit", json!({ "id": m, "text": "The papaya shipment leaves on Monday" })).await;
    let h = d.ok("messages.history", json!({ "id": m })).await;
    assert_eq!(h[0]["text"], "The mango shipment leaves on Friday");
    let hits = d.ok("messages.search", json!({ "query": "papa" })).await;
    assert_eq!(hits[0]["message_id"], json!(m), "{hits:#}");
    let old = d.ok("messages.search", json!({ "query": "mango", "conversation_id": conv })).await;
    assert!(
        old.as_array().into_iter().flatten().all(|h| h["message_id"] != json!(m)),
        "the old words are gone: {old:#}"
    );
    for odd in ["\"", "*", "a AND (", "", "-- ;"] {
        d.ok("messages.search", json!({ "query": odd })).await;
    }
    d.ok("messages.react", json!({ "id": m, "emoji": "👍" })).await;
    d.ok("messages.pin", json!({ "id": m, "pinned": true })).await;
    let pinned = d.ok("messages.list", json!({ "conversation_id": conv, "pinned": true })).await;
    assert_eq!(pinned[0]["reactions"][0]["emoji"], "👍", "{pinned:#}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_branch_starts_from_a_point_and_leaves_the_rest_alone() {
    let d = Desk::new(Scripted::echo()).await;
    let conv = d.chat().await;
    let a = d.say(&conv, "Alpha").await;
    d.until(&text(&a, "run_id"), "done").await;
    let b = d.say(&conv, "Beta").await;
    d.until(&text(&b, "run_id"), "done").await;
    let side = id(&d.ok("conversations.branch", json!({ "id": conv, "message_id": a["message_id"] })).await);
    let s = d.say(&side, "Gamma").await;
    d.until(&text(&s, "run_id"), "done").await;
    let past: Vec<String> = d.brain.last().expect("a turn").history.iter().map(|p| p.text.clone()).collect();
    assert!(past.iter().any(|t| t.contains("Alpha")) && !past.iter().any(|t| t.contains("Beta")), "{past:?}");
    assert_eq!(d.said(&conv).await.len(), 4);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_long_conversation_is_summarised_and_carries_over_to_another_model() {
    let long = "The delivery to Pune needs two vans and a ramp. ".repeat(900);
    let d = Desk::new(Scripted::replying(|s| {
        vec![if s.system.contains("You keep the memory") {
            answer("SUMMARY: two vans and a ramp.")
        } else {
            answer("Noted.")
        }]
    }))
    .await;
    d.brain.can(Capabilities { sessions: false, compact: false, ..Default::default() });
    let conv = d.chat().await;
    for _ in 0..5 {
        let s = d.say(&conv, &long).await;
        d.until(&text(&s, "run_id"), "done").await;
    }
    let s = d.say(&conv, "What do we need?").await;
    d.until(&text(&s, "run_id"), "done").await;
    let last = d.brain.last().expect("a turn");
    assert!(last.history[0].text.contains("SUMMARY: two vans"), "{}", last.history[0].text);
    assert!(last.session.is_none());
    let c = d.ok("conversations.context", json!({ "id": conv })).await;
    assert!(c["messages_summarised"].as_u64().is_some_and(|n| n > 0), "{c:#}");
    assert!(d.said(&conv).await.len() >= 12, "nothing is removed from the transcript");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_full_window_is_compacted_by_the_runtime_itself() {
    let d = Desk::new(Scripted::echo()).await;
    d.brain.uses(Usage { context_tokens: Some(90_000), context_window: Some(100_000), ..Default::default() });
    let conv = d.chat().await;
    for t in ["a", "b"] {
        let s = d.say(&conv, t).await;
        d.until(&text(&s, "run_id"), "done").await;
    }
    assert_eq!(d.brain.compactions(), 1);
    let c = d.ok("conversations.context", json!({ "id": conv })).await;
    assert_eq!(c["agents"][0]["percent"], 90, "{c:#}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_second_turn_continues_the_session_and_is_told_only_what_is_new() {
    let d = Desk::new(Scripted::echo()).await;
    let conv = d.chat().await;
    for t in ["First thing", "Second thing"] {
        let s = d.say(&conv, t).await;
        d.until(&text(&s, "run_id"), "done").await;
    }
    let last = d.brain.last().expect("a turn");
    assert!(last.session.is_some());
    assert!(last.text().contains("Second thing") && !last.text().contains("First thing"), "{}", last.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn agents_are_made_copied_moved_and_put_away() {
    let d = Desk::new(Scripted::echo()).await;
    let a = d.ok("agents.create", json!({ "name": "Asha", "role": "Bookkeeper", "folder": "Money", "instructions": "Be exact.", "tools": ["files.*"] })).await;
    assert_eq!(
        d.call("agents.create", json!({ "name": "asha" })).await.expect_err("taken").code,
        Code::Conflict
    );
    let copy = d.ok("agents.duplicate", json!({ "id": a["id"] })).await;
    assert_ne!(copy["name"], a["name"]);
    let out = d.ok("agents.export", json!({ "ids": [a["id"]] })).await;
    let back = d.ok("agents.import", json!({ "bundle": out })).await;
    assert_eq!(back["agents"][0]["role"], "Bookkeeper", "{back:#}");
    assert_ne!(back["agents"][0]["id"], a["id"]);
    d.ok("agents.archive", json!({ "id": a["id"] })).await;
    let names = |v: Value| v.as_array().map(Vec::len).unwrap_or(0);
    assert_eq!(names(d.ok("agents.list", json!({})).await), 3);
    assert_eq!(names(d.ok("agents.list", json!({ "include_archived": true })).await), 4);
    let lead = d.ok("agents.lead", json!({})).await;
    assert_eq!(lead["name"], "Chausar");
    assert!(d.call("agents.archive", json!({ "id": lead["id"] })).await.is_err());
    assert!(names(d.ok("agents.templates", json!({})).await) >= 5);
}

/// The answer comes while the turn that asked is still going. What the turn saves when it ends must
/// not bring the open question back.
#[tokio::test(flavor = "multi_thread")]
async fn an_answer_during_the_turn_that_asked_stays() {
    use chausar_providers::testkit::Step;
    let ask = call("messages.ask", json!({ "question": "Which colour?", "options": ["Red", "Blue"] }));
    let d = Desk::new(Scripted::new([ask, Step::AwaitSteer, answer("Blue it is.")])).await;
    d.brain.then([answer("Blue, as you said.")]);
    let conv = d.chat().await;
    let run = text(&d.say(&conv, "Paint it").await, "run_id");
    let question = || async {
        let page = d.ok("messages.list", json!({ "conversation_id": conv })).await;
        let list = page["messages"].as_array().or(page.as_array()).cloned().unwrap_or_default();
        let mut parts = list.iter().flat_map(|m| m["parts"].as_array().cloned().unwrap_or_default());
        parts.find(|p| p["type"] == "question")
    };
    d.until(&run, "working").await;
    let mut q = None;
    while q.is_none() && d.run(&run).await["state"] == "working" {
        q = question().await;
    }
    let q = q.expect("a question while it works");
    d.ok("messages.answer", json!({ "id": q["id"], "answer": "Blue" })).await;
    d.say(&conv, "Are you there?").await;
    d.until(&run, "done").await;
    assert_eq!(question().await.expect("still there")["answer"], "Blue");
}

#[tokio::test(flavor = "multi_thread")]
async fn stop_holds_edits_and_waiting_messages_until_each_author_releases_them() {
    use chausar_kernel::{Actor, Role};
    let d = Desk::new(Scripted::new([Step::Hang])).await;
    let conv = d.chat().await;
    let begin = d.say(&conv, "Begin").await;
    d.turns(1).await;
    let mut ids = Vec::new();
    for t in ["first", "second"] {
        let m = d.ok("messages.send", json!({"conversation_id":conv,"text":t,"mode":"queue"})).await;
        ids.push(text(&m, "message_id"));
    }
    d.ok("messages.queue_hold", json!({"id":ids[0]})).await;
    d.ok("runs.stop", json!({"conversation_id":conv})).await;
    let d = d.restart().await;
    let items = d.ok("messages.queue", json!({"conversation_id":conv})).await;
    assert_eq!(items[0]["state"], "after_stop");
    assert_eq!(items[1]["state"], "after_stop");
    let ws = chausar_kernel::testkit::first_workspace(&d.k);
    let other = d.k.ctx(Actor::Person { device_id: "dev_other".into(), role: Role::Member }, Some(&ws));
    for (op, input) in [
        ("messages.queue_continue", json!({"id":ids[1]})),
        ("messages.queue_reorder", json!({"conversation_id":conv,"ids":[ids[1],ids[0]]})),
    ] {
        assert_eq!(other.call(op, input).await.unwrap_err().code, Code::Denied);
    }
    assert!(d.call("messages.queue_release", json!({"id":ids[0]})).await.is_err());
    let stale =
        json!({"id":ids[1],"expected_run_id":begin["run_id"],"expected_turn":1,"expected_text":"second"});
    assert_eq!(d.call("messages.queue_now", stale).await.unwrap_err().code, Code::Conflict);
    d.ok("messages.queue_edit", json!({"id":ids[0],"text":"edited"})).await;
    d.brain.then([answer("corrected")]).then([answer("second done")]);
    let correction = d.say(&conv, "new instruction").await;
    assert_eq!(correction["delivery"], "started");
    d.until(&text(&correction, "run_id"), "done").await;
    assert_eq!(waiting(&d, &conv).await, ["edited", "second"]);
    assert!(!d.heard().contains("edited"));
    d.ok("messages.queue_continue", json!({"id":ids[1]})).await;
    assert!(d.call("messages.queue_continue", json!({"id":ids[1]})).await.is_err());
    d.turns(3).await;
    assert_eq!(waiting(&d, &conv).await, ["edited"]);
    let messages = d.said(&conv).await.into_iter().filter(|s| s.starts_with("owner")).collect::<Vec<_>>();
    assert_eq!(messages, ["owner: Begin", "owner: new instruction", "owner: second"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn saved_member_input_never_runs_when_no_device_registry_can_verify_it() {
    use chausar_kernel::{Actor, Role};
    let d = Desk::new(Scripted::echo()).await;
    let ws = chausar_kernel::testkit::first_workspace(&d.k);
    let member = d.k.ctx(Actor::Person { device_id: "dev_old".into(), role: Role::Member }, Some(&ws));
    let conv = d.chat().await;
    d.ok("conversations.pause", json!({"id":conv})).await;
    member
        .call("messages.send", json!({"conversation_id":conv,"text":"retired member request"}))
        .await
        .unwrap();
    d.say(&conv, "owner request").await;
    assert_eq!(waiting(&d, &conv).await, ["retired member request", "owner request"]);
    let d = d.restart().await;
    d.ok("conversations.resume", json!({"id":conv})).await;
    d.turns(1).await;
    assert!(d.heard().contains("owner request"));
    assert!(!d.heard().contains("retired member request"));
    assert!(waiting(&d, &conv).await.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_delayed_stop_cannot_stop_the_next_reply_or_hold_its_queue() {
    let d = Desk::new(Scripted::new([Step::Hang])).await;
    let conv = d.chat().await;
    let first = text(&d.say(&conv, "Begin").await, "run_id");
    d.turns(1).await;
    let stop = json!({"conversation_id":conv,"expected_run_ids":[first]});
    d.ok("runs.stop", stop.clone()).await;
    d.brain.then([Step::Hang]);
    let next = text(&d.say(&conv, "Correction").await, "run_id");
    d.turns(2).await;
    d.ok("messages.send", json!({"conversation_id":conv,"text":"Later","mode":"queue"})).await;
    assert_eq!(d.call("runs.stop", stop).await.unwrap_err().code, Code::Conflict);
    assert_eq!(d.run(&next).await["state"], "working");
    let queue = json!({"conversation_id":conv});
    assert_eq!(d.ok("messages.queue", queue.clone()).await[0]["state"], "waiting");
    d.ok("runs.stop", json!({"conversation_id":conv,"expected_run_ids":[next]})).await;
    assert_eq!(d.ok("messages.queue", queue).await[0]["state"], "after_stop");
}

#[tokio::test(flavor = "multi_thread")]
async fn stopping_a_group_requires_the_whole_current_set_in_any_order() {
    let d = Desk::new(Scripted::new([Step::Hang])).await;
    d.brain.then([Step::Hang]);
    let (a, b) = (d.agent("Asha").await, d.agent("Ravi").await);
    let conv =
        id(&d.ok("conversations.create", json!({"kind":"group","title":"Shop","agent_ids":[a,b]})).await);
    d.ok("messages.send", json!({"conversation_id":conv,"text":"Begin","to":[a,b]})).await;
    d.turns(1).await;
    let group = d.ok("conversations.get", json!({"id":conv})).await;
    let mut ids: Vec<_> = group["active"].as_array().unwrap().iter().map(id).collect();
    assert_eq!(ids.len(), 2);
    for stale in [vec![&ids[0]], vec![&ids[0], &ids[0]]] {
        let guard = json!({"conversation_id":conv,"expected_run_ids":stale});
        assert_eq!(d.call("runs.stop", guard).await.unwrap_err().code, Code::Conflict);
    }
    ids.reverse();
    let done = d.ok("runs.stop", json!({"conversation_id":conv,"expected_run_ids":ids})).await;
    assert_eq!(done["stopped"], 2);
    assert_eq!(d.ok("conversations.get", json!({"id":conv})).await["active"], json!([]));
}

#[tokio::test(flavor = "multi_thread")]
async fn stopping_a_workspace_requires_the_same_open_runs_as_the_confirmation() {
    let d = Desk::new(Scripted::new([Step::Hang])).await;
    d.brain.then([Step::Hang]);
    let a = d.chat().await;
    let ira = d.agent("Ira").await;
    let b = id(&d.ok("conversations.create", json!({"agent_ids":[ira]})).await);
    let first = text(&d.say(&a, "First job").await, "run_id");
    d.turns(1).await;
    let stale = json!({"all":true,"expected_run_ids":[first]});
    let second = text(&d.say(&b, "Second job").await, "run_id");
    let mixed = json!({"all":true,"conversation_id":a,"expected_run_ids":[first]});
    for guard in [stale, mixed] {
        assert_eq!(d.call("runs.stop", guard).await.unwrap_err().code, Code::Conflict);
        assert_eq!(d.run(&first).await["state"], "working");
        // The second agent may be queued behind the first, depending on the worker limit.
        let open = d.ok("runs.list", json!({"open":true})).await;
        let ids = open.as_array().unwrap().iter().map(id).collect::<Vec<_>>();
        assert_eq!(ids.len(), 2);
        assert!(ids.contains(&first) && ids.contains(&second));
    }
    let guard = json!({"all":true,"expected_run_ids":[second,first]});
    assert_eq!(d.ok("runs.stop", guard).await["stopped"], 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_second_window_cannot_replace_release_or_discard_a_newer_queue_edit() {
    let d = Desk::new(Scripted::new([])).await;
    let conv = d.chat().await;
    d.ok("conversations.pause", json!({"id":conv})).await;
    let id = d.say(&conv, "Before").await["message_id"].clone();
    let first = json!({"id":id,"seen":{"text":"Before","state":"waiting"}});
    let held = json!({"id":id,"seen":{"text":"Before","state":"held"}});
    d.ok("messages.queue_hold", first.clone()).await;
    let mut change = held.clone();
    change["text"] = json!("After");
    d.ok("messages.queue_edit", change.clone()).await;
    change["text"] = json!("Stale wording");
    for (name, args) in [
        ("messages.queue_edit", change.clone()),
        ("messages.queue_cancel", first.clone()),
        ("messages.queue_hold", first),
    ] {
        assert_eq!(d.call(name, args).await.unwrap_err().code, Code::Conflict);
    }
    d.ok("messages.queue_hold", json!({"id":id,"seen":{"state":"waiting","text":"After"}})).await;
    assert_eq!(d.call("messages.queue_release", held).await.unwrap_err().code, Code::Conflict);
    assert_eq!(d.call("messages.queue_edit", change).await.unwrap_err().code, Code::Conflict);
    let list = d.ok("messages.queue", json!({"conversation_id":conv})).await;
    assert_eq!(list[0]["state"], "held");
    assert_eq!(list[0]["text"], "After");
    d.ok("messages.queue_release", json!({"id":id,"seen":{"state":"held","text":"After"}})).await;
    assert_eq!(waiting(&d, &conv).await, ["After"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_agent_edit_only_needs_the_same_text_for_the_field_being_changed() {
    let d = Desk::new(Scripted::new([])).await;
    let a = d.ok("agents.create", json!({"name":"Reporter"})).await;
    let agent = &a["id"];
    for field in ["instructions", "role", "description", "personality", "folder", "name"] {
        let value = format!("New {field}");
        let key = format!("expected_{field}");
        let expected = a[field].as_str().unwrap_or("");
        d.ok("agents.update", json!({"id":agent,(field):value,(key.as_str()):expected})).await;
        let stale = json!({"id":agent,(field):"Another text",(key.as_str()):expected});
        assert_eq!(d.call("agents.update", stale).await.unwrap_err().code, Code::Conflict);
        let saved = d.ok("agents.get", json!({"id":agent})).await;
        assert_eq!(saved[field], value);
    }
}
