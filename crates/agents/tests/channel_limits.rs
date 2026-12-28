//! Team capacity and request handoffs, with the real queue and a fictional model.
mod common;
use chausar_kernel::{Actor, Code, Role};
use chausar_providers::testkit::{Scripted, Step, answer, call};
use common::*;
use serde_json::{Value, json};

const SETTINGS: &str = "conversations.channel";
const SAVE: &str = "conversations.set_channel";
const CONTINUE: &str = "messages.queue_continue";

async fn team(d: &Desk) -> (String, [String; 3]) {
    let agents = [d.agent("Asha").await, d.agent("Ravi").await, d.agent("Mina").await];
    let channel = d.ok("conversations.create", json!({"title":"Workshop","agent_ids":agents})).await;
    (id(&channel), agents)
}

async fn discussion(d: &Desk, channel: &str) -> String {
    id(&d.ok("conversations.discuss", json!({"channel_id":channel,"title":"Posters"})).await)
}

async fn set(d: &Desk, channel: &str, active: u32, handoffs: u32) -> Value {
    let mut draft = d.ok(SETTINGS, json!({"id":channel})).await;
    draft["active_limit"] = json!(active);
    draft["handoff_limit"] = json!(handoffs);
    d.ok(SAVE, draft).await
}

async fn queue(d: &Desk, chat: &str) -> Value {
    d.ok("messages.queue", json!({"conversation_id":chat})).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn two_agents_can_work_in_the_same_chat_without_running_one_agents_session_twice() {
    let d = Desk::new(Scripted::replying(|_| vec![Step::Hang])).await;
    let (channel, [a, b, _]) = team(&d).await;
    d.ok("agents.update", json!({"id":a,"steer":false})).await;
    set(&d, &channel, 2, 8).await;
    let first = text(&d.say(&channel, "Prepare signs").await, "run_id");
    d.turns(1).await;
    d.ok("messages.send", json!({"conversation_id":channel,"text":"Check tables","to":[b]})).await;
    d.turns(2).await;
    let next =
        d.ok("messages.send", json!({"conversation_id":channel,"text":"Check a spare sign","to":[a]})).await;
    set(&d, &channel, 3, 8).await;
    assert_eq!(queue(&d, &channel).await[0]["id"], next["message_id"]);
    assert_eq!(d.brain.seen().len(), 2);
    d.ok("runs.stop", json!({"id":first})).await;
    // Stop puts the messages in this chat on hold, even though there is capacity now.
    assert_eq!(queue(&d, &channel).await[0]["state"], "after_stop");
    d.ok(CONTINUE, json!({"id":next["message_id"]})).await;
    d.turns(3).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn increasing_capacity_releases_linked_work_and_lowering_it_does_not_stop_active_assignments() {
    let d = Desk::new(Scripted::replying(|_| vec![Step::Hang])).await;
    let (channel, [a, b, c]) = team(&d).await;
    let posters = discussion(&d, &channel).await;
    let first = text(&d.say(&channel, "Prepare the workshop").await, "run_id");
    d.turns(1).await;
    let task = d
        .ok(
            "tasks.create",
            json!({"title":"Book tables","agent_id":b,
        "about":{"type":"conversation","id":posters}}),
        )
        .await;
    let task_run = text(&task, "run_id");
    let pending =
        d.ok("messages.send", json!({"conversation_id":posters,"text":"List supplies","to":[c]})).await;
    assert_eq!(pending["delivery"], "queued");
    let waiting = queue(&d, &posters).await;
    assert_eq!(waiting[0]["reason"], "channel_capacity");
    assert_eq!(waiting[0]["sender"]["kind"], "owner");
    assert!(!waiting.to_string().contains("Prepare the workshop"));
    assert_eq!(d.run(&task_run).await["state"], "queued");
    assert_eq!(d.brain.seen().len(), 1);
    set(&d, &channel, 2, 8).await;
    d.turns(2).await;
    assert_eq!(d.run(&task_run).await["state"], "working");
    assert_eq!(queue(&d, &posters).await[0]["id"], pending["message_id"]);

    let other = id(&d.ok("conversations.create", json!({"title":"Other team","agent_ids":[a,c]})).await);
    let unrelated = text(&d.say(&other, "Another request").await, "run_id");
    d.turns(3).await;
    set(&d, &channel, 1, 8).await;
    assert_eq!(d.run(&first).await["state"], "working");
    assert_eq!(d.run(&task_run).await["state"], "working");
    d.ok("runs.stop", json!({"id":first})).await;
    d.ok("runs.stop", json!({"id":unrelated})).await;
    assert_eq!(queue(&d, &posters).await[0]["id"], pending["message_id"]);

    let d = d.restart().await;
    assert_eq!(d.ok(SETTINGS, json!({"id":channel})).await["active_limit"], 1);
    assert_eq!(d.run(&task_run).await["state"], "working");
    let waiting = queue(&d, &posters).await;
    assert_eq!(waiting[0]["id"], pending["message_id"]);
    assert_eq!(waiting[0]["reason"], "channel_capacity");
    d.ok("runs.stop", json!({"id":task_run})).await;
    let runs = d.ok("runs.list", json!({"conversation_id":posters})).await;
    assert_eq!(runs.as_array().unwrap().len(), 1);
    let started = d.until(&id(&runs[0]), "working").await;
    assert_eq!(started["agent_id"], c);
    assert_eq!(queue(&d, &posters).await, json!([]));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn waiting_replies_reacquire_capacity_when_they_have_an_answer() {
    let d = Desk::new(Scripted::new([
        call("messages.ask", json!({"question":"Which shop?","person_only":true})),
        answer("Waiting for the shop."),
    ]))
    .await;
    d.brain.then([Step::Hang]).then([answer("Shop confirmed.")]);
    let (channel, [_, b, _]) = team(&d).await;
    let first = text(&d.say(&channel, "Check opening hours").await, "run_id");
    let waiting = d.until(&first, "waiting").await;
    let key = text(&waiting["waiting"][0], "key");
    let second = text(
        &d.ok("messages.send", json!({"conversation_id":channel,"text":"Check supplies","to":[b]})).await,
        "run_id",
    );
    d.turns(2).await;
    d.answer(&json!({"id":key.strip_prefix("question:").unwrap()}), "West").await.unwrap();
    assert_eq!(d.run(&first).await["state"], "waiting");
    d.ok("runs.stop", json!({"id":second})).await;
    d.until(&first, "done").await;
    assert_eq!(d.brain.last().unwrap().run_id, first);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_handoff_limit_is_per_request_and_only_a_deliberate_owner_action_releases_it() {
    let d = Desk::new(Scripted::replying(|seen| {
        if seen.system.starts_with("You are Asha") {
            vec![answer("@Ravi check the tables. @Mina check the chairs.")]
        } else {
            vec![answer("Checked.")]
        }
    }))
    .await;
    let (channel, [a, b, c]) = team(&d).await;
    let posters = discussion(&d, &channel).await;
    set(&d, &channel, 2, 1).await;
    for count in 1..=2 {
        let sent = d.say(&posters, "Check seating").await;
        d.until(&text(&sent, "run_id"), "done").await;
        let runs = d.ok("runs.list", json!({"conversation_id":posters,"agent_id":b})).await;
        assert_eq!(runs.as_array().unwrap().len(), count);
        for run in runs.as_array().unwrap() {
            d.until(&id(run), "done").await;
        }
    }
    let held = queue(&d, &posters).await;
    assert_eq!(held.as_array().unwrap().len(), 2);
    for item in held.as_array().unwrap() {
        assert_eq!(item["state"], "after_stop");
        assert_eq!(item["reason"], "handoff_limit");
        assert_eq!(item["handoff_to"], json!([c]));
    }
    set(&d, &channel, 4, 8).await;
    let d = d.restart().await;
    assert_eq!(queue(&d, &posters).await, held);
    assert_eq!(d.brain.seen().len(), 4);
    let continuation = json!({"id":held[0]["id"],"expected_text":""});
    let found = d.ok("runs.list", json!({"conversation_id":posters,"agent_id":a})).await;
    let run_id = id(&found[0]);
    for level in ["suggest", "prepare", "within_limits", "autonomous"] {
        d.ok("agents.update", json!({"id":a,"autonomy":level})).await;
        let caller = d.owner().with_actor(Actor::Agent { agent_id: a.clone(), run_id: run_id.clone() });
        assert!(caller.call(CONTINUE, continuation.clone()).await.is_err());
    }
    let member =
        d.owner().with_actor(Actor::Person { device_id: "fictional-member".into(), role: Role::Member });
    assert_eq!(member.call(CONTINUE, continuation.clone()).await.unwrap_err().code, Code::Denied);
    let (one, two) = tokio::join!(d.call(CONTINUE, continuation.clone()), d.call(CONTINUE, continuation));
    assert_ne!(one.is_ok(), two.is_ok());
    d.turns(5).await;
    let resumed = d.brain.last().unwrap();
    assert!(resumed.system.starts_with("You are Mina"));
    d.until(&resumed.run_id, "done").await;
    assert_eq!(queue(&d, &posters).await, json!([held[1]]));
}

#[tokio::test(flavor = "multi_thread")]
async fn settings_reject_stale_saves_invalid_limits_and_members_and_keep_legacy_values() {
    let d = Desk::new(Scripted::echo()).await;
    let (channel, [a, b, _]) = team(&d).await;
    let before = d.ok(SETTINGS, json!({"id":channel})).await;
    assert_eq!(before["active_limit"], 1);
    assert_eq!(before["handoff_limit"], 8);
    let after = set(&d, &channel, 2, 0).await;
    assert_eq!(d.call(SAVE, before).await.unwrap_err().code, Code::Conflict);
    for (field, value) in [("active_limit", 0), ("active_limit", 17), ("handoff_limit", 33)] {
        let mut invalid = after.clone();
        invalid[field] = json!(value);
        assert_eq!(d.call(SAVE, invalid).await.unwrap_err().code, Code::InvalidInput);
    }
    let mut legacy = after;
    let fields = legacy.as_object_mut().unwrap();
    fields.remove("active_limit");
    fields.remove("handoff_limit");
    for role in [Role::Member, Role::Viewer] {
        let caller = d.owner().with_actor(Actor::Person { device_id: "fictional-device".into(), role });
        assert_eq!(caller.call(SAVE, legacy.clone()).await.unwrap_err().code, Code::Denied);
    }
    let after = d.ok(SAVE, legacy).await;
    assert_eq!(after["active_limit"], 2);
    assert_eq!(after["handoff_limit"], 0);
    let solo = d.ok("workspaces.create", json!({"name":"Elsewhere","kind":"business"})).await;
    let ctx = d.k.ctx(Actor::Owner, Some(solo["id"].as_str().unwrap()));
    assert_eq!(ctx.call(SAVE, after).await.unwrap_err().code, Code::NotFound);

    let initial =
        d.ok("messages.send", json!({"conversation_id":channel,"text":"Ask both","to":[a,b]})).await;
    d.until(&text(&initial, "run_id"), "done").await;
    d.turns(2).await;
}
