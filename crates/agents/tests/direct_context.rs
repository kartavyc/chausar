mod common;

use chausar_kernel::Code;
use chausar_providers::{
    runtime::Usage,
    testkit::{Scripted, Step, answer, call},
};
use common::*;
use serde_json::json;

async fn reply(d: &Desk, chat: &str, prompt: &str) {
    let sent = d.say(chat, prompt).await;
    d.until(&text(&sent, "run_id"), "done").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reset_survives_restart_and_the_agent_can_search_earlier_messages() {
    let d = Desk::new(Scripted::new([answer("I see the previous plan.")])).await;
    d.brain.then([
        call("messages.search", json!({"query":"Juniper booklet"})),
        answer("I found your earlier plan in the transcript."),
    ]);
    let chat = d.chat().await;
    let by_id = json!({"id":chat});
    let earlier = "Our previous plan used the Juniper booklet.";
    reply(&d, &chat, earlier).await;
    assert_eq!(d.ok("conversations.context", by_id.clone()).await["agents"][0]["session"], true);
    for _ in 0..2 {
        d.ok("conversations.reset_context", by_id.clone()).await;
    }
    let transcript = json!({"conversation_id":chat});
    let messages = d.ok("messages.list", transcript.clone()).await;
    assert_eq!(messages.as_array().unwrap().len(), 3);
    let marker = &messages[0];
    assert_eq!(marker["parts"][0]["type"], "context_reset");
    assert_eq!(d.call("messages.remove", json!({"id":marker["id"]})).await.unwrap_err().code, Code::Conflict);

    let d = d.restart().await;
    reply(&d, &chat, "Look for the previous plan when you need it.").await;
    let request = d.brain.last().unwrap();
    assert!(request.session.is_none());
    assert!(request.history.is_empty());
    assert!(!request.text().contains(earlier));
    assert!(request.results[0].as_ref().unwrap().to_string().contains("Juniper"));
    assert_eq!(d.ok("messages.list", transcript).await.as_array().unwrap().len(), 5);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_chat_cannot_reset_or_compact_now_while_a_turn_is_running() {
    let d = Desk::new(Scripted::new([Step::Hang])).await;
    let chat = d.chat().await;
    let run = d.say(&chat, "Hold this turn open").await;
    d.turns(1).await;
    for op in ["conversations.reset_context", "conversations.compact_now"] {
        assert_eq!(d.call(op, json!({"id":chat})).await.unwrap_err().code, Code::Conflict);
    }
    assert_eq!(d.brain.seen().len(), 1);
    assert!(
        !d.ok("messages.list", json!({"conversation_id":chat})).await.to_string().contains("context_reset")
    );
    d.ok("runs.stop", json!({"id":run["run_id"]})).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn compact_now_saves_a_real_summary_without_a_new_chat_message() {
    let summary = "Birch is the latest design direction.";
    let d = Desk::new(Scripted::replying(move |s| {
        vec![answer(if s.system.contains("You keep the memory") { summary } else { "Received." })]
    }))
    .await;
    let chat = d.chat().await;
    let by_id = json!({"id":chat});
    let transcript = json!({"conversation_id":chat});
    reply(&d, &chat, "Old plan before reset").await;
    d.ok("conversations.reset_context", by_id.clone()).await;
    let earlier = "Use birch under the sample cover. ".repeat(510);
    let newest = "Keep the latest cover exact. ".repeat(580);
    reply(&d, &chat, &earlier).await;
    reply(&d, &chat, &newest).await;
    let before = d.ok("messages.list", transcript.clone()).await;

    d.ok("conversations.compact_now", by_id.clone()).await;

    let compacted = d.brain.last().unwrap();
    assert!(compacted.text().contains(earlier.trim()));
    assert_eq!(compacted.text().matches("Received.").count(), 1);
    assert!(!compacted.text().contains(newest.trim()));
    assert!(!compacted.text().contains("Old plan before reset"));
    assert!(compacted.session.is_none() && compacted.tools.is_empty());
    let view = d.ok("conversations.context", by_id).await;
    assert_eq!(view["summary"], summary);
    assert_eq!(view["messages_summarised"], 2);
    assert_eq!(d.ok("messages.list", transcript).await, before);

    reply(&d, &chat, "Please continue the new plan.").await;
    let next = d.brain.last().unwrap();
    assert!(next.session.is_none());
    assert!(next.history.iter().any(|p| p.text.contains(summary)));
    assert!(next.history.iter().any(|p| p.text.contains(newest.trim())));
    assert!(
        !next
            .history
            .iter()
            .any(|p| p.text.contains("Old plan before reset") || p.text.contains(earlier.trim()))
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn compact_now_covers_only_the_contiguous_prefix_that_fits() {
    let d = Desk::new(Scripted::replying(|s| {
        vec![answer(if s.system.contains("You keep the memory") {
            "The opening plan is recorded."
        } else {
            "Received."
        })]
    }))
    .await;
    d.brain.uses(Usage { context_tokens: Some(1_000), context_window: Some(16_000), ..Default::default() });
    let chat = d.chat().await;
    let by_id = json!({"id":chat});
    let first = "Use the original maple panel. ".repeat(720);
    let second = "Keep the second message intact. ".repeat(680);
    reply(&d, &chat, &first).await;
    reply(&d, &chat, &second).await;
    reply(&d, &chat, "Keep the final measurements.").await;

    d.ok("conversations.compact_now", by_id.clone()).await;
    let summary = d.brain.last().unwrap();
    assert!(summary.text().contains(first.trim()));
    assert!(!summary.text().contains("second message") && !summary.text().contains("final measurements"));
    let view = d.ok("conversations.context", by_id).await;
    assert_eq!(view["messages_summarised"], 2);
    assert!(view["agents"][0]["percent"].is_null());

    reply(&d, &chat, "What is left to do?").await;
    let next = d.brain.last().unwrap();
    assert!(next.history.iter().any(|p| p.text.contains("The opening plan is recorded.")));
    assert!(next.history.iter().any(|p| p.text.contains(second.trim())));
    assert!(next.history.iter().any(|p| p.text.contains("Keep the final measurements.")));
}
