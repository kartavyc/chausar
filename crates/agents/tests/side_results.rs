mod common;
use chausar_kernel::{Actor, Code, Role};
use chausar_providers::testkit::{Scripted, Step, answer, say};
use common::*;
use serde_json::{Value, json};

const START: &str = "messages.start_side_work";
const RESULT: &str = "messages.side_result";

async fn side(d: &Desk, parent: &str, agent: &str) -> String {
    id(&d.ok("conversations.create", json!({"parent_id":parent,"agent_ids":[agent]})).await)
}

async fn messages(d: &Desk, chat: &str) -> Vec<Value> {
    d.ok("messages.list", json!({"conversation_id":chat})).await.as_array().unwrap().clone()
}

fn request(side: &str, parent: &str, agent: &str, text: &str) -> Value {
    json!({"conversation_id":side,"parent_id":parent,"agent_id":agent,"text":text})
}

#[tokio::test(flavor = "multi_thread")]
async fn only_the_final_reply_returns_once_across_a_crash_and_restart() {
    let d = Desk::new(Scripted::new([say("Before the restart."), Step::Hang])).await;
    d.brain.then([say("Private progress."), answer("Finished result.")]);
    d.brain.then([answer("Private follow-up.")]);
    d.brain.then([answer("Main reply.")]);
    let parent = d.chat().await;
    let agent = id(&d.lead().await);
    let side = side(&d, &parent, &agent).await;
    let sent = d.ok(START, request(&side, &parent, &agent, "Private request.")).await;
    let run = text(&sent, "run_id");
    d.turns(1).await;
    assert!(messages(&d, &parent).await.is_empty());
    let d = d.crash().await;
    d.until(&run, "done").await;
    let parent_rows = messages(&d, &parent).await;
    assert_eq!(parent_rows.len(), 1, "{parent_rows:?}");
    let card = &parent_rows[0];
    let card_id = id(card);
    assert_eq!(card["sender"], json!({"kind":"chausar"}));
    assert_eq!(card["parts"], json!([{"type":"card","kind":"side_result","id":card_id}]));
    assert!(card["run_id"].is_null());
    let returned = d.ok(RESULT, json!({"id":card_id})).await;
    let origin = text(&returned, "message_id");
    let result = json!({"conversation_id":side,"message_id":origin,"text":"Finished result."});
    assert_eq!(returned, result);
    let original = d.ok("messages.get", json!({"id":origin})).await;
    assert_eq!(original["run_id"], run);
    assert!(messages(&d, &side).await.iter().any(|m| m["parts"].to_string().contains("Private progress.")));
    let branch = id(&d.ok("conversations.branch", json!({"id":parent})).await);
    assert!(messages(&d, &branch).await.is_empty());
    assert_eq!(d.brain.seen().len(), 2);

    let d = d.restart().await;
    assert_eq!(messages(&d, &parent).await, parent_rows);
    assert_eq!(d.ok(RESULT, json!({"id":card_id})).await, result);
    let later = text(&d.say(&side, "Follow up privately.").await, "run_id");
    d.until(&later, "done").await;
    assert_eq!(messages(&d, &parent).await, parent_rows);
    let later = text(&d.say(&parent, "Continue in the main chat.").await, "run_id");
    d.until(&later, "done").await;
    assert!(!d.heard().contains("Finished result."));
    assert!(!d.heard().contains("Private request."));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_different_destination_or_readership_cannot_get_the_result() {
    let d = Desk::new(Scripted::new([answer("A plain result.")])).await;
    let parent = d.chat().await;
    let stranger = d.chat().await;
    let agent = id(&d.lead().await);
    let extra = d.agent("Aditi").await;
    let private = side(&d, &parent, &extra).await;
    let common = side(&d, &parent, &agent).await;
    for i in
        [request(&common, &stranger, &agent, "Wrong chat"), request(&private, &parent, &extra, "New readers")]
    {
        assert_eq!(d.call(START, i).await.unwrap_err().code, Code::Conflict);
    }
    let person = d.owner().with_actor(Actor::Person { device_id: "member".into(), role: Role::Member });
    assert!(person.call(START, request(&common, &parent, &agent, "Not the owner")).await.is_err());
    assert!(messages(&d, &private).await.is_empty());
    assert!(messages(&d, &common).await.is_empty());
    assert!(d.brain.seen().is_empty());
    let run = text(&d.ok(START, request(&common, &parent, &agent, "Shared result")).await, "run_id");
    d.until(&run, "done").await;
    let card_id = id(&messages(&d, &parent).await[0]);
    let actor = d.owner().with_actor(Actor::Agent { agent_id: agent.clone(), run_id: run });
    assert!(actor.call(RESULT, json!({"id":card_id})).await.is_err());
    d.ok("conversations.update", json!({"id":common,"agent_ids":[extra]})).await;
    assert!(d.ok(RESULT, json!({"id":card_id})).await.is_null());
    assert!(messages(&d, &stranger).await.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_credential_like_reply_and_stopped_work_stay_in_the_side_chat() {
    let d = Desk::new(Scripted::new([answer("password=fixture-value")])).await;
    d.brain.then([say("Unfinished draft."), Step::Hang]);
    let parent = d.chat().await;
    let agent = id(&d.lead().await);
    let side = side(&d, &parent, &agent).await;
    let run = text(&d.ok(START, request(&side, &parent, &agent, "First request.")).await, "run_id");
    d.until(&run, "done").await;
    assert!(messages(&d, &parent).await.is_empty());
    let run = text(&d.ok(START, request(&side, &parent, &agent, "Second request.")).await, "run_id");
    d.turns(2).await;
    assert_eq!(
        d.call(START, request(&side, &parent, &agent, "Busy.")).await.unwrap_err().code,
        Code::Conflict,
    );
    d.ok("runs.stop", json!({"id":run})).await;
    d.until(&run, "stopped").await;
    assert!(messages(&d, &parent).await.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn moving_a_waiting_message_runs_in_its_own_tab_and_keeps_the_main_run() {
    let d = Desk::new(Scripted::new([Step::Hang])).await;
    d.brain.then([answer("Moved reply.")]);
    let parent = d.chat().await;
    let agent = id(&d.lead().await);
    let first = text(&d.say(&parent, "Keep working.").await, "run_id");
    d.turns(1).await;
    let sent =
        d.ok("messages.send", json!({"conversation_id":parent,"text":"Move me.","mode":"queue"})).await;
    let queued = text(&sent, "message_id");
    let input = json!({"id":queued,"expected_text":"Move me.","expected_agent_id":agent});
    let side = d.ok("messages.queue_side_chat", input.clone()).await;
    assert_eq!(side["kind"], "side");
    assert_eq!(side["parent_id"], parent);
    let side = id(&side);
    let runs = d.ok("runs.list", json!({"conversation_id":side})).await;
    d.until(&id(&runs[0]), "done").await;
    assert_eq!(d.said(&side).await, ["owner: Move me.", "agent: Moved reply."]);
    assert_eq!(d.said(&parent).await, ["owner: Keep working."]);
    assert_eq!(d.run(&first).await["state"], "working");
    assert!(d.call("messages.queue_side_chat", input).await.is_err());
    assert!(d.ok("messages.queue", json!({"conversation_id":parent})).await.as_array().unwrap().is_empty());
    assert!(!d.heard().contains("Keep working."));
}
