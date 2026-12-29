use super::*;
use chausar_agents::Agents;
use chausar_kernel::Clock;
use chausar_providers::backend::{Found, Health};
use chausar_providers::manage::{ProviderKind, Providers};
use chausar_providers::testkit::{Account, PROVIDER};

async fn login(brain: &Scripted, who: &str) -> Health {
    Health { account: Some(who.into()), models: brain.models().await.unwrap(), ..Health::new(Found::Proven) }
}

async fn program() -> (Desk, Arc<Account>) {
    let home = testkit::temp_home();
    let clock = Clock::manual(testkit::START);
    let brain = Scripted::echo();
    let account = Account::new(brain.clone(), login(&brain, "first@example.test").await);
    let providers = Providers::only(vec![(PROVIDER, "Sample", ProviderKind::Program, account.clone())]);
    let world = Arc::new(World::default());
    let k = testkit::open(
        home.clone(),
        clock.clone(),
        vec![Box::new(providers), Box::new(Fixture(world.clone())), Box::new(Agents)],
    );
    k.start().await.unwrap();
    let d = Desk { k, home, clock, brain, world };
    assert_eq!(d.ok("providers.connect", json!({"id":PROVIDER})).await["state"], "ready");
    (d, account)
}

fn saved(d: &Desk) -> String {
    d.k.db()
        .read(|db| {
            Ok(db.query_row("SELECT session FROM agent_sessions WHERE session IS NOT NULL", [], |r| {
                r.get(0)
            })?)
        })
        .unwrap()
}

async fn switch(d: &Desk, account: &Account, who: &str) {
    account.becomes(login(&d.brain, who).await);
    let checks = account.checks();
    account.tells();
    eventually("program login to be observed", || {
        account.checks() > checks
            && d.k
                .db()
                .read(|db| {
                    Ok(db.query_row("SELECT account=? FROM providers WHERE id=?", [who, PROVIDER], |r| {
                        r.get::<_, bool>(0)
                    })?)
                })
                .unwrap()
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn clearing_after_a_login_switch_only_dispatches_for_the_account_that_saved_the_session() {
    let (d, account) = program().await;
    let old = d.chat().await;
    d.until(&text(&d.say(&old, "First conversation").await, "run_id"), "done").await;
    assert_eq!(kept(&d), 1);
    let initial = saved(&d);
    switch(&d, &account, "second@example.test").await;
    d.ok("conversations.clear", json!({"id":old})).await;
    eventually("first cleanup to settle", || cleaning(&d, &initial).0 == "done").await;
    assert!(
        !d.brain.forgotten().contains(&initial),
        "session {initial}, forgotten {:?}",
        d.brain.forgotten()
    );
    let history = d.ok("agents.removal_status", json!({})).await;
    let row = &history["chat_history"][0];
    assert_eq!(row["outcome"], "retained");
    assert_eq!(row["previous_account"], true);
    assert!(row["account"].is_null());
    assert!(!history.to_string().contains("example.test"));

    assert_eq!(d.ok("providers.connect", json!({"id":PROVIDER})).await["state"], "ready");
    let current = d.chat().await;
    d.until(&text(&d.say(&current, "Second conversation").await, "run_id"), "done").await;
    let second = saved(&d);
    switch(&d, &account, "second@example.test").await;
    d.ok("conversations.clear", json!({"id":current})).await;
    forgotten(&d, &[&second]).await;
    assert!(!d.brain.forgotten().contains(&initial));
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_mid_turn_login_change_cannot_claim_a_late_session_or_the_original_one() {
    use chausar_providers::testkit::Step;
    let (d, account) = program().await;
    let before = d.brain.forgotten();
    let agent = d.agent("Mira").await;
    let chat = in_chat(&d, &[&agent]).await;
    d.brain.then([
        Step::AwaitSteer,
        Step::Emit(TurnEvent::Started { session: Some("late#metadata".into()), model: None }),
        answer("Finished."),
    ]);
    let run = text(&d.say(&chat, "Work on this").await, "run_id");
    eventually("initial binding", || kept(&d) == 1).await;
    let initial = saved(&d);
    switch(&d, &account, "second@example.test").await;
    d.ok("messages.send", json!({"conversation_id":chat,"mode":"steer","text":"Finish now"})).await;
    d.until(&run, "done").await;
    let review = d.ok("agents.remove_preview", json!({"id":agent})).await;
    let input = json!({"id":agent,"reviewed":review["revision"]});
    d.ok("agents.remove", input.clone()).await;
    eventually("both sessions retained", || {
        cleaning(&d, &initial).0 == "done" && cleaning(&d, "late#metadata").0 == "done"
    })
    .await;
    assert_eq!(d.brain.forgotten(), before);
    let report = d.ok("agents.removal_status", input).await;
    let rows = report["removed"][0]["history"].as_array().unwrap();
    assert!(
        rows.iter().all(|row| row["outcome"] == "retained" && row["previous_account"] == true),
        "{report}"
    );
    assert!(!report.to_string().contains("late#metadata"));
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn resuming_an_unverified_session_does_not_give_it_the_current_login() {
    let (d, _) = program().await;
    let before = d.brain.forgotten();
    let chat = d.chat().await;
    let lead = id(&d.lead().await);
    bind(&d, &chat, &lead, PROVIDER, "legacy#old");
    bind(&d, &chat, &lead, PROVIDER, "legacy#new");
    d.until(&text(&d.say(&chat, "Continue").await, "run_id"), "done").await;
    assert_eq!(d.brain.last().unwrap().session.as_deref(), Some("legacy#new"));
    d.ok("conversations.clear", json!({"id":chat})).await;
    eventually("legacy history retained", || cleaning(&d, "legacy#old").0 == "done").await;
    assert_eq!(d.brain.forgotten(), before);
    assert_eq!(d.ok("agents.removal_status", json!({})).await["chat_history"][0]["outcome"], "retained");
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_login_change_after_enqueue_is_still_checked_before_dispatch() {
    let (d, account) = program().await;
    let chat = d.chat().await;
    d.until(&text(&d.say(&chat, "Keep a record").await, "run_id"), "done").await;
    let initial = saved(&d);
    let before = d.brain.forgotten();
    d.k.db()
        .write(|tx| {
            tx.execute_batch(
                "CREATE TRIGGER wait_for_login AFTER INSERT ON jobs WHEN NEW.kind='agents.leave_session'
            BEGIN UPDATE jobs SET run_at=NEW.created_at+60000 WHERE id=NEW.id; END;",
            )?;
            Ok(())
        })
        .unwrap();
    d.ok("conversations.clear", json!({"id":chat})).await;
    assert_eq!(cleaning(&d, &initial), ("queued".into(), 0));
    switch(&d, &account, "second@example.test").await;
    switch(&d, &account, "first@example.test").await;
    d.clock.advance(61000);
    eventually("prior login retained", || cleaning(&d, &initial).0 == "done").await;
    assert_eq!(d.brain.forgotten(), before);
    let status = d.ok("agents.removal_status", json!({})).await;
    assert_eq!(status["chat_history"][0]["outcome"], "retained");
    assert_eq!(status["chat_history"][0]["previous_account"], true);
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_success_reply_after_an_account_change_does_not_confirm_deletion_or_trigger_a_retry() {
    let (d, _) = program().await;
    let chat = d.chat().await;
    d.until(&text(&d.say(&chat, "One session").await, "run_id"), "done").await;
    let initial = saved(&d);
    d.k.db()
        .write(|tx| {
            // Simulate a sign-in at the boundary between the reply and the owner's report.
            tx.execute_batch(
                "CREATE TRIGGER switch_at_reply AFTER INSERT ON job_steps
            WHEN NEW.name='provider_outcome'
            BEGIN UPDATE providers SET account='second@example.test' WHERE id='scripted'; END;",
            )?;
            Ok(())
        })
        .unwrap();
    d.ok("conversations.clear", json!({"id":chat})).await;
    eventually("the reply to settle", || cleaning(&d, &initial).0 == "done").await;
    assert_eq!(d.brain.forgotten().iter().filter(|s| *s == &initial).count(), 1);
    let status = d.ok("agents.removal_status", json!({})).await;
    assert_eq!(status["chat_history"][0]["outcome"], "retained");
    assert_eq!(status["chat_history"][0]["previous_account"], true);
    d.k.shutdown().await;
}
