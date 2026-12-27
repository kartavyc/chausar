//! Whether somebody is already in a conversation of an account, read from what the inbox says
//! about that conversation: only then is writing to them an answer, not a new message.

mod common;
use chausar_outreach::outside::{Account, is_answer};
use common::Desk;
use serde_json::{Value, json};

fn account() -> Account {
    Account {
        id: "con_tg".into(),
        connector: "telegram".into(),
        label: "desk_bot".into(),
        plain: "desk_bot".into(),
        usable: true,
        problem: None,
        keys: vec![],
        whose: None,
    }
}
fn thread(connection: &str, external: &str, group: bool) -> Value {
    json!({ "thread": { "id": "thr_1", "connection_id": connection, "external_thread": external, "channel": "telegram", "group_chat": group },
            "person": { "identities": [{ "channel": "telegram", "address": "777" }] }, "messages": [] })
}
async fn asks(d: &Desk, t: Value, to: &str) -> bool {
    d.inbox.thread_is(t);
    is_answer(&d.owner, &account(), "telegram", "thr_1", to).await
}

#[tokio::test(flavor = "multi_thread")]
async fn only_somebody_in_a_started_conversation_of_this_account_is_answered() {
    let d = Desk::new().await;
    assert!(asks(&d, thread("con_tg", "777", false), "777").await, "the plain case");
    assert!(!asks(&d, thread("con_tg", "777", false), "999").await, "somebody who is not in it");
    assert!(!asks(&d, thread("con_other", "777", false), "777").await, "another account's conversation");
    assert!(!asks(&d, thread("con_tg", "777", true), "777").await, "a group chat");
    // A conversation that began as a draft of ours, with nothing from them yet, is not an answer to anyone.
    assert!(!asks(&d, thread("con_tg", "new:t_abc", false), "777").await, "a conversation not yet started");
}
