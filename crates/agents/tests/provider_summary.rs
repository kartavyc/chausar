//! A summary setting belongs to one connection in this workspace. Two
//! accounts with the same model keep independent settings and pending work.
mod common;

use chausar_kernel::{Actor, Role};
use chausar_providers::{
    ProviderHub,
    runtime::{Capabilities, Usage},
    testkit::{MODEL, PROVIDER, Scripted, answer},
};
use common::*;
use serde_json::{Value, json};

const SET: &str = "conversations.set_context_policy";
const GET: &str = "conversations.context_policy";
const CONTEXT: &str = "conversations.context";

fn edit(shown: &Value, timing: &str, inherit: bool) -> Value {
    json!({"provider":shown["provider"], "previous":shown["timing"], "expected_scope":shown["scope"],
        "timing":timing, "inherit":inherit})
}

async fn ask(d: &Desk, chat: &str, words: &str) {
    let sent = d.say(chat, words).await;
    d.until(&text(&sent, "run_id"), "done").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn only_the_host_can_pin_and_restore_the_reviewed_account_and_default() {
    let d = Desk::with_member(Scripted::echo(), "helper").await;
    let other = id(&d.ok("workspaces.create", json!({"kind":"business","name":"Other shop"})).await);
    let read = json!({"provider_id":PROVIDER});
    let first = d.ok(GET, read.clone()).await;
    assert_eq!(first["scope"], "inherited");
    assert_eq!(first["provider"]["workspace_timing"], "standard");
    assert_eq!(first["choices"][0]["history_tokens"], 24_000);
    let change = edit(&first, "standard", false);
    for who in [
        d.owner().with_paired(true),
        d.owner().with_remote_origin(true),
        d.owner().with_actor(Actor::Person { device_id: "helper".into(), role: Role::Member }),
        d.owner().with_actor(Actor::Person { device_id: "viewer".into(), role: Role::Viewer }),
        d.owner().with_actor(Actor::Agent { agent_id: "a".into(), run_id: "r".into() }),
        d.k.ctx(Actor::Owner, None),
    ] {
        assert!(who.call(GET, read.clone()).await.is_err());
        assert!(who.call(SET, change.clone()).await.is_err());
    }
    assert!(d.k.ctx(Actor::Owner, Some(&other)).call(SET, change.clone()).await.is_err());
    assert!(d.call(GET, json!({"provider_id":"missing"})).await.is_err());
    let pinned = d.ok(SET, change.clone()).await;
    assert_eq!(pinned["scope"], "provider");
    assert!(d.call(SET, change.clone()).await.is_err());
    let key: String = d
        .owner()
        .read(|db| {
            Ok(db.query_row(
                "SELECT key FROM settings WHERE key LIKE 'experiments.chat_summary_timing.%'",
                [],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    assert!(d.call("settings.set", json!({"key":key,"value":null})).await.is_err());
    assert!(d.call("settings.get", json!({"key":key})).await.is_err());
    assert!(d.brain.seen().is_empty());

    let d = d.restart().await;
    assert_eq!(d.ok(GET, read.clone()).await, pinned);
    d.k.ctx(Actor::Owner, None).call(SET, json!({"previous":"standard","timing":"later"})).await.unwrap();
    assert_eq!(d.k.ctx(Actor::Owner, Some(&other)).call(GET, read.clone()).await.unwrap()["timing"], "later");
    assert!(d.call(SET, edit(&pinned, "standard", true)).await.is_err());
    d.ok(SET, json!({"previous":"later","timing":"earlier"})).await;
    let still = d.ok(GET, read.clone()).await;
    assert_eq!(still["timing"], "standard");
    assert!(d.call(SET, edit(&still, "later", true)).await.is_err());
    assert_eq!(d.ok(SET, edit(&still, "earlier", true)).await["scope"], "inherited");
    d.ok(SET, json!({"previous":"earlier","timing":"standard"})).await;
    assert!(d.call(SET, change).await.is_err());
    let d = d.restart().await;
    d.ok(SET, json!({"previous":"standard","timing":"later"})).await;
    let current = d.ok(GET, read).await;
    assert_eq!(current["scope"], "inherited");
    assert_eq!(current["history_tokens"], 39_000);
    assert!(d.brain.seen().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_meter_and_the_next_reply_follow_the_actual_account_even_with_the_same_model() {
    let first = Scripted::echo();
    let second = Scripted::echo();
    let hub = ProviderHub::empty();
    for (id, brain) in [("cedar", &first), ("willow", &second)] {
        brain.uses(Usage {
            context_tokens: Some(70_000),
            context_window: Some(100_000),
            ..Default::default()
        });
        hub.add(id, "Shop", brain.clone());
    }
    let d = Desk::on(hub, first.clone()).await;
    let read = json!({"provider_id":"cedar"});
    let shown = d.ok(GET, read.clone()).await;
    let mut forged = edit(&shown, "earlier", false);
    forged["provider"]["id"] = json!("willow");
    assert!(d.call(SET, forged).await.is_err());
    let saved = d.ok(SET, edit(&shown, "earlier", false)).await;
    assert_eq!(d.ok(GET, json!({"provider_id":"willow"})).await["percent"], 80);
    let chat = d.chat().await;
    let cedar = json!({"provider_id":"cedar","model":MODEL});
    d.ok("conversations.choose_ai", json!({"id":chat,"choice":cedar})).await;
    ask(&d, &chat, "Draft only. Wait for the price.").await;
    let query = json!({"id":chat});
    let view = d.ok(CONTEXT, query.clone()).await;
    assert_eq!(view["policy"]["percent"], 80);
    assert_eq!(view["agents"][0]["percent"], 70);
    assert_eq!(view["agents"][0]["provider_policy"]["percent"], 65);
    assert!(view["agents"][0]["provider_policy"]["revision"].is_null());
    ask(&d, &chat, "Correction. Use 15 dresses and do not send.").await;
    assert_eq!(first.compactions(), 1);
    let restored = d.ok(SET, edit(&saved, "standard", true)).await;
    ask(&d, &chat, "Still waiting.").await;
    assert_eq!(first.compactions(), 1);
    let pinned = d.ok(SET, edit(&restored, "earlier", false)).await;
    d.ok(
        "conversations.choose_ai",
        json!({"id":chat,"previous":cedar,"choice":{"provider_id":"willow","model":MODEL}}),
    )
    .await;
    ask(&d, &chat, "Check this draft.").await;
    ask(&d, &chat, "Check it again.").await;
    assert_eq!(second.compactions(), 0);
    let view = d.ok(CONTEXT, query).await;
    assert_eq!(view["agents"][0]["percent"], 70);
    assert!(view["agents"][0]["provider_policy"].is_null());
    d.k.ext::<ProviderHub>().unwrap().add("cedar", "Shop", Scripted::echo());
    assert!(d.call(SET, edit(&pinned, "later", false)).await.is_err());
    assert_eq!(d.ok(GET, read).await["scope"], "inherited");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stateless_chat_crosses_only_the_selected_history_limit_and_preserves_the_correction() {
    let d = Desk::new(Scripted::replying(|s| {
        vec![answer(if s.system.contains("You keep the memory") {
            "The first order was for twenty."
        } else {
            "Draft saved."
        })]
    }))
    .await;
    d.brain.uses(Usage::default()).can(Capabilities {
        sessions: false,
        compact: false,
        ..Default::default()
    });
    let chat = d.chat().await;
    ask(&d, &chat, &"Draft only. ".repeat(5_000)).await;
    ask(&d, &chat, &"Keep this draft. ".repeat(2_800)).await;
    let correction = "Correction. Make that fifteen. Wait for a price before sending.";
    ask(&d, &chat, correction).await;
    assert_eq!(d.brain.seen().len(), 3);
    let current = d.ok(GET, json!({"provider_id":PROVIDER})).await;
    d.ok(SET, edit(&current, "earlier", false)).await;
    let view = d.ok(CONTEXT, json!({"id":chat})).await;
    let row = &view["agents"][0];
    assert!(row["percent"].is_null());
    assert!((24_001..36_000).contains(&row["used_tokens"].as_u64().unwrap()));
    assert_eq!(row["provider_policy"]["history_tokens"], 24_000);
    assert_eq!(d.brain.seen().len(), 3);
    ask(&d, &chat, "What is still pending?").await;
    let requests = d.brain.seen();
    assert_eq!(requests.len(), 5);
    assert!(requests[3].system.contains("You keep the memory"));
    assert!(!requests[3].text().contains(correction));
    assert!(requests[4].history.iter().any(|m| m.text.contains(correction)));
    assert!(requests[4].text().contains("What is still pending?"));
    assert_eq!(d.said(&chat).await.len(), 8);
}

#[tokio::test(flavor = "multi_thread")]
async fn disconnect_retires_the_override_and_the_open_editor_even_if_the_id_returns() {
    let d = metered_desk(None).await;
    let read = json!({"provider_id":PROVIDER});
    let first = d.ok(GET, read.clone()).await;
    let pinned = d.ok(SET, edit(&first, "earlier", false)).await;
    let d = metered_desk(Some(d)).await;
    assert_eq!(d.ok(GET, read.clone()).await, pinned);
    d.ok("providers.disconnect", json!({"id":PROVIDER})).await;
    assert!(d.call(GET, read.clone()).await.is_err());
    assert!(d.call(SET, edit(&pinned, "later", false)).await.is_err());
    d.ok("providers.connect", json!({"id":PROVIDER})).await;
    let now = d.ok(GET, read).await;
    assert_eq!(now["scope"], "inherited");
    assert_ne!(now["provider"]["revision"], first["provider"]["revision"]);
    assert!(d.call(SET, edit(&first, "later", false)).await.is_err());
    // Each explicit connect makes one local setup request.
    assert_eq!(d.brain.seen().len(), 2);
    assert!(d.brain.seen().iter().all(|s| s.run_id.starts_with("test_")));
}

#[tokio::test(flavor = "multi_thread")]
async fn only_changes_to_the_scheduled_account_retire_a_background_summary() {
    for changed in [PROVIDER, "second"] {
        let d = Desk::new(Scripted::new([answer("I have the design.")])).await;
        let agent = d.review_agent().await;
        d.allow_reviews(&agent, 10, false).await;
        d.k.ext::<ProviderHub>().unwrap().add("second", "Other", Scripted::echo());
        let shown = d.ok(GET, json!({"provider_id":PROVIDER})).await;
        d.ok(SET, edit(&shown, "earlier", false)).await;
        d.brain.then([answer(&"weave.".repeat(4000))]);
        let chat = d.chat().await;
        ask(&d, &chat, &"Use indigo cloth. ".repeat(4300)).await;
        ask(&d, &chat, "Keep the next request intact.").await;
        let jobs = |state: &str| -> i64 {
            d.owner()
                .read(|db| {
                    Ok(db.query_row(
                        "SELECT count(*) FROM jobs WHERE kind='agents.background_summary' AND state=?",
                        [state],
                        |r| r.get(0),
                    )?)
                })
                .unwrap()
        };
        assert_eq!(jobs("queued"), 1);
        let before = d.ok(GET, json!({"provider_id":changed})).await;
        let later = d.ok(SET, edit(&before, "later", false)).await;
        d.ok(SET, edit(&later, before["timing"].as_str().unwrap(), false)).await;
        d.brain.then([answer("Indigo was chosen.")]);
        d.clock.advance(chausar_kernel::MINUTE);
        chausar_kernel::testkit::eventually("background check", || jobs("done") == 1).await;
        let view = d.ok(CONTEXT, json!({"id":chat})).await;
        if changed == PROVIDER {
            assert!(view["summary"].is_null());
            assert_eq!(d.brain.seen().len(), 2);
        } else {
            assert_eq!(view["summary"], "Indigo was chosen.");
            assert_eq!(d.brain.seen().len(), 3);
        }
    }
}
