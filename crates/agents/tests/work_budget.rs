//! Real runs and tool journals on disposable homes. Only the models and actions are fixtures.
mod common;
use chausar_kernel::{Actor, Code, MINUTE, Role, testkit};
use chausar_providers::ProviderHub;
use chausar_providers::runtime::{Capabilities, Runtime, Usage};
use chausar_providers::testkit::{Scripted, Step, answer, call, fail};
use common::*;
use serde_json::{Value, json};
use std::sync::atomic::Ordering;

async fn limit(d: &Desk, cap: u32) {
    d.ok("agents.update", json!({"id":d.lead().await["id"],"budget":{"tool_calls":cap}})).await;
}

async fn begin(d: &Desk, chat: &str) -> String {
    text(&d.say(chat, "Check the sample labels.").await, "run_id")
}

fn batch(n: usize) -> Step {
    Step::CallAll((0..n).map(|i| ("fixture.note".into(), json!({"text":i}))).collect())
}

#[tokio::test(flavor = "multi_thread")]
async fn parallel_calls_stop_before_dispatch_and_even_a_success_cannot_hide_the_stop() {
    for level in ["suggest", "prepare", "within_limits", "autonomous"] {
        let d = Desk::new(Scripted::new([batch(20), answer("I finished them all.")])).await;
        let lead = d.lead().await;
        d.ok("agents.update", json!({"id":lead["id"],"autonomy":level,"budget":{"tool_calls":3}})).await;
        let chat = d.chat().await;
        let run = begin(&d, &chat).await;
        let stopped = d.until(&run, "over_budget").await;
        assert_eq!(stopped["error"]["code"], "budget_exceeded");
        assert!(text(&stopped["error"], "message").contains("tool call limit"));
        assert_eq!(stopped["used"]["tool_calls"], 3);
        assert_eq!(stopped["family_tool_calls"], 3);
        assert!(stopped["result"].is_null());
        assert_eq!(d.noted(), if level == "suggest" { 0 } else { 3 });
        let calls = d.ok("runs.calls", json!({"id":run})).await;
        assert_eq!(calls.as_array().unwrap().len(), 3);
        assert!(calls.as_array().unwrap().iter().all(|c| c["state"] != "started"));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn discovery_invalid_names_denials_and_wrappers_each_cost_one_attempt() {
    let d = Desk::new(Scripted::new([
        call("tools.search", json!({"query":"fixture"})),
        call("tools.call", json!({})),
        call("unknown.operation", json!({})),
        call("tools.call", json!({"name":"fixture.find","input":{}})),
        call("fixture.note", json!({"text":"must not run"})),
        Step::Hang,
    ]))
    .await;
    limit(&d, 4).await;
    let run = begin(&d, &d.chat().await).await;
    let stopped = d.until(&run, "over_budget").await;
    assert_eq!(stopped["used"]["tool_calls"], 4);
    assert_eq!(d.noted(), 0);
    let calls = d.ok("runs.calls", json!({"id":run})).await;
    assert_eq!(calls.as_array().unwrap().len(), 1);
    assert_eq!(calls[0]["name"], "fixture.find");
    assert_eq!(d.brain.seen().len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unattributed_runtime_is_limited_even_without_a_single_tool_event() {
    let brain = Scripted::new([batch(5), answer("Finished.")]);
    brain.can(Capabilities { executes: true, ..brain.capabilities() }).with_unattributed_tool_steps();
    let d = Desk::new(brain).await;
    limit(&d, 2).await;
    let run = begin(&d, &d.chat().await).await;
    let stop = d.until(&run, "over_budget").await;
    let turn = d.brain.last().unwrap();
    assert!(turn.had_mcp && !turn.own_tools && !turn.network);
    assert_eq!(d.noted(), 2);
    assert_eq!(stop["used"]["tool_calls"], 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_exact_fit_can_answer_and_missing_prices_stay_distinct_from_zero() {
    for charge in [None, Some(0), Some(91)] {
        let d = Desk::new(Scripted::new([batch(2), answer("Both recorded.")])).await;
        d.brain.uses(Usage {
            input_tokens: 100,
            cached_tokens: 70,
            output_tokens: 8,
            cost_micros: charge,
            ..Default::default()
        });
        limit(&d, 2).await;
        let run = begin(&d, &d.chat().await).await;
        let done = d.until(&run, "done").await;
        let u = &done["used"];
        assert_eq!(u["tool_calls"], 2);
        assert_eq!(u["input_tokens"], 100);
        assert_eq!(u["cached_tokens"], 70);
        assert_eq!(u["output_tokens"], 8);
        assert_eq!(u["cost_complete"], charge.is_some());
        assert_eq!(u["cost_micros"], charge.unwrap_or(0));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_extension_is_a_new_total_keeps_other_limits_and_does_not_repeat_a_write() {
    let d = Desk::new(Scripted::new([batch(2), answer("Done.")])).await;
    let lead = d.lead().await;
    d.ok("agents.update", json!({"id":lead["id"],"budget":{"tokens":4000,"tool_calls":1}})).await;
    let run = begin(&d, &d.chat().await).await;
    d.until(&run, "over_budget").await;
    let d = d.restart().await;
    let resume = json!({"id":run,"note":"Only the small box.","budget":{"tool_calls":3}});
    let person = d.owner().with_actor(Actor::Person { device_id: "other".into(), role: Role::Member });
    assert_eq!(person.call("runs.resume", resume.clone()).await.unwrap_err().code, Code::Denied);
    for budget in [json!({}), json!({"tool_calls":1}), json!({"tokens":5000})] {
        assert_eq!(
            d.call("runs.resume", json!({"id":run,"budget":budget})).await.unwrap_err().code,
            Code::InvalidInput
        );
    }
    assert_eq!(d.noted(), 1);
    d.brain.then([batch(2), answer("Checked the small box.")]);
    d.ok("runs.resume", resume).await;
    let done = d.until(&run, "done").await;
    assert_eq!(done["used"]["tool_calls"], 3);
    assert_eq!(done["budget"]["tokens"], 4000);
    assert_eq!(d.noted(), 2);
    assert!(d.heard().contains("Only the small box.") && d.heard().contains("Already finished"));
    assert_eq!(d.lead().await["budget"]["tool_calls"], 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_power_cut_cannot_erase_the_last_admission_or_repost_a_confirmed_action() {
    let post = || call("fixture.post", json!({"to":"Ria","text":"Final proof"}));
    let d = Desk::new(Scripted::new([post(), Step::Hang])).await;
    d.world.answers.store(true, Ordering::SeqCst);
    d.world.pause_after_post.store(true, Ordering::SeqCst);
    d.ok(
        "agents.update",
        json!({"id":d.lead().await["id"],"autonomy":"autonomous","budget":{"tool_calls":1}}),
    )
    .await;
    let run = begin(&d, &d.chat().await).await;
    tokio::time::timeout(std::time::Duration::from_secs(10), d.world.confirmed.notified()).await.unwrap();
    assert_eq!(d.run(&run).await["used"]["tool_calls"], 1);
    let d = d.crash().await;
    d.until(&run, "over_budget").await;
    assert_eq!(d.brain.seen().len(), 1);
    d.world.pause_after_post.store(false, Ordering::SeqCst);
    d.brain.then([post(), answer("The original receipt confirms delivery.")]);
    d.ok("runs.resume", json!({"id":run,"budget":{"tool_calls":2}})).await;
    let done = d.until(&run, "done").await;
    assert_eq!(done["used"]["tool_calls"], 2);
    assert_eq!(d.world.posted.load(Ordering::SeqCst), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_timer_and_restart_do_not_create_a_new_allowance() {
    let d =
        Desk::new(Scripted::new([call("runs.wait", json!({"minutes":1,"what":"stock"})), answer("Later.")]))
            .await;
    d.brain.then([batch(2), answer("Finished.")]);
    limit(&d, 2).await;
    let run = begin(&d, &d.chat().await).await;
    d.until(&run, "waiting").await;
    let d = d.restart().await;
    d.clock.advance(2 * MINUTE);
    let stop = d.until(&run, "over_budget").await;
    assert_eq!(stop["used"]["tool_calls"], 2);
    assert_eq!(d.noted(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_backup_provider_inherits_the_limit_and_cannot_retry_on_exhaustion() {
    let primary = Scripted::new([fail(Code::RateLimited, "Quota reached")]);
    let backup = Scripted::new([batch(5), fail(Code::Unavailable, "Interrupted")]);
    let hub = ProviderHub::empty();
    hub.add("primary", "Primary", primary.clone());
    hub.add("spare", "Spare", backup.clone());
    let d = Desk::on(hub, primary.clone()).await;
    d.ok(
        "agents.update",
        json!({"id":d.lead().await["id"],"provider_id":"primary",
        "fallbacks":[{"provider_id":"spare"}],"budget":{"tool_calls":2}}),
    )
    .await;
    let run = begin(&d, &d.chat().await).await;
    let stopped = d.until(&run, "over_budget").await;
    assert_eq!(stopped["choice"]["provider_id"], "spare");
    assert_eq!(stopped["used"]["tool_calls"], 2);
    assert_eq!(d.noted(), 2);
    assert_eq!((primary.seen().len(), backup.seen().len()), (1, 1));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_ask_cannot_widen_the_profile_and_a_stale_edit_cannot_clear_it() {
    let d = Desk::new(Scripted::new([batch(5), answer("Done.")])).await;
    let lead = d.lead().await;
    limit(&d, 2).await;
    assert_eq!(
        d.call("agents.update", json!({"id":lead["id"],"expected_budget":{},"budget":{}}))
            .await
            .unwrap_err()
            .code,
        Code::Conflict
    );
    let asked = d
        .ok(
            "agents.ask",
            json!({"agent_id":lead["id"],"prompt":"Record the series.",
        "tools":["fixture.note"],"budget":{"tool_calls":99},"background":true}),
        )
        .await;
    let stop = d.until(&text(&asked, "run_id"), "over_budget").await;
    assert_eq!(stop["budget"]["tool_calls"], 2);
    assert_eq!(d.noted(), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn teammates_share_one_allowance_even_if_their_own_profiles_have_no_limit() {
    let d = Desk::new(Scripted::replying(|s| {
        if s.system.starts_with("You are Chausar") {
            vec![
                call("tasks.delegate", json!({"agent":"Ravi","title":"Check labels"})),
                answer("Asked Ravi."),
            ]
        } else {
            vec![batch(8), answer("Checked.")]
        }
    }))
    .await;
    d.agent("Ravi").await;
    limit(&d, 3).await;
    let lead = begin(&d, &d.chat().await).await;
    testkit::eventually("the child has paused at the shared limit", || {
        d.k.db()
            .read(|db| {
                Ok(db
                    .prepare("SELECT 1 FROM runs WHERE parent_run_id=? AND state='over_budget'")?
                    .exists([&lead])?)
            })
            .unwrap()
    })
    .await;
    let root = d.run(&lead).await;
    assert_eq!(root["used"]["tool_calls"], 1);
    assert_eq!(root["family_tool_calls"], 3);
    assert_eq!(d.noted(), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_approval_charges_once_and_waits_for_an_extension_before_another_turn() {
    let d = Desk::new(Scripted::new([
        call("fixture.send", json!({"to":"Asha","text":"One sample"})),
        answer("Please review."),
    ]))
    .await;
    limit(&d, 1).await;
    let run = begin(&d, &d.chat().await).await;
    d.until(&run, "waiting").await;
    let approval = id(&d.ok("approvals.list", json!({})).await[0]);
    d.ok("approvals.answer", json!({"id":approval,"seen":testkit::seen(&approval),"approve":true})).await;
    let stop = d.until(&run, "over_budget").await;
    assert_eq!(stop["used"]["tool_calls"], 1);
    assert_eq!(d.world.sent.load(Ordering::SeqCst), 1);
    assert_eq!(d.brain.seen().len(), 1);
    d.brain.then([answer("Sent once.")]);
    d.ok("runs.resume", json!({"id":run,"budget":{"tool_calls":2}})).await;
    let done = d.until(&run, "done").await;
    assert_eq!(done["used"]["tool_calls"], 1);
    assert_eq!(d.world.sent.load(Ordering::SeqCst), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_queued_request_gets_its_own_limit_and_does_not_extend_the_first() {
    let d = Desk::new(Scripted::new([Step::AwaitSteer, batch(2), Step::Hang])).await;
    d.brain.then([batch(2), answer("Finished.")]);
    limit(&d, 1).await;
    let chat = d.chat().await;
    let first = begin(&d, &chat).await;
    d.turns(1).await;
    let later = d
        .ok("messages.send", json!({"conversation_id":chat,"text":"Then check labels B.","mode":"queue"}))
        .await;
    assert_eq!(later["delivery"], "queued");
    let change = d
        .ok("messages.send", json!({"conversation_id":chat,"text":"Use only labels A.","mode":"steer"}))
        .await;
    assert_eq!(change["run_id"], first);
    d.until(&first, "over_budget").await;
    d.turns(2).await;
    let second = d.brain.last().unwrap().run_id;
    assert_ne!(first, second);
    let stop = d.until(&second, "over_budget").await;
    assert_eq!(stop["used"]["tool_calls"], 1);
    assert_eq!(d.noted(), 2);
    d.brain.then([answer("Only labels A.")]);
    d.ok("runs.resume", json!({"id":first,"budget":{"tool_calls":2}})).await;
    d.until(&first, "done").await;
    assert!(d.heard().contains("Use only labels A."), "{}", d.heard());
}

#[tokio::test(flavor = "multi_thread")]
async fn review_tools_share_the_cap_and_a_stalled_reviewer_cannot_hold_the_run() {
    let d = Desk::new(Scripted::new([answer("The labels are ready.")])).await;
    d.brain.then([
        call("fixture.find", json!({"what":"letter"})),
        call("fixture.find", json!({"what":"box"})),
        Step::Hang,
    ]);
    limit(&d, 1).await;
    let task = d.ok("tasks.create", json!({"title":"Check labels", "criteria":["The labels are ready."], "agent_id":d.lead().await["id"]})).await;
    let stop = d.until(&text(&task, "run_id"), "over_budget").await;
    assert_eq!(stop["used"]["tool_calls"], 1);
    assert_eq!(d.brain.seen().len(), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn long_autonomous_work_is_not_given_an_implicit_low_limit() {
    let reads = (0..110).map(|i| ("fixture.find".into(), json!({"what":format!("sample {i}")}))).collect();
    let d = Desk::new(Scripted::new([Step::CallAll(reads), answer("Checked 110 labels.")])).await;
    d.ok("agents.update", json!({"id":d.lead().await["id"],"autonomy":"autonomous"})).await;
    let run = begin(&d, &d.chat().await).await;
    let done = d.until(&run, "done").await;
    assert!(done["budget"]["tool_calls"].is_null());
    assert_eq!(done["used"]["tool_calls"], 110);
}
