//! The sender's second message must be a fresh, specific reply to their first one.
use super::*;

const CONFIRM: &str = "Confirm pairing";

async fn waiting(s: &Shop) -> i64 {
    let code = s.code(777, "new").await;
    let parent = s.arrives(777, 777, &code).await;
    assert_eq!(s.status(777).await["awaiting_confirmation"], true);
    assert_eq!(s.agent(777).await, "old");
    parent
}

async fn desk() -> Shop {
    let s = shop().await;
    s.arrives(777, 777, "Can I collect today?").await;
    s.give(777, "old").await;
    s
}

#[tokio::test(flavor = "multi_thread")]
async fn only_a_direct_reply_to_the_identifying_message_counts_once() {
    let s = desk().await;
    let code = s.code(777, "new").await;
    s.arrives(777, 777, CONFIRM).await;
    let parent = s.arrives(777, 777, &code).await;
    let repeated = s.arrives(777, 777, &code).await;
    let quoted = s.updates.lock().unwrap()[(parent - 1) as usize]["message"].clone();
    s.reply(777, repeated, CONFIRM).await;
    s.reply(777, parent, "yes").await;
    s.reply(777, 1, CONFIRM).await;
    s.arrives(777, 777, CONFIRM).await;
    s.reply(888, parent, CONFIRM).await;
    s.telegram_message(-50, 777, CONFIRM, json!({"reply_to_message": quoted})).await;
    s.telegram_message(
        777,
        777,
        CONFIRM,
        json!({
            "reply_to_message": quoted, "forward_origin":{"type":"user"}, "quote":{"text":code}
        }),
    )
    .await;
    let account = s.k.db().read(|db| connection::get(db, &s.ws, &s.connection)).unwrap();
    let imported = Inbound {
        external_id: "copy".into(),
        thread: "777".into(),
        from: "777".into(),
        meta: json!({"context_id": format!("777:{parent}"),"reply_to_message":quoted,"quote":{"text":code}}),
        text: CONFIRM.into(),
        ..Default::default()
    };
    chausar_connect::poll::receive(&s.owner(), &account, &[imported], None).unwrap();
    assert_eq!(s.agent(777).await, "old");
    assert_eq!(s.status(777).await["awaiting_confirmation"], true);
    s.reply(777, parent, CONFIRM).await;
    assert_eq!(s.agent(777).await, "new");
    s.give(777, "old").await;
    s.reply(777, parent, CONFIRM).await;
    assert_eq!(s.agent(777).await, "old");
    assert_eq!(
        s.count("SELECT count(*) FROM events WHERE kind='assigned' AND json_extract(data,'$.by')='sender'"),
        1
    );
    s.nowhere(&code);
    s.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_replacement_cancel_or_original_deadline_ends_confirmation() {
    let s = desk().await;
    let first = waiting(&s).await;
    let second = waiting(&s).await;
    s.reply(777, first, CONFIRM).await;
    assert_eq!(s.agent(777).await, "old");
    assert_eq!(s.status(777).await["awaiting_confirmation"], true);
    let id = s.thread(777).await["id"].clone();
    s.owner().call("inbox.pair_cancel", json!({"thread_id":id})).await.unwrap();
    s.reply(777, second, CONFIRM).await;
    assert_eq!(s.agent(777).await, "old");
    let code = s.code(777, "new").await;
    s.k.clock().advance(9 * 60_000);
    let parent = s.arrives(777, 777, &code).await;
    assert_eq!(s.status(777).await["awaiting_confirmation"], true);
    s.k.clock().advance(60_000);
    s.reply(777, parent, CONFIRM).await;
    assert_eq!(s.agent(777).await, "old");
    assert!(s.status(777).await["agent_id"].is_null());
    s.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn rechecks_the_connection_agent_owner_and_destination_at_confirmation() {
    let s = desk().await;
    let sql = |q: &str| s.k.db().write(|tx| Ok(tx.execute_batch(q)?)).unwrap();
    for (change, restore) in [
        ("UPDATE agents SET hidden=1 WHERE id='new'", "UPDATE agents SET hidden=0 WHERE id='new'"),
        ("UPDATE inbox_threads SET external_thread='778'", "UPDATE inbox_threads SET external_thread='777'"),
        (
            "UPDATE connections SET account=json_set(account,'$.handle','other')",
            "UPDATE connections SET account=json_set(account,'$.handle','@shop_bot')",
        ),
    ] {
        let parent = waiting(&s).await;
        sql(change);
        s.reply(777, parent, CONFIRM).await;
        sql(restore);
        assert_eq!(s.agent(777).await, "old");
        assert!(s.status(777).await["agent_id"].is_null());
    }
    let parent = waiting(&s).await;
    s.give(777, "new").await;
    s.give(777, "old").await;
    s.reply(777, parent, CONFIRM).await;
    assert_eq!(s.agent(777).await, "old");
    sql("CREATE TABLE fixture_device(grant_id TEXT); INSERT INTO fixture_device VALUES('one')");
    let screen = s.owner().with_device(Some("screen"), true);
    let made = screen.call("inbox.pair_start", s.asking(777, "new").await).await.unwrap();
    let parent = s.arrives(777, 777, made["code"].as_str().unwrap()).await;
    assert_eq!(s.status(777).await["awaiting_confirmation"], true);
    sql("UPDATE fixture_device SET grant_id='two'");
    s.reply(777, parent, CONFIRM).await;
    assert_eq!(s.agent(777).await, "old");
    assert!(s.status(777).await["agent_id"].is_null());
    s.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn reopening_the_same_home_cannot_resume_an_unfinished_pairing() {
    let mut s = desk().await;
    let parent = waiting(&s).await;
    let home = testkit::power_cut(&s.k).home(&s.k).await;
    s.k = testkit::open(
        home,
        s.k.clock().clone(),
        vec![Box::new(Connect::default()), Box::new(Team), Box::new(Outreach::default())],
    );
    s.k.clock().advance(5000);
    s.k.start().await.unwrap();
    assert!(s.status(777).await["agent_id"].is_null());
    s.reply(777, parent, CONFIRM).await;
    assert_eq!(s.agent(777).await, "old");
    let fresh = waiting(&s).await;
    s.reply(777, fresh, CONFIRM).await;
    assert_eq!(s.agent(777).await, "new");
    s.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn forwarded_codes_and_replaced_credentials_cannot_grant_access() {
    let s = desk().await;
    let code = s.code(777, "new").await;
    let forwarded = s.telegram_message(777, 777, &code, json!({"forward_origin":{"type":"user"}})).await;
    assert!(s.status(777).await["agent_id"].is_null());
    s.reply(777, forwarded, CONFIRM).await;
    assert_eq!(s.agent(777).await, "old");
    s.nowhere(&code);

    let parent = waiting(&s).await;
    // A repair can replace credentials while keeping the same account and clock.
    let key = connection::secret_name(&s.connection, "token");
    let token = chausar_kernel::Secret::new(format!("123456:{}", chausar_kernel::new_id("fixture")));
    s.k.db().write(|tx| s.k.vault().put(tx, &key, &token)).unwrap();
    s.reply(777, parent, CONFIRM).await;
    assert_eq!(s.agent(777).await, "old");
    assert!(s.status(777).await["agent_id"].is_null());
    let last = waiting(&s).await;
    s.arrives(777, 777, "STOP").await;
    s.reply(777, last, CONFIRM).await;
    assert_eq!(s.agent(777).await, "old");
    s.k.shutdown().await;
}
