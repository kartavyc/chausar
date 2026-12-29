//! Moving a queued attachment preserves the revision chosen in the main chat.
use chausar_kernel::{
    Clock, Code,
    testkit::{self, START, eventually},
};
use chausar_providers::testkit::{Scripted, Step, answer};
use serde_json::json;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn only_the_selected_attachment_moves_and_a_changed_copy_stays_out_of_the_prompt() {
    let brain = Scripted::new([Step::Hang]);
    brain.then([answer("Please attach the changed document again.")]);
    let mut modules = chausar_engine::modules();
    modules.retain(|m| m.name() != "providers");
    modules.push(Box::new(chausar_providers::testkit::module(brain.clone())));
    let k = testkit::open(testkit::temp_home(), Clock::manual(START), modules);
    k.start().await.unwrap();
    let c = testkit::owner(&k);
    let chat = c.call("conversations.create", json!({})).await.unwrap();
    let room = json!({"conversation_id":chat["id"]});
    let run = c
        .call("messages.send", json!({"conversation_id":chat["id"],"text":"Private opening"}))
        .await
        .unwrap();
    eventually("the main chat is working", || brain.last().is_some()).await;
    let file = c.call("files.write", json!({"path":"brief.txt","text":"Original"})).await.unwrap();
    let sent = c
        .call(
            "messages.send",
            json!({"conversation_id":chat["id"],"mode":"queue",
        "text":"Review the file","files":[file["id"]]}),
        )
        .await
        .unwrap();
    let queue = c.call("messages.queue", room.clone()).await.unwrap();
    let steer = json!({"id":sent["message_id"],"expected_text":"Review the file",
        "expected_run_id":run["run_id"],"expected_turn":1});
    assert_eq!(c.call("messages.queue_steer", steer).await.unwrap_err().code, Code::InvalidInput);
    assert_eq!(c.call("messages.queue", room.clone()).await.unwrap(), queue);
    c.call("files.write", json!({"path":"brief.txt","text":"Replacement"})).await.unwrap();
    let move_to = json!({"id":sent["message_id"],"expected_text":"Review the file","expected_agent_id":chat["agent_ids"][0]});
    let side = c.call("messages.queue_side_chat", move_to.clone()).await.unwrap();
    assert_eq!(side["parent_id"], chat["id"]);
    assert!(c.call("messages.queue_side_chat", move_to).await.is_err());
    eventually("the side request arrived", || brain.seen().len() == 2).await;
    let seen = brain.last().unwrap();
    assert!(seen.text().contains("attach it again"));
    assert!(!seen.text().contains("Replacement"));
    assert!(!seen.text().contains(file["id"].as_str().unwrap()));
    assert!(seen.history.iter().all(|m| !m.text.contains("Private opening")));
    let history = c.call("messages.list", json!({"conversation_id":side["id"]})).await.unwrap();
    let moved = history.as_array().unwrap().iter().find(|m| m["id"] == sent["message_id"]).unwrap();
    assert_eq!(moved["parts"][1], queue[0]["files"][0]);
    assert_eq!(moved["parts"][1]["sha256"], file["sha256"]);
    assert_eq!(c.call("messages.queue", room).await.unwrap(), json!([]));
    assert_eq!(c.call("runs.get", json!({"id":run["run_id"]})).await.unwrap()["state"], "working");
    c.call("runs.stop", json!({"id":run["run_id"]})).await.unwrap();
    k.shutdown().await;
}
