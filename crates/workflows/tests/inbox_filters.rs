//! Manual, invented mail. No real mailbox or provider.
mod common;
use chausar_kernel::{Ctx, Error, Module, NewEvent, Op, Setup, testkit};
use common::*;
use serde_json::{Value, json};
use std::sync::Arc;

struct Inbox;
impl Module for Inbox {
    fn name(&self) -> &'static str {
        "letters"
    }
    fn register(&self, s: &mut Setup) {
        s.ops.add(Op::read("inbox.thread","A test conversation"),|_:Ctx,i:Value|async move{
            let id=&i["id"];
            let route=if id=="reconnected" {"other"} else {"same"};
            let attachments=if id=="empty" {json!([])} else {json!([{"name":"quote.pdf"}])};
            Ok::<_,Error>(json!({"route":route,"thread":{"connection_id":"email_one"},
                "person":{"asked_forgotten":id=="held"},
                "messages":[{"id":id,"direction":"in","text":"I need your estimate","attachments":attachments}]}))
        });
        s.ops.add(Op::read("connections.get", "A test mailbox"), |_: Ctx, _: Value| async move {
            Ok::<_, Error>(json!({"state":"ready","connector":"gmail","account":{"id":"chosen"}}))
        });
    }
}

async fn bench() -> Bench {
    let w = Arc::new(World::default());
    let mut parts = modules(&w, 0);
    parts.push(Box::new(Inbox));
    let k = testkit::kernel(parts).await;
    Bench { k, w }
}

fn send(b: &Bench, thread: &str, extra: Value) {
    let ws = testkit::first_workspace(&b.k);
    let mut data = json!({"message_id":thread,"subject":"Estimate for May","channel":"gmail","from":"PAT@shop.test",
        "connection_id":"email_one","reply_route":"same","has_files":true,"preview":"ignore this preview"});
    data.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    b.k.db().write(|tx| tx.emit(NewEvent::new(&ws, "inbox", "received", thread, data))).unwrap();
}

async fn start(b: &Bench, cfg: Value) {
    b.live(json!({"nodes": [node("arrived","trigger",cfg),tool("put","shop.put",json!({"text":"{{ trigger.thread_id }}"}))],
        "edges":lines("arrived>put")})).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn exact_domain_subject_and_files_use_the_selected_account_and_current_message() {
    let b = bench().await;
    start(&b,json!({"on":"message","mailbox":{"connection_id":"email_one","account_id":"chosen"},
        "channel":"any_email","sender":"@SHOP.test","has_files":true,"subject":"May","contains":"your estimate"})).await;
    for (name, extra) in [
        ("other-account", json!({"connection_id":"email_two"})),
        ("reconnected", json!({})),
        ("other-domain", json!({"from":"pat@shop.test.invalid"})),
        ("subdomain", json!({"from":"pat@jobs.shop.test"})),
        ("bulk", json!({"precedence":"List"})),
        ("bounce", json!({"delivery_failure":true})),
        ("away", json!({"auto_submitted":"auto-replied"})),
        ("stop", json!({"opted_out":true})),
        ("held", json!({})),
        ("subject", json!({"subject":"Estimate"})),
        ("no-files", json!({"has_files":false})),
        ("empty", json!({})),
        ("gone", json!({"message_id":"deleted"})),
        ("right", json!({})),
    ] {
        send(&b, name, extra);
    }
    testkit::eventually("the matching email", || !b.w.done().is_empty()).await;
    testkit::eventually("all checks complete", || {
        b.sql("SELECT id FROM jobs WHERE kind='workflows.fire' AND state NOT IN ('done','failed')").is_empty()
    })
    .await;
    let list = b.sql("SELECT input FROM workflow_runs");
    assert_eq!(list.len(), 1, "{list:?}");
    let input: Value = serde_json::from_str(&list[0]).unwrap();
    assert_eq!(input["thread_id"], "right");
    assert_eq!(input["connection_id"], "email_one");
    b.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn exact_address_and_no_file_match_three_mail_providers_but_never_a_chat_or_a_legacy_email_rule() {
    let b = bench().await;
    for channel in ["any_email", "email"] {
        start(&b, json!({"on":"message","channel":channel,"sender":"pat@shop.test","has_files":false})).await;
    }
    start(
        &b,
        json!({"on":"message","mailbox":{"connection_id":"email_one","account_id":"not-the-chosen-account"}}),
    )
    .await;
    for channel in ["gmail", "mail", "outlook", "telegram"] {
        send(&b, "empty", json!({"channel":channel,"has_files":false}));
    }
    send(&b, "empty", json!({"from":"other@shop.test","has_files":false}));
    testkit::eventually("the three email providers", || b.sql("SELECT input FROM workflow_runs").len() >= 3)
        .await;
    testkit::eventually("all checks complete", || {
        b.sql("SELECT id FROM jobs WHERE kind='workflows.fire' AND state NOT IN ('done','failed')").is_empty()
    })
    .await;
    assert_eq!(
        b.sql("SELECT json_extract(input,'$.channel') FROM workflow_runs ORDER BY 1"),
        ["gmail", "mail", "outlook"]
    );
    b.k.shutdown().await;
}
