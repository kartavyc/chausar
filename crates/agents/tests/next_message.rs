//! Automatic samples are engine work. No screen, timer or polling request starts one.
mod common;
#[path = "next_message/generation.rs"]
mod generation;
#[path = "next_message/plan_reserve.rs"]
mod plan_reserve;
use chausar_kernel::{Actor, MINUTE, Result, Role, testkit};
use chausar_providers::{
    ProviderHub,
    runtime::{Capabilities, Ended, ModelInfo, Runtime, TurnEvent, TurnRequest},
    testkit::{MODEL, Scripted, Step, answer},
};
use common::*;
use serde_json::{Value, json};
use std::sync::Arc;
use tokio::sync::{Notify, mpsc};

const GET: &str = "conversations.suggestion";
const SET: &str = "conversations.set_suggestions";
const ASK: &str = "conversations.suggest";
const OFFER: &str = "Which package weighs less?";
const QUESTION: &str = "Compare the two boxes.";
const REPLY: &str = "The small box costs less.";
const REVIEWS: &str = "agents.background_reviews";
const CONFIGURE: &str = "agents.set_background_reviews";

async fn ready(d: &Desk, cents: u32, proactive: bool) {
    let agent = d.review_agent().await;
    d.allow_reviews(&agent, cents, proactive).await;
}

async fn preferences(d: &Desk, reserve: u8, cents: u32, chat: bool, notice: bool) -> Value {
    let agent = d.review_agent().await;
    let settings = d.ok(REVIEWS, json!({"agent_id":agent})).await;
    json!({
        "previous":settings["revision"],
        "enable":{
            "agent_id":agent,
            "seen":settings["selection"]["seen"],
            "daily_limit":{"minor":cents,"currency":"USD"},
            "allow_reviews":true,
            "proactive_messages":notice,
            "reserve_percent":reserve,
            "suggest_in_chat":chat
        }
    })
}

async fn set(d: &Desk, chat: &str, enabled: bool) {
    d.ok(SET, json!({"conversation_id":chat, "enabled":enabled})).await;
}

async fn turn(d: &Desk, chat: &str, words: &str) -> Value {
    let sent = d.say(chat, words).await;
    let run = text(&sent, "run_id");
    d.until(&run, "done").await;
    let messages = d.ok("messages.list", json!({"conversation_id":chat})).await;
    let reply = messages.as_array().unwrap().iter().find(|m| m["run_id"] == run).unwrap();
    json!({"conversation_id":chat,"question_id":sent["message_id"],"reply_id":reply["id"]})
}

fn jobs(d: &Desk, state: &str) -> i64 {
    d.k.db()
        .read(|db| {
            Ok(db.query_row(
                "SELECT count(*) FROM jobs WHERE kind='agents.suggest' AND state=?",
                [state],
                |r| r.get(0),
            )?)
        })
        .unwrap()
}

async fn finished(d: &Desk, n: i64) {
    testkit::eventually("sample jobs ended", || jobs(d, "done") == n).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn away_for_minutes_then_back_and_restarted_never_bills_twice() {
    let brain = Scripted::new([answer(REPLY)]);
    brain.then([answer(OFFER)]).then([answer(REPLY)]).then([answer("How much could we save?")]);
    let d = Desk::new(brain).await;
    ready(&d, 10, false).await;
    let chat = d.chat().await;
    set(&d, &chat, true).await;
    let pair = turn(&d, &chat, QUESTION).await;
    // Nothing has read a suggestion. The engine made the sample while away.
    finished(&d, 1).await;
    let seen = d.brain.seen();
    assert_eq!(seen.len(), 2);
    let sample = &seen[1];
    assert_eq!(sample.run_id, seen[0].run_id);
    assert_eq!(sample.model.as_deref(), Some(MODEL));
    assert!(sample.text().contains(QUESTION) && sample.text().contains(REPLY));
    assert!(sample.history.is_empty() && sample.session.is_none());
    assert!(sample.tools.is_empty() && !sample.own_tools && !sample.network && !sample.had_mcp);
    d.clock.advance(3 * MINUTE);
    for _ in 0..2 {
        assert_eq!(d.ok(GET, pair.clone()).await, json!({"enabled":true,"local_only":false,"text":OFFER}));
    }
    assert_eq!(d.said(&chat).await.len(), 2);
    assert!(d.ok(ASK, pair.clone()).await.is_null());
    d.k.db()
        .read(|db| {
            for query in [
                "SELECT payload||ifnull(result,'') FROM jobs WHERE kind='agents.suggest'",
                "SELECT output FROM job_steps",
                "SELECT request||ifnull(response,'') FROM receipts",
                "SELECT data FROM events WHERE topic='chat_suggestions'",
            ] {
                let mut q = db.prepare(query)?;
                for value in q.query_map([], |r| r.get::<_, String>(0))? {
                    let value = value?;
                    assert!(![QUESTION, REPLY, OFFER].iter().any(|s| value.contains(*s)));
                }
            }
            Ok(())
        })
        .unwrap();

    let d = d.restart().await;
    assert_eq!(d.ok(GET, pair.clone()).await, json!({"enabled":true,"local_only":false,"text":null}));
    assert!(d.ok(ASK, pair).await.is_null());
    assert_eq!(d.brain.seen().len(), 2);
    let next = turn(&d, &chat, "Can we change the price?").await;
    finished(&d, 2).await;
    assert_eq!(d.ok(GET, next).await["text"], "How much could we save?");
    assert_eq!(d.brain.seen().len(), 4);
}

#[tokio::test(flavor = "multi_thread")]
async fn opt_in_is_local_to_this_chat_and_owner_and_never_backfills() {
    let d = Desk::new(Scripted::replying(|_| vec![answer(REPLY)])).await;
    let chat = d.chat().await;
    let initial = turn(&d, &chat, QUESTION).await;
    assert_eq!(d.ok(GET, initial.clone()).await, json!({"enabled":false,"local_only":false,"text":null}));
    let other = id(&d.ok("workspaces.create", json!({"kind":"business","name":"Other shop"})).await);
    let change = json!({"conversation_id":chat,"enabled":true});
    for ctx in [
        d.k.ctx(Actor::Owner, Some(&other)),
        d.owner().with_actor(Actor::Person { device_id: "one".into(), role: Role::Member }),
        d.owner().with_actor(Actor::Person { device_id: "two".into(), role: Role::Viewer }),
        testkit::agent(&d.k, &id(&d.lead().await)),
    ] {
        assert!(ctx.call(SET, change.clone()).await.is_err());
        assert!(ctx.call(GET, initial.clone()).await.is_err());
        assert!(ctx.call(ASK, initial.clone()).await.is_err());
    }
    set(&d, &chat, true).await;
    assert_eq!(d.ok(GET, initial).await, json!({"enabled":true,"local_only":false,"text":null}));
    let other_chat = d.chat().await;
    let other_pair = turn(&d, &other_chat, QUESTION).await;
    assert_eq!(d.ok(GET, other_pair).await["enabled"], false);
    set(&d, &chat, false).await;
    let latest = turn(&d, &chat, "Anything else?").await;
    assert_eq!(d.ok(GET, latest).await["enabled"], false);
    assert_eq!(d.brain.seen().len(), 3);
    assert_eq!(jobs(&d, "done") + jobs(&d, "queued") + jobs(&d, "running"), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn chat_opt_in_does_not_grant_background_review_consent() {
    let brain = Scripted::new([answer(REPLY)]);
    brain.then([answer(OFFER)]).then([answer(REPLY)]).then([answer(OFFER)]);
    let d = Desk::new(brain).await;
    let agent = d.review_agent().await;
    let chat = d.chat().await;
    set(&d, &chat, true).await;
    let pair = turn(&d, &chat, QUESTION).await;
    assert_eq!(jobs(&d, "done") + jobs(&d, "queued") + jobs(&d, "running"), 0);
    assert_eq!(d.ok(GET, pair.clone()).await, json!({"enabled":true,"local_only":false,"text":null}));
    assert_eq!(d.ok(ASK, pair.clone()).await, OFFER);
    assert_eq!(d.ok("agents.background_reviews", json!({})).await["counted_micros"], 0);

    d.allow_reviews(&agent, 10, false).await;
    assert_eq!(d.ok(GET, pair).await["text"], Value::Null);
    assert_eq!(jobs(&d, "done") + jobs(&d, "queued") + jobs(&d, "running"), 0);
    let next = turn(&d, &chat, "What would the larger box cost?").await;
    finished(&d, 1).await;
    assert_eq!(d.ok(GET, next).await["text"], OFFER);
    assert_eq!(d.brain.seen().len(), 4);
}

// Hold the return of a real scripted sample until the test changes the chat.
struct Held(Arc<Scripted>, Arc<Notify>, u64);
#[async_trait::async_trait]
impl Runtime for Held {
    fn capabilities(&self) -> Capabilities {
        self.0.capabilities()
    }
    fn review_cost_bound(&self, model: &str, bytes: usize, now: i64) -> Option<u64> {
        self.0.review_cost_bound(model, bytes, now).map(|cost| cost + self.2)
    }
    async fn review_turn(&self, req: TurnRequest, events: mpsc::Sender<TurnEvent>) -> Result<Ended> {
        self.turn(req, events).await
    }
    async fn models(&self) -> Result<Vec<ModelInfo>> {
        self.0.models().await
    }
    async fn forget(&self, session: &str) -> Result<bool> {
        // Scripted returns a synthetic session id even in these stateless tests.
        self.0.forget(session).await
    }
    async fn turn(&self, req: TurnRequest, events: mpsc::Sender<TurnEvent>) -> Result<Ended> {
        let result = self.0.turn(req, events).await?;
        if result.text == OFFER {
            self.1.notified().await;
        }
        Ok(result)
    }
}

async fn pending_with_budget(cents: u32) -> (Desk, Arc<Notify>, String, Value) {
    pending_with_delivery(cents, false).await
}

async fn pending_with_delivery(cents: u32, in_chat: bool) -> (Desk, Arc<Notify>, String, Value) {
    let brain = Scripted::new([answer(REPLY)]);
    brain.then([answer(OFFER)]);
    let hub = ProviderHub::empty();
    let release = Arc::new(Notify::new());
    hub.add("held", "Held", Arc::new(Held(brain.clone(), release.clone(), 0)));
    let d = Desk::on(hub, brain).await;
    let input = preferences(&d, 0, cents, in_chat, false).await;
    d.ok(CONFIGURE, input).await;
    let chat = d.chat().await;
    set(&d, &chat, true).await;
    let pair = turn(&d, &chat, QUESTION).await;
    d.turns(2).await;
    (d, release, chat, pair)
}

#[tokio::test(flavor = "multi_thread")]
async fn off_then_on_drops_a_paid_sample_and_a_racing_manual_request_cannot_repeat_it() {
    let (d, release, chat, pair) = pending_with_budget(10).await;
    assert!(d.ok(ASK, pair.clone()).await.is_null());
    set(&d, &chat, false).await;
    set(&d, &chat, true).await;
    release.notify_one();
    finished(&d, 1).await;
    assert!(d.ok(GET, pair).await["text"].is_null());
    assert_eq!(d.brain.seen().len(), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_message_during_sampling_retires_the_previous_offer() {
    let (d, release, chat, pair) = pending_with_budget(10).await;
    d.brain.then([answer("A new answer.")]).then([answer("How does the new one compare?")]);
    let new_pair = turn(&d, &chat, "Use a different box.").await;
    release.notify_one();
    finished(&d, 2).await;
    assert!(d.ok(GET, pair).await["text"].is_null());
    assert_eq!(d.ok(GET, new_pair).await["text"], "How does the new one compare?");
    assert_eq!(d.brain.seen().len(), 4);
    assert_eq!(d.ok(REVIEWS, json!({})).await["counted_micros"], 100);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_crash_after_dispatch_never_repeats_an_uncertain_sample() {
    let brain = Scripted::new([answer(REPLY)]);
    brain.then([Step::Hang]).then([answer("Do not repeat this.")]);
    let d = Desk::new(brain).await;
    ready(&d, 10, false).await;
    let chat = d.chat().await;
    set(&d, &chat, true).await;
    let pair = turn(&d, &chat, QUESTION).await;
    d.turns(2).await;
    let d = d.crash().await;
    d.clock.advance(MINUTE);
    finished(&d, 1).await;
    assert!(d.ok(ASK, pair.clone()).await.is_null());
    assert!(d.ok(GET, pair).await["text"].is_null());
    assert_eq!(d.brain.seen().len(), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn spent_budget_and_private_words_skip_the_extra_request() {
    let d = Desk::new(Scripted::replying(|_| vec![answer(REPLY)])).await;
    ready(&d, 10, false).await;
    let chat = d.chat().await;
    set(&d, &chat, true).await;
    let private = turn(&d, &chat, "Where is the password field?").await;
    finished(&d, 1).await;
    assert!(d.ok(GET, private).await["text"].is_null());
    let lead = d.lead().await;
    d.ok("agents.update", json!({"id":lead["id"],"budget":{"turns":1}})).await;
    let spent = turn(&d, &chat, QUESTION).await;
    finished(&d, 2).await;
    assert!(d.ok(GET, spent.clone()).await["text"].is_null());
    assert!(d.ok(ASK, spent).await.is_null());
    assert_eq!(d.brain.seen().len(), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn switching_off_before_the_job_starts_avoids_the_charge() {
    // A sample for another chat holds this workspace's lane.
    let (d, release, _, _) = pending_with_budget(10).await;
    let chat = d.chat().await;
    d.brain.then([answer(REPLY)]).then([answer("Should never sample this.")]);
    set(&d, &chat, true).await;
    let pair = turn(&d, &chat, QUESTION).await;
    assert_eq!(jobs(&d, "queued"), 1);
    set(&d, &chat, false).await;
    release.notify_one();
    finished(&d, 2).await;
    assert_eq!(d.ok(GET, pair).await, json!({"enabled":false,"local_only":false,"text":null}));
    assert_eq!(d.brain.seen().len(), 3);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_model_switch_while_away_invalidates_the_sample_without_using_the_new_model() {
    let (d, release, chat, pair) = pending_with_delivery(10, true).await;
    d.brain.then([answer("Unexpected sample.")]);
    let other = json!({"provider_id":"held","model":"another"});
    let changed = d.ok("conversations.choose_ai", json!({"id":chat,"choice":other})).await;
    assert_eq!(changed["choice"]["model"], "another");
    let restored = d.ok("conversations.choose_ai", json!({"id":chat,"previous":other})).await;
    assert!(restored["choice"].is_null());
    release.notify_one();
    finished(&d, 1).await;
    assert!(d.ok(GET, pair).await["text"].is_null());
    let seen = d.brain.seen();
    assert_eq!(seen.len(), 2);
    assert!(seen.iter().all(|request| request.model.as_deref() == Some(MODEL)));
    assert_eq!(d.said(&chat).await.len(), 2);
    assert_eq!(d.ok(REVIEWS, json!({})).await["counted_micros"], 50);
}

#[tokio::test(flavor = "multi_thread")]
async fn changing_the_primary_model_invalidates_queued_and_running_messages() {
    let (d, release, first, _) = pending_with_delivery(10, true).await;
    let second = d.chat().await;
    d.brain.then([answer(REPLY)]).then([answer("Unexpected sample.")]);
    set(&d, &second, true).await;
    turn(&d, &second, QUESTION).await;
    assert_eq!(jobs(&d, "queued"), 1);
    let agent = id(&d.lead().await);
    // The header defers changes for an active agent turn. Only reviews are pending here.
    let initial = json!({"provider_id":"held","model":MODEL});
    let other = json!({"provider_id":"held","model":"another"});
    let changed = d.ok("agents.update", json!({"id":agent,"ai":other,"expected_ai":initial})).await;
    assert_eq!(changed["model"], "another");
    assert!(changed["next_ai"].is_null());
    let restored = d.ok("agents.update", json!({"id":agent,"ai":initial,"expected_ai":other})).await;
    assert_eq!(restored["model"], MODEL);
    assert!(restored["next_ai"].is_null());
    release.notify_one();
    finished(&d, 2).await;
    let seen = d.brain.seen();
    assert_eq!(seen.len(), 3);
    assert!(seen.iter().all(|request| request.model.as_deref() == Some(MODEL)));
    assert_eq!(d.said(&first).await.len(), 2);
    assert_eq!(d.said(&second).await.len(), 2);
    let reviews = d.ok(REVIEWS, json!({})).await;
    assert_eq!(reviews["needs_consent"], true);
    assert_eq!(reviews["counted_micros"], 50);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_notice_requires_separate_consent_and_can_only_be_claimed_once() {
    for proactive in [false, true] {
        let brain = Scripted::new([answer(REPLY)]);
        brain.then([answer(OFFER)]);
        let d = Desk::new(brain).await;
        ready(&d, 10, proactive).await;
        let chat = d.chat().await;
        set(&d, &chat, true).await;
        let pair = turn(&d, &chat, QUESTION).await;
        finished(&d, 1).await;
        assert_eq!(d.ok(GET, pair).await["text"], OFFER);
        let notice = json!({"conversation_id": chat});
        let member = d.owner().with_actor(Actor::Person { device_id: "one".into(), role: Role::Member });
        assert!(member.call("agents.background_review_notice", notice.clone()).await.is_err());
        let (a, b) = tokio::join!(
            d.ok("agents.background_review_notice", notice.clone()),
            d.ok("agents.background_review_notice", notice)
        );
        assert_eq!(u8::from(a == true) + u8::from(b == true), u8::from(proactive));
        assert_eq!(d.said(&chat).await.len(), 2);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn simultaneous_learning_and_follow_up_share_one_reservation() {
    let (d, release, _, _) = pending_with_budget(1).await;
    let state = d.ok("agents.background_reviews", json!({})).await;
    assert_eq!(state["counted_micros"], 10_000);

    // The learning job uses its own lane so it can run during the held follow-up.
    d.brain.then([answer(REPLY)]);
    let learn = d.chat().await;
    turn(
        &d,
        &learn,
        "Before updating the workshop plan please check the ordering dates and the fabric needed for class.",
    )
    .await;
    d.clock.advance(11 * MINUTE);
    testkit::eventually("the learning job was refused before dispatch", || {
        d.k.db()
            .read(|db| {
                Ok(db.query_row(
                    "SELECT EXISTS(SELECT 1 FROM jobs WHERE kind='agents.learn' AND state='done'
             AND json_extract(payload,'$.conversation_id')=?)",
                    [&learn],
                    |r| r.get::<_, bool>(0),
                )?)
            })
            .unwrap()
    })
    .await;
    assert_eq!(d.brain.seen().len(), 3);
    release.notify_one();
    finished(&d, 1).await;
    assert_eq!(d.ok("agents.background_reviews", json!({})).await["counted_micros"], 50);
    d.clock.advance(chausar_kernel::DAY);
    assert_eq!(d.ok("agents.background_reviews", json!({})).await["counted_micros"], 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn replacing_a_client_under_the_same_provider_id_requires_new_consent() {
    let (d, release, chat, pair) = pending_with_delivery(10, true).await;
    let next = Scripted::replying(|_| vec![answer(REPLY)]);
    next.can(d.brain.capabilities());
    let hub = d.k.ext::<ProviderHub>().unwrap();
    hub.add("held", "Replacement workshop account", next.clone());
    assert_eq!(d.ok("agents.background_reviews", json!({})).await["needs_consent"], true);
    release.notify_one();
    finished(&d, 1).await;
    assert!(d.ok(GET, pair).await["text"].is_null());
    assert_eq!(d.said(&chat).await.len(), 2);

    let new_pair = turn(&d, &chat, QUESTION).await;
    finished(&d, 2).await;
    assert_eq!(next.seen().len(), 1);
    assert!(d.ok(GET, new_pair).await["text"].is_null());
    let agent = id(&d.lead().await);
    d.allow_reviews(&agent, 10, false).await;
    turn(&d, &chat, QUESTION).await;
    finished(&d, 3).await;
    assert_eq!(next.seen().len(), 3);
}

#[tokio::test(flavor = "multi_thread")]
async fn chat_delivery_needs_both_consents_and_creates_one_reader_only_message() {
    let brain = Scripted::new([answer(REPLY)]);
    brain.then([answer(REPLY)]).then([answer(OFFER)]).then([answer(REPLY)]);
    let d = Desk::new(brain).await;
    let input = preferences(&d, 0, 10, true, false).await;
    assert_eq!(d.ok(CONFIGURE, input).await["suggest_in_chat"], true);
    let chat = d.chat().await;
    turn(&d, &chat, QUESTION).await;
    assert_eq!(d.said(&chat).await.len(), 2);
    assert_eq!(d.brain.seen().len(), 1);

    set(&d, &chat, true).await;
    let pair = turn(&d, &chat, QUESTION).await;
    finished(&d, 1).await;
    let messages = d.ok("messages.list", json!({"conversation_id":chat})).await;
    let posted = &messages[0];
    assert_eq!(posted["sender"]["kind"], "agent");
    assert_eq!(posted["provenance"]["model"], MODEL);
    assert_eq!(posted["parts"][0]["type"], "automated_update");
    assert_eq!(posted["parts"][0]["text"], OFFER);
    assert!(posted["run_id"].is_null());
    assert!(d.ok(GET, pair.clone()).await["text"].is_null());
    assert!(d.ok(ASK, pair).await.is_null());
    assert_eq!(d.ok("agents.background_review_notice", json!({"conversation_id":chat})).await, false);
    assert_eq!(d.brain.seen().len(), 3);

    d.k.db().read(|db| {
        assert!(db.prepare_cached(
            "SELECT 1 FROM events WHERE entity_id=? AND topic='messages' AND kind='created' AND data->>'$.reader_update'=1",
        )?.exists([id(posted)])?);
        Ok(())
    }).unwrap();
    let d = d.restart().await;
    assert_eq!(d.said(&chat).await.iter().filter(|s| s.contains(OFFER)).count(), 1);
    set(&d, &chat, false).await;
    turn(&d, &chat, "Compare the box sizes.").await;
    let latest = d.brain.last().unwrap();
    assert!(!latest.text().contains(OFFER) && latest.history.iter().all(|line| !line.text.contains(OFFER)));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_posted_suggestion_can_also_have_an_independently_enabled_notice() {
    let brain = Scripted::new([answer(REPLY)]);
    brain.then([answer(OFFER)]);
    let d = Desk::new(brain).await;
    let input = preferences(&d, 0, 10, true, true).await;
    d.ok(CONFIGURE, input).await;
    let chat = d.chat().await;
    set(&d, &chat, true).await;
    turn(&d, &chat, QUESTION).await;
    finished(&d, 1).await;
    let notice = json!({"conversation_id":chat});
    assert_eq!(d.ok("agents.background_review_notice", notice.clone()).await, true);
    assert_eq!(d.ok("agents.background_review_notice", notice).await, false);
    assert_eq!(d.said(&chat).await.len(), 3);
}
