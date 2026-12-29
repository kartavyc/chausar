//! Real turns against a scripted connection. Reading and saving a preference never calls the AI.
mod common;
use chausar_kernel::{Actor, Role};
use chausar_providers::ProviderHub;
use chausar_providers::runtime::{Capabilities, Runtime, Usage};
use chausar_providers::testkit::{MODEL, PROVIDER, Scripted, answer};
use common::*;
use serde_json::json;

const SET: &str = "conversations.set_context_policy";
const GET: &str = "conversations.context_policy";
const SUMMARY: &str = "You keep the memory";

async fn ask(d: &Desk, chat: &str, words: &str) {
    let sent = d.say(chat, words).await;
    d.until(&text(&sent, "run_id"), "done").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn only_the_owner_can_change_timing_and_it_is_local_to_the_workspace() {
    let d = Desk::new(Scripted::echo()).await;
    let other = id(&d.ok("workspaces.create", json!({"kind":"business","name":"Second shop"})).await);
    let change = json!({"previous":"standard","timing":"earlier"});
    for actor in [
        Actor::Person { device_id: "one".into(), role: Role::Member },
        Actor::Person { device_id: "two".into(), role: Role::Viewer },
        Actor::Agent { agent_id: "a".into(), run_id: "r".into() },
    ] {
        assert!(d.owner().with_actor(actor).call(SET, change.clone()).await.is_err());
    }
    assert_eq!(d.ok(GET, json!({})).await["percent"], 80);
    assert_eq!(d.ok(SET, change).await["percent"], 65);
    assert!(d.call(SET, json!({"previous":"standard","timing":"later"})).await.is_err());
    let d = d.restart().await;
    assert_eq!(
        d.k.ctx(Actor::Owner, Some(&other)).call(GET, json!({})).await.expect("other")["timing"],
        "standard"
    );
    assert_eq!(d.ok(GET, json!({})).await["history_tokens"], 24_000);
    assert!(d.brain.seen().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn stored_usage_is_distinct_from_the_next_automatic_threshold() {
    let d = Desk::new(Scripted::echo()).await;
    let chat = d.chat().await;
    let q = json!({"id":chat});
    assert_eq!(d.ok("conversations.compact", q.clone()).await["queued"], false);
    d.brain.uses(Usage {
        context_tokens: Some(65_000),
        context_window: Some(100_000),
        input_tokens: 499,
        cached_tokens: 300,
        output_tokens: 10,
        ..Default::default()
    });
    ask(&d, &chat, "Hello").await;
    let view = d.ok("conversations.context", q.clone()).await;
    let row = &view["agents"][0];
    assert_eq!(row["percent"], 65);
    assert_eq!(row["input_tokens"], 499);
    assert_eq!(row["cached_tokens"], 300);
    assert_eq!(row["output_tokens"], 10);
    d.ok(SET, json!({"previous":"standard","timing":"earlier"})).await;
    assert_eq!(d.brain.compactions(), 0);
    ask(&d, &chat, "More").await;
    assert_eq!(d.brain.compactions(), 1);
    d.ok(SET, json!({"previous":"earlier","timing":"later"})).await;
    ask(&d, &chat, "More again").await;
    assert_eq!(d.brain.compactions(), 1);
    assert_eq!(d.ok("conversations.compact", q.clone()).await["queued"], true);
    assert_eq!(d.ok("conversations.compact", q.clone()).await["queued"], false);
    assert_eq!(d.ok("conversations.context", q).await["agents"][0]["compact_next"], true);
    assert_eq!(d.brain.compactions(), 1);
    ask(&d, &chat, "Next").await;
    assert_eq!(d.brain.compactions(), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_large_next_message_shortens_only_the_session_whose_report_predicts_pressure() {
    let primary = Scripted::echo();
    primary.uses(Usage { context_tokens: Some(63_000), context_window: Some(100_000), ..Default::default() });
    let other = Scripted::echo();
    other.uses(Usage::default());
    let hub = ProviderHub::empty();
    hub.add("cedar", "Cedar", primary.clone());
    hub.add("willow", "Willow", other.clone());
    let d = Desk::on(hub, primary.clone()).await;
    d.ok(SET, json!({"previous":"standard","timing":"earlier"})).await;
    let chat = d.chat().await;
    let cedar = json!({"provider_id":"cedar","model":MODEL});
    d.ok("conversations.choose_ai", json!({"id":chat,"choice":cedar})).await;
    ask(&d, &chat, "First request").await;
    ask(&d, &chat, "Small follow-up").await;
    assert_eq!(primary.compactions(), 0);
    assert_eq!(d.ok("conversations.context", json!({"id":chat})).await["agents"][0]["percent"], 63);

    let large = "Keep the next request unchanged. ".repeat(400);
    ask(&d, &chat, &large).await;
    assert_eq!(primary.compactions(), 1);
    let next = primary.last().expect("received the next request");
    assert!(next.session.is_some() && next.text().contains(large.trim()));

    d.ok(
        "conversations.choose_ai",
        json!({"id":chat,"previous":cedar,"choice":{"provider_id":"willow","model":MODEL}}),
    )
    .await;
    ask(&d, &chat, "New provider").await;
    ask(&d, &chat, &large).await;
    assert_eq!(primary.compactions(), 1);
    assert_eq!(other.compactions(), 0);
    assert!(other.last().expect("received the next request").session.is_some());
}

#[tokio::test(flavor = "multi_thread")]
async fn manual_shortening_works_without_a_persistent_session_and_keeps_an_oversized_request() {
    let d = Desk::new(Scripted::replying(|s| {
        vec![if s.system.contains(SUMMARY) { answer("Use a blue logo.") } else { answer("Received.") }]
    }))
    .await;
    d.brain.uses(Usage::default()).can(Capabilities {
        sessions: false,
        compact: false,
        ..Default::default()
    });
    let chat = d.chat().await;
    let q = json!({"id":chat});
    let first = "Use a blue logo. ".repeat(2200);
    let last = "Keep this latest request exact. ".repeat(1400);
    ask(&d, &chat, &first).await;
    // A stateless provider returns no session id. The scripted adapter creates one even when disabled.
    let clear_scripted_session = || {
        d.k.db()
            .write(|tx| {
                tx.execute("UPDATE agent_sessions SET session=NULL WHERE conversation_id=?", [&chat])?;
                Ok(())
            })
            .expect("stateless")
    };
    clear_scripted_session();
    // An exchange that still contains the latest request must stay intact.
    assert_eq!(d.ok("conversations.compact", q.clone()).await["queued"], false);
    ask(&d, &chat, "The logo belongs on every page.").await;
    clear_scripted_session();
    let view = d.ok("conversations.context", q.clone()).await;
    assert_eq!(view["agents"][0]["reported"], false);
    assert_eq!(view["agents"][0]["session"], false);
    assert!(view["agents"][0]["percent"].is_null());
    assert_eq!(d.ok("conversations.compact", q.clone()).await["queued"], true);
    assert!(d.ok("conversations.context", q.clone()).await["summary"].is_null());
    assert_eq!(d.brain.seen().len(), 2);
    ask(&d, &chat, &last).await;
    let seen = d.brain.seen();
    assert_eq!(seen.len(), 4);
    assert!(seen[2].system.contains(SUMMARY));
    assert!(seen[2].text().contains("blue logo"));
    assert!(!seen[2].text().contains("latest request"));
    assert!(seen[3].text().contains(last.trim()));
    let view = d.ok("conversations.context", q).await;
    assert_eq!(view["summary"], "Use a blue logo.");
    assert_eq!(view["agents"][0]["compact_next"], false);
    assert_eq!(d.said(&chat).await.len(), 6);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_request_made_while_waiting_does_not_compact_the_approval_continuation() {
    let d = Desk::new(Scripted::new([
        chausar_providers::testkit::call("fixture.send", json!({"to":"asha"})),
        answer("Please review."),
    ]))
    .await;
    d.brain.then([answer("Understood.")]);
    d.brain.then([answer("Next item.")]);
    let chat = d.chat().await;
    let run = text(&d.say(&chat, "Tell Asha we are ready").await, "run_id");
    d.until(&run, "waiting").await;
    let a = id(&d.ok("approvals.list", json!({})).await[0]);
    assert_eq!(d.ok("conversations.compact", json!({"id":chat})).await["queued"], true);
    d.ok("approvals.answer",json!({"id":a,"seen":chausar_kernel::testkit::seen(&a),"approve":false,"note":"Please wait for Monday."})).await;
    d.until(&run, "done").await;
    assert!(d.heard().contains("Please wait for Monday."));
    assert_eq!(d.world.sent.load(std::sync::atomic::Ordering::SeqCst), 0);
    assert_eq!(d.brain.compactions(), 0);
    ask(&d, &chat, "What next?").await;
    assert_eq!(d.brain.compactions(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_empty_summary_keeps_the_working_session() {
    let d =
        Desk::new(Scripted::replying(|s| vec![answer(if s.system.contains(SUMMARY) { "" } else { "OK." })]))
            .await;
    d.brain.can(Capabilities { compact: false, ..d.brain.capabilities() });
    let chat = d.chat().await;
    ask(&d, &chat, &"The campaign needs an owner. ".repeat(1400)).await;
    assert_eq!(d.ok("conversations.compact", json!({"id":chat})).await["queued"], true);
    ask(&d, &chat, "Next item").await;
    assert!(d.brain.seen().iter().any(|s| s.system.contains(SUMMARY)));
    assert!(d.brain.last().expect("turn").session.is_some());
    assert!(d.ok("conversations.context", json!({"id":chat})).await["summary"].is_null());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stateless_provider_can_shorten_at_measured_pressure_before_the_history_threshold() {
    let d = Desk::new(Scripted::replying(|s| {
        vec![answer(if s.system.contains(SUMMARY) { "Fit the amber lining first." } else { "OK." })]
    }))
    .await;
    d.brain.can(Capabilities { sessions: false, compact: false, ..d.brain.capabilities() });
    d.brain.uses(Usage { context_tokens: Some(10_400), context_window: Some(16_000), ..Default::default() });
    let chat = d.chat().await;
    let q = json!({"id":chat});
    ask(&d, &chat, &"Use the amber lining. ".repeat(950)).await;
    let row = &d.ok("conversations.context", q.clone()).await["agents"][0];
    assert_eq!(row["percent"], 65);
    assert_eq!(row["session"], false);

    d.ok(SET, json!({"previous":"standard","timing":"earlier"})).await;
    ask(&d, &chat, "Please check the latest measurements.").await;
    let seen = d.brain.seen();
    assert_eq!(seen.len(), 3);
    assert!(seen[1].system.contains(SUMMARY));
    assert!(seen[1].text().contains("Use the amber lining."));
    assert!(!seen[1].text().contains("latest measurements"));
    assert!(seen[2].history.iter().any(|p| p.text.contains("Fit the amber lining first.")));
    assert!(seen[2].text().contains("Please check the latest measurements."));
    assert_eq!(d.ok("conversations.context", q).await["summary"], "Fit the amber lining first.");
}

#[tokio::test(flavor = "multi_thread")]
async fn partial_and_zero_usage_never_invent_pressure_and_old_model_usage_is_hidden() {
    let d = Desk::new(Scripted::echo()).await;
    let chat = d.chat().await;
    let q = json!({"id":chat});
    d.brain.uses(Usage { context_tokens: Some(90_000), ..Default::default() });
    ask(&d, &chat, "One").await;
    let row = &d.ok("conversations.context", q.clone()).await["agents"][0];
    assert_eq!(row["reported"], true);
    assert_eq!(row["used_tokens"], 90_000);
    assert!(row["window_tokens"].is_null() && row["percent"].is_null());

    d.brain.uses(Usage { context_tokens: Some(0), context_window: Some(100_000), ..Default::default() });
    ask(&d, &chat, "Two").await;
    let row = &d.ok("conversations.context", q.clone()).await["agents"][0];
    assert_eq!(row["reported"], false);
    assert_eq!(row["window_tokens"], 100_000);
    assert!(row["percent"].is_null());

    d.brain.uses(Usage { context_tokens: Some(90_000), context_window: Some(100_000), ..Default::default() });
    ask(&d, &chat, "Three").await;
    assert_eq!(d.ok("conversations.context", q.clone()).await["agents"][0]["percent"], 90);
    d.ok("conversations.choose_ai", json!({"id":chat,"choice":{"provider_id":PROVIDER,"model":"another"}}))
        .await;
    let row = &d.ok("conversations.context", q).await["agents"][0];
    assert!(row["window_tokens"].is_null() && row["percent"].is_null());
    ask(&d, &chat, "Four").await;
    assert_eq!(d.brain.compactions(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_capped_chat_run_does_not_start_an_extra_compaction_request() {
    let d = Desk::new(Scripted::echo()).await;
    d.brain.uses(Usage { context_tokens: Some(90_000), context_window: Some(100_000), ..Default::default() });
    let chat = d.chat().await;
    ask(&d, &chat, "Remember the turn before the budget was set.").await;
    d.ok("agents.update", json!({"id":d.lead().await["id"],"budget":{"tokens":1000}})).await;
    ask(&d, &chat, "Use the budget for this reply.").await;
    assert_eq!(d.brain.seen().len(), 2);
    assert_eq!(d.brain.compactions(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn tool_only_limits_allow_a_metered_summary_and_keep_the_latest_request_exact() {
    let d = Desk::new(Scripted::new([answer("Recorded.")])).await;
    let chat = d.chat().await;
    d.ok("agents.update", json!({"id":d.lead().await["id"],"budget":{"tool_calls":2}})).await;
    ask(&d, &chat, "The original label was blue.").await;
    d.brain.then([answer("Original colour was blue.")]).then([answer("Green, as requested.")]);
    d.brain.uses(Usage {
        input_tokens: 200,
        cached_tokens: 35,
        output_tokens: 20,
        cost_micros: Some(15),
        ..Default::default()
    });
    assert_eq!(d.ok("conversations.compact", json!({"id":chat})).await["queued"], true);
    let change = "Use green for the final label. ".repeat(1200);
    let run = text(&d.say(&chat, &change).await, "run_id");
    let done = d.until(&run, "done").await;
    let seen = d.brain.seen();
    assert_eq!(seen.len(), 3);
    assert!(seen[1].system.contains(SUMMARY) && seen[1].tools.is_empty());
    assert!(!seen[1].text().contains("Use green"));
    assert!(seen[2].text().contains(change.trim()));
    assert_eq!(done["used"]["input_tokens"], 400);
    assert_eq!(done["used"]["cached_tokens"], 70);
    assert_eq!(done["used"]["output_tokens"], 40);
    assert_eq!(done["used"]["cost_micros"], 30);
    assert_eq!(done["used"]["tool_calls"], 0);
    assert_eq!(done["used"]["turns"], 1);
    assert_eq!(d.brain.compactions(), 0);
    assert_eq!(
        d.ok("conversations.context", json!({"id":chat})).await["summary"],
        "Original colour was blue."
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_budget_that_cannot_cover_an_extra_request_explains_why_without_queuing_one() {
    let d = Desk::new(Scripted::echo()).await;
    let chat = d.chat().await;
    ask(&d, &chat, "First label").await;
    ask(&d, &chat, "Second label").await;
    for key in ["tokens", "cost_micros", "seconds", "turns"] {
        d.ok("agents.update", json!({"id":d.lead().await["id"],"budget":{(key):1000,"tool_calls":2}})).await;
        let view = d.ok("conversations.context", json!({"id":chat})).await;
        assert_eq!(view["can_compact"], false);
        assert_eq!(view["can_compact_now"], true);
        let request = d.ok("conversations.compact", json!({"id":chat})).await;
        assert_eq!(request["queued"], false);
        assert_eq!(request["note"], view["agents"][0]["summary_limit"]);
        assert!(text(&request, "note").contains("AI credits"));
    }
    assert_eq!(d.brain.seen().len(), 2);
    d.ok("conversations.compact_now", json!({"id":chat})).await;
    let seen = d.brain.seen();
    assert_eq!(seen.len(), 3);
    assert!(seen[2].text().contains("First label"));
    assert!(!seen[2].text().contains("Second label"));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_workspace_can_pin_the_same_timing_and_rejoin_only_the_reviewed_server_default() {
    let d = Desk::new(Scripted::echo()).await;
    let host = d.k.ctx(Actor::Owner, None);
    let first = d.ok(GET, json!({})).await;
    assert_eq!(first["scope"], "inherited");
    assert_eq!(first["server_timing"], "standard");
    assert_eq!(host.call(GET, json!({})).await.unwrap()["scope"], "server");
    let pin = json!({"previous":"standard","timing":"standard","expected_scope":"inherited","expected_server":"standard"});
    assert!(host.call(SET, pin.clone()).await.is_err());
    assert_eq!(d.ok(SET, pin.clone()).await["scope"], "workspace");
    assert!(d.call(SET, pin).await.is_err());
    let change = json!({"previous":"standard","timing":"earlier","expected_scope":"server"});
    assert!(d.call(SET, change.clone()).await.is_err());
    assert!(host.clone().with_paired(true).call(SET, change.clone()).await.is_err());
    host.call(SET, change).await.unwrap();
    let current = d.ok(GET, json!({})).await;
    assert_eq!(current["timing"], "standard");
    assert_eq!(current["server_timing"], "earlier");
    assert!(d.call(SET, json!({"previous":"standard","timing":"standard","expected_scope":"workspace","expected_server":"standard","inherit":true})).await.is_err());
    assert!(d.call(SET, json!({"previous":"standard","timing":"earlier","inherit":true})).await.is_err());
    let rejoin = json!({"previous":"standard","timing":"earlier","expected_scope":"workspace","expected_server":"earlier","inherit":true});
    assert!(host.call(SET, rejoin.clone()).await.is_err());
    assert_eq!(d.ok(SET, rejoin).await["scope"], "inherited");
    drop(host);
    let d = d.restart().await;
    assert_eq!(d.ok(GET, json!({})).await["timing"], "earlier");
    assert!(d.brain.seen().is_empty());
    let chat = d.chat().await;
    d.brain.uses(Usage { context_tokens: Some(69_000), context_window: Some(100_000), ..Default::default() });
    ask(&d, &chat, "Record order number one.").await;
    ask(&d, &chat, "Check the first order.").await;
    assert_eq!(d.brain.compactions(), 1);
    d.k.ctx(Actor::Owner, None)
        .call(SET, json!({"previous":"earlier","timing":"later","expected_scope":"server"}))
        .await
        .unwrap();
    assert_eq!(d.ok("conversations.context", json!({"id":chat})).await["policy"]["percent"], 90);
    ask(&d, &chat, "Next order.").await;
    assert_eq!(d.brain.compactions(), 1);
}
