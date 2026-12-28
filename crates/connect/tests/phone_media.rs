//! Real operation registry and workspace checks with a local audio loopback.
#![cfg(debug_assertions)]

use chausar_connect::Connect;
use chausar_kernel::{Actor, Clock, Code, Ctx, Kernel, MINUTE, testkit};
use serde_json::{Value, json};

async fn review(c: &Ctx) -> Value {
    c.call("phone.media_review", json!({"transport":"loopback"})).await.unwrap()["call"].clone()
}

fn approval(call: &Value, consent: bool) -> Value {
    json!({"call":call,"consent":consent})
}

fn exchange(call: &Value, sequence: u8) -> Value {
    json!({"call":call,"sequence":sequence})
}

async fn refused(c: &Ctx, op: &str, input: Value, expected: Code) {
    assert_eq!(c.call(op, input).await.unwrap_err().code, expected, "{op}");
}

fn public_counts(k: &Kernel) -> (i64, i64) {
    k.db()
        .read(|db| {
            Ok((
                db.query_row("SELECT COUNT(*) FROM receipts", [], |row| row.get(0))?,
                db.query_row("SELECT COUNT(*) FROM events", [], |row| row.get(0))?,
            ))
        })
        .unwrap()
}

fn kernel() -> Kernel {
    testkit::open(testkit::temp_home(), Clock::manual(testkit::START), vec![Box::new(Connect::with(vec![]))])
}

#[tokio::test]
async fn exchanges_are_local_ordered_private_and_bound_to_the_review() {
    let k = kernel();
    let owner = testkit::owner(&k);
    let other =
        owner.call("workspaces.create", json!({"name":"Other studio","kind":"business"})).await.unwrap();
    let other = k.ctx(Actor::Owner, other["id"].as_str());
    let paired = owner.clone().with_device(Some("fixture-device"), true);
    let agent = testkit::agent(&k, "fixture-agent");
    assert_eq!(owner.call("phone.media_available", json!({})).await.unwrap(), true);
    assert_eq!(paired.call("phone.media_available", json!({})).await.unwrap(), false);
    refused(&owner, "phone.media_review", json!({"transport":"twilio"}), Code::Unavailable).await;
    refused(&agent, "phone.media_review", json!({"transport":"loopback"}), Code::Denied).await;
    refused(&paired, "phone.media_review", json!({"transport":"loopback"}), Code::Denied).await;

    let before = public_counts(&k);
    let replaced = review(&owner).await;
    let call = review(&owner).await;
    assert_ne!(call, replaced);
    refused(&owner, "phone.media_start", approval(&replaced, true), Code::Conflict).await;
    refused(&owner, "phone.media_start", approval(&call, false), Code::Denied).await;
    refused(&owner, "phone.media_turn", exchange(&call, 1), Code::Conflict).await;
    refused(&other, "phone.media_start", approval(&call, true), Code::Conflict).await;
    let mut wrong_line = call.clone();
    wrong_line["line_id"] = json!("different-line");
    let mut wrong_call = call.clone();
    wrong_call["call_id"] = json!("different-call");
    refused(&owner, "phone.media_start", approval(&wrong_line, true), Code::Conflict).await;
    refused(&owner, "phone.media_start", approval(&wrong_call, true), Code::Conflict).await;

    let (a, b) = tokio::join!(
        owner.call("phone.media_start", approval(&call, true)),
        owner.call("phone.media_start", approval(&call, true)),
    );
    assert_eq!(a.is_ok() as u8 + b.is_ok() as u8, 1);
    refused(&owner, "phone.media_review", json!({"transport":"loopback"}), Code::Conflict).await;
    refused(&owner, "phone.media_turn", exchange(&wrong_line, 1), Code::Conflict).await;
    refused(&owner, "phone.media_turn", exchange(&wrong_call, 1), Code::Conflict).await;
    refused(&other, "phone.media_turn", exchange(&call, 1), Code::Conflict).await;
    refused(&paired, "phone.media_turn", exchange(&call, 1), Code::Denied).await;
    refused(&owner, "phone.media_stop", wrong_call, Code::Conflict).await;
    refused(&owner, "phone.media_turn", exchange(&call, 2), Code::Conflict).await;

    assert_eq!(
        owner.call("phone.media_turn", exchange(&call, 1)).await.unwrap(),
        json!({"sequence":1,"caller":"ask_about_repair","assistant":"offer_repair_time","active":true}),
    );
    refused(&owner, "phone.media_turn", exchange(&call, 1), Code::Conflict).await;
    assert_eq!(
        owner.call("phone.media_turn", exchange(&call, 2)).await.unwrap(),
        json!({"sequence":2,"caller":"accept_repair_time","assistant":"confirm_repair_time","active":false}),
    );
    refused(&owner, "phone.media_turn", exchange(&call, 3), Code::Conflict).await;
    refused(&owner, "phone.media_start", approval(&call, true), Code::Conflict).await;
    assert_eq!(public_counts(&k), before);
}

#[tokio::test]
async fn stop_expiry_and_restart_revoke_media_and_approval() {
    let k = kernel();
    let owner = testkit::owner(&k);
    let call = review(&owner).await;
    owner.call("phone.media_start", approval(&call, true)).await.unwrap();
    owner.call("phone.media_turn", exchange(&call, 1)).await.unwrap();
    owner.call("phone.media_stop", call.clone()).await.unwrap();
    refused(&owner, "phone.media_turn", exchange(&call, 2), Code::Conflict).await;
    refused(&owner, "phone.media_start", approval(&call, true), Code::Conflict).await;

    let pending = review(&owner).await;
    owner.call("phone.media_stop", pending.clone()).await.unwrap();
    refused(&owner, "phone.media_start", approval(&pending, true), Code::Conflict).await;

    let pending = review(&owner).await;
    k.clock().advance(2 * MINUTE);
    refused(&owner, "phone.media_start", approval(&pending, true), Code::Conflict).await;
    let active = review(&owner).await;
    owner.call("phone.media_start", approval(&active, true)).await.unwrap();
    k.clock().advance(MINUTE);
    refused(&owner, "phone.media_turn", exchange(&active, 1), Code::Conflict).await;

    let moved = review(&owner).await;
    owner.call("phone.media_start", approval(&moved, true)).await.unwrap();
    let workspace = json!({"id":owner.workspace().unwrap()});
    owner.call("workspaces.archive", workspace.clone()).await.unwrap();
    owner.call("workspaces.restore", workspace).await.unwrap();
    refused(&owner, "phone.media_turn", exchange(&moved, 1), Code::Conflict).await;

    let call = review(&owner).await;
    owner.call("phone.media_start", approval(&call, true)).await.unwrap();
    owner.call("phone.media_turn", exchange(&call, 1)).await.unwrap();
    let home = testkit::power_cut(&k).home(&k).await;
    let reopened = testkit::open(home, k.clock().clone(), vec![Box::new(Connect::with(vec![]))]);
    let owner = testkit::owner(&reopened);
    refused(&owner, "phone.media_turn", exchange(&call, 2), Code::Conflict).await;
    refused(&owner, "phone.media_start", approval(&call, true), Code::Conflict).await;
    assert_ne!(review(&owner).await, call);
}
