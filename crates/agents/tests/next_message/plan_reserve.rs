use super::*;
use chausar_agents::Agents;
use chausar_kernel::{Clock, HOUR};
use chausar_providers::{
    backend::{Found, Health, Limit},
    manage::{ProviderKind, Providers},
    testkit::{Account, PROVIDER},
};

async fn fixture() -> (Desk, Arc<Account>) {
    let brain = Scripted::replying(|s| {
        vec![answer(if s.system.contains("Draft ONE short") { OFFER } else { REPLY })]
    });
    let clock = Clock::manual(testkit::START);
    let home = testkit::temp_home();
    let world = Arc::new(World::default());
    let initial = Health { models: brain.models().await.unwrap(), ..Health::new(Found::Proven) };
    let account = Account::new(brain.clone(), initial);
    let k = testkit::open(
        home.clone(),
        clock.clone(),
        vec![
            Box::new(Providers::only(vec![(PROVIDER, "Workshop plan", ProviderKind::Api, account.clone())])),
            Box::new(Fixture(world.clone())),
            Box::new(Agents),
        ],
    );
    k.start().await.unwrap();
    let d = Desk { k, home, clock, brain, world };
    assert_eq!(d.ok("providers.connect", json!({"id":PROVIDER})).await["state"], "ready");
    (d, account)
}

fn limit(used_percent: f64, resets_at: Option<i64>) -> Limit {
    Limit {
        name: "Workshop plan".into(),
        used_percent,
        credits_available: None,
        resets_at,
        window_minutes: Some(300),
    }
}

async fn reading(d: &Desk, account: &Account, name: &str, found: Found, limits: Vec<Limit>) {
    account.becomes(Health { account: Some(name.into()), limits, ..Health::new(found) });
    d.ok("providers.detect", json!({"id":PROVIDER})).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn plan_reserve_uses_fresh_reported_windows_and_keeps_the_existing_cap() {
    let (d, account) = fixture().await;
    let reset = d.k.now() + 5 * HOUR;
    let fresh = || vec![limit(12.0, Some(reset)), limit(54.5, Some(reset))];
    reading(&d, &account, "Workshop account", Found::Proven, fresh()).await;
    let settings = preferences(&d, 20, 1, false, false).await;
    let mut invalid = settings.clone();
    invalid["enable"]["reserve_percent"] = json!(101);
    assert!(d.call(CONFIGURE, invalid).await.is_err());
    let saved = d.ok(CONFIGURE, settings).await;
    assert_eq!(saved["selection"]["remaining_percent"], 45);
    assert_eq!(saved["reserve_percent"], 20);
    let chat = d.chat().await;
    set(&d, &chat, true).await;
    let count_samples = || d.brain.seen().iter().filter(|s| s.system.contains("Draft ONE short")).count();

    let first = turn(&d, &chat, QUESTION).await;
    finished(&d, 1).await;
    assert_eq!(d.ok(GET, first).await["text"], OFFER);
    assert_eq!(d.ok(REVIEWS, json!({})).await["counted_micros"], 50);
    assert_eq!(count_samples(), 1);

    // A second call cannot reserve its maximum price even with room on the plan.
    let blocked = turn(&d, &chat, QUESTION).await;
    finished(&d, 2).await;
    assert!(d.ok(GET, blocked).await["text"].is_null());
    assert_eq!(count_samples(), 1);

    let input = preferences(&d, 20, 10, false, false).await;
    d.ok(CONFIGURE, input).await;
    for (n, (found, windows)) in [
        (Found::Proven, vec![limit(2.0, Some(reset)), limit(80.0, Some(reset))]),
        (Found::Proven, vec![limit(2.0, Some(d.k.now()))]),
        (Found::Proven, vec![limit(2.0, None)]),
        (Found::Proven, vec![limit(-1.0, Some(reset))]),
        (Found::Proven, vec![]),
        (Found::Proven, fresh()),
        (Found::Unproven, vec![]),
    ]
    .into_iter()
    .enumerate()
    {
        reading(&d, &account, "Workshop account", found, windows).await;
        if n == 5 {
            // The snapshot is old even though the provider's window has not reset.
            d.clock.advance(HOUR);
        }
        let pair = turn(&d, &chat, QUESTION).await;
        finished(&d, n as i64 + 3).await;
        assert!(d.ok(GET, pair).await["text"].is_null(), "reading {n} should block");
        assert_eq!(count_samples(), 1);
    }
    assert_eq!(d.ok(REVIEWS, json!({})).await["counted_micros"], 50);
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn switching_the_reported_account_away_and_back_retires_the_saved_grant() {
    let (d, account) = fixture().await;
    reading(&d, &account, "Workshop account", Found::Proven, vec![]).await;
    let before = preferences(&d, 0, 10, true, true).await;
    d.ok(CONFIGURE, before.clone()).await;
    reading(&d, &account, "Second workshop", Found::Proven, vec![]).await;
    reading(&d, &account, "Workshop account", Found::Proven, vec![]).await;
    assert_eq!(d.ok("providers.test", json!({"id":PROVIDER})).await["ok"], true);
    let status = d.ok(REVIEWS, json!({})).await;
    assert_eq!(status["needs_consent"], true);
    assert_eq!(status["suggest_in_chat"], false);
    assert_eq!(status["proactive_messages"], false);
    let mut stale = before;
    stale["previous"] = status["revision"].clone();
    assert!(d.call(CONFIGURE, stale).await.is_err());
    d.k.shutdown().await;
}
