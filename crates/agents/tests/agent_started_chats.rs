mod common;

use chausar_kernel::{Actor, Code, Ctx, Role};
use chausar_providers::testkit::{Scripted, Seen, Step, answer, call};
use common::{Desk, id, text};
use serde_json::{Value, json};

const READ: &str = "agents.agent_started_chats";
const WRITE: &str = "agents.set_agent_started_chats";
const REQUEST: &str = "conversations.request_fresh_context";

async fn setting(c: &Ctx, agent: Option<&str>) -> Value {
    c.call(READ, json!({ "agent_id": agent })).await.unwrap()
}

async fn set(c: &Ctx, agent: Option<&str>, choice: &str) -> Value {
    let previous = setting(c, agent).await;
    c.call(WRITE, json!({ "previous": previous, "choice": choice })).await.unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn owner_choices_are_shared_across_workspaces_and_reject_stale_edits() {
    let d = Desk::new(Scripted::echo()).await;
    let owner = d.owner();
    let blank = setting(&owner, None).await;
    assert_eq!(blank["choice"], "off");
    let here = d.agent("Fictional editor").await;
    let ws = d.ok("workspaces.create", json!({ "kind": "business", "name": "Other workshop" })).await;
    let ws = id(&ws);
    let other = d.k.ctx(Actor::Owner, Some(&ws));
    let there = other.call("agents.create", json!({ "name": "Fictional archivist" })).await.unwrap();
    let there = id(&there);
    assert_eq!(setting(&other, Some(&there)).await["choice"], "default");

    let on = set(&owner, None, "on").await;
    assert_eq!(setting(&other, None).await, on);
    assert_eq!(setting(&other, Some(&there)).await["default_on"], true);
    assert_eq!(owner.call(READ, json!({ "agent_id": there })).await.unwrap_err().code, Code::NotFound);

    let override_off = set(&owner, Some(&here), "off").await;
    assert_eq!(override_off["choice"], "off");
    let member = d.owner().with_actor(Actor::Person { device_id: "fixture".into(), role: Role::Member });
    assert!(member.call(READ, json!({})).await.is_err());
    assert!(member.call(WRITE, json!({ "previous": on, "choice": "off" })).await.is_err());
    for op in ["settings.get", "settings.set"] {
        let input =
            if op == "settings.set" { json!({ "key": READ, "value": {} }) } else { json!({ "key": READ }) };
        assert_eq!(d.call(op, input).await.unwrap_err().code, Code::NotFound);
    }
    let stale = json!({ "previous": blank, "choice": "on" });
    set(&owner, None, "off").await;
    assert_eq!(owner.call(WRITE, stale).await.unwrap_err().code, Code::Conflict);
    set(&owner, None, "on").await;
    let inherited = set(&owner, Some(&here), "default").await;
    let d = d.restart().await;
    assert_eq!(setting(&d.owner(), Some(&here)).await, inherited);
}

async fn reply(d: &Desk, chat: &str, line: &str) -> Seen {
    let run = text(&d.say(chat, line).await, "run_id");
    d.until(&run, "done").await;
    d.brain.last().unwrap()
}

async fn markers(d: &Desk, chat: &str) -> usize {
    d.ok("messages.list", json!({ "conversation_id": chat }))
        .await
        .as_array()
        .unwrap()
        .iter()
        .filter(|m| m["parts"][0]["type"] == "context_reset")
        .count()
}

fn ask_for_fresh_context() -> Step {
    call(REQUEST, json!({}))
}

#[tokio::test(flavor = "multi_thread")]
async fn the_next_direct_reply_gets_a_fresh_session_only_when_the_agent_is_allowed() {
    let d = Desk::new(Scripted::new([ask_for_fresh_context(), answer("I will keep the index.")])).await;
    let chat = d.chat().await;
    let lead = id(&d.lead().await);
    let early = "Here is the old Juniper index.";
    let refused = reply(&d, &chat, early).await;
    assert!(refused.results[0].is_err());
    assert_eq!(markers(&d, &chat).await, 0);

    set(&d.owner(), None, "on").await;
    set(&d.owner(), Some(&lead), "off").await;
    d.brain.then([ask_for_fresh_context(), answer("I will use the amber label.")]);
    let refused = reply(&d, &chat, "The index uses an amber label.").await;
    assert!(refused.session.is_some() && refused.results[0].is_err());
    assert_eq!(markers(&d, &chat).await, 0);

    set(&d.owner(), Some(&lead), "default").await;
    d.brain.then([
        call("tools.search", json!({ "query": "request fresh chat context" })),
        ask_for_fresh_context(),
        ask_for_fresh_context(),
        answer("The index is filed."),
    ]);
    let reset = reply(&d, &chat, "File the index and start fresh.").await;
    assert!(reset.results.iter().all(Result::is_ok));
    assert_eq!(reset.results.len(), 3);
    assert!(reset.results[0].as_ref().unwrap().to_string().contains(REQUEST));
    assert_eq!(markers(&d, &chat).await, 1);
    d.brain.then([answer("Ready for another assignment.")]);
    let next = reply(&d, &chat, "Review this new topic.").await;
    assert!(next.session.is_none() && next.history.is_empty());
    let visible = d.ok("messages.list", json!({ "conversation_id": chat })).await.to_string();
    assert!(visible.contains(early) && visible.contains("The index is filed."));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_revoked_request_cannot_reset_the_chat_after_its_turn() {
    let d = Desk::new(Scripted::new([
        ask_for_fresh_context(),
        Step::AwaitSteer,
        answer("Current work complete."),
    ]))
    .await;
    let chat = d.chat().await;
    let lead = id(&d.lead().await);
    set(&d.owner(), Some(&lead), "on").await;
    let run = text(&d.say(&chat, "Check the gallery list.").await, "run_id");
    chausar_kernel::testkit::eventually("accepted fresh context request", || {
        d.brain.last().is_some_and(|seen| seen.results.first().is_some_and(Result::is_ok))
    })
    .await;
    set(&d.owner(), Some(&lead), "off").await;
    set(&d.owner(), Some(&lead), "on").await;
    d.ok(
        "messages.send",
        json!({ "conversation_id": chat, "text": "Use the west gallery.", "mode": "steer" }),
    )
    .await;
    d.until(&run, "done").await;
    assert_eq!(markers(&d, &chat).await, 0);
}
