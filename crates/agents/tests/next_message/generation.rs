use super::*;
use chausar_kernel::{Code, Error};

async fn enable_local(d: &Desk, chat: &str) {
    d.ok(SET, json!({"conversation_id":chat,"enabled":true,"local_only":true})).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn local_questions_need_no_provider_turn_for_programs_or_model_apis() {
    for (provider, sessions, executes) in [
        ("claude", true, true),
        ("codex", true, true),
        ("pi-acp", false, true),
        ("acp", true, false),
        ("model-api", false, false),
    ] {
        let brain = Scripted::replying(|_| vec![answer("Two boxes cost ₹340.")]);
        brain.can(Capabilities { sessions, executes, ..brain.capabilities() });
        let hub = ProviderHub::empty();
        hub.add(provider, provider, brain.clone());
        let d = Desk::on(hub, brain).await;
        let chat = d.chat().await;
        let first = turn(&d, &chat, QUESTION).await;
        enable_local(&d, &chat).await;
        assert!(d.ok(GET, first).await["text"].is_null());
        let pair = turn(&d, &chat, "What about a second box?").await;
        finished(&d, 1).await;
        let offer = d.ok(GET, pair.clone()).await;
        assert_eq!(
            offer,
            json!({"enabled":true,"local_only":true,"text":"What does ₹340 include?"}),
            "{provider}"
        );
        assert!(d.ok(ASK, pair.clone()).await.is_null());
        assert_eq!(d.brain.seen().len(), 2);
        assert_eq!(d.said(&chat).await.len(), 4);
        assert_eq!(d.ok(REVIEWS, json!({})).await["counted_micros"], 0);
        assert_eq!(d.ok("agents.background_review_notice", json!({"conversation_id":chat})).await, false);
        set(&d, &chat, false).await;
        enable_local(&d, &chat).await;
        assert!(d.ok(GET, pair).await["text"].is_null());
        d.k.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn local_opt_in_never_becomes_permission_to_use_paid_reviews_or_post() {
    let d = Desk::new(Scripted::replying(|_| vec![answer(REPLY)])).await;
    let input = preferences(&d, 0, 10, true, true).await;
    d.ok(CONFIGURE, input).await;
    let chat = d.chat().await;
    let local = json!({"conversation_id":chat,"enabled":true,"local_only":true});
    let member = d.owner().with_actor(Actor::Person { device_id: "member".into(), role: Role::Member });
    assert!(member.call(SET, local.clone()).await.is_err());
    d.ok(SET, local).await;
    let err = d.call(SET, json!({"conversation_id":chat,"enabled":true})).await.unwrap_err();
    assert_eq!(err.code, Code::Conflict);
    let d = d.restart().await;
    let pair = turn(&d, &chat, QUESTION).await;
    finished(&d, 1).await;
    assert_eq!(d.ok(GET, pair.clone()).await["text"], "How much would the cheaper option save?");
    assert_eq!(d.said(&chat).await.len(), 2);
    let private = turn(&d, &chat, "Where is the password field?").await;
    finished(&d, 2).await;
    assert!(d.ok(GET, pair).await["text"].is_null());
    assert!(d.ok(GET, private).await["text"].is_null());
    assert_eq!(d.brain.seen().len(), 2);
    assert_eq!(d.ok(REVIEWS, json!({})).await["counted_micros"], 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn sampling_bounds_utf8_excerpts_but_checks_privacy_before_shortening() {
    let long = "डिब्बा ".repeat(180);
    let brain = Scripted::new([answer(&format!("Omitted start. {long} {REPLY}"))]);
    brain.then([answer(OFFER)]).then([answer(REPLY)]);
    let d = Desk::new(brain).await;
    ready(&d, 10, false).await;
    let chat = d.chat().await;
    set(&d, &chat, true).await;
    let pair = turn(&d, &chat, &format!("{QUESTION} {long} Omitted end.")).await;
    finished(&d, 1).await;
    assert_eq!(d.ok(GET, pair).await["text"], OFFER);
    let sample = d.brain.last().unwrap();
    assert_eq!(sample.model.as_deref(), Some(MODEL));
    assert!(sample.text().len() < 2500);
    assert!(sample.text().contains(QUESTION) && sample.text().contains(REPLY));
    assert!(!sample.text().contains("Omitted"));
    let private = turn(&d, &chat, &format!("{long} password")).await;
    finished(&d, 2).await;
    assert!(d.ok(GET, private).await["text"].is_null());
    assert_eq!(d.brain.seen().len(), 3);
}

#[tokio::test(flavor = "multi_thread")]
async fn manual_provider_errors_never_echo_the_prompt_or_retry() {
    let brain = Scripted::new([answer(REPLY)]);
    brain.then([Step::Fail(Error::unavailable(QUESTION).detail(REPLY))]);
    let d = Desk::new(brain).await;
    d.review_agent().await;
    let chat = d.chat().await;
    let pair = turn(&d, &chat, QUESTION).await;
    let err = d.call(ASK, pair.clone()).await.unwrap_err();
    let raw = serde_json::to_string(&err).unwrap();
    assert!(!raw.contains(QUESTION) && !raw.contains(REPLY));
    assert!(d.ok(ASK, pair).await.is_null());
    assert_eq!(d.brain.seen().len(), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_large_daily_budget_does_not_approve_an_expensive_sample_or_a_different_model() {
    let brain = Scripted::new([answer(REPLY)]);
    let hub = ProviderHub::empty();
    // One microdollar above the per-suggestion ceiling. The daily limit is ample.
    hub.add("agent", "Selected", Arc::new(Held(brain.clone(), Arc::new(Notify::new()), 1)));
    let other = Scripted::new([answer("A cheaper but unapproved answer.")]);
    hub.add("other", "Other", other.clone());
    let d = Desk::on(hub, brain).await;
    ready(&d, 500, false).await;
    let chat = d.chat().await;
    set(&d, &chat, true).await;
    let pair = turn(&d, &chat, QUESTION).await;
    finished(&d, 1).await;
    assert!(d.ok(GET, pair).await["text"].is_null());
    assert_eq!(d.brain.seen().len(), 1);
    assert!(other.seen().is_empty());
    assert_eq!(d.ok(REVIEWS, json!({})).await["counted_micros"], 0);
}
