//! `objects.erase_fields` empties a record's own fields, and only where the record's fields are
//! written. A message or a request to send one that names the record keeps every word, even when
//! its keys are called like the erased fields (safety review five, finding 43).
use chausar_business::Business;
use chausar_kernel::testkit::{self, agent, owner};
use chausar_kernel::*;
use serde_json::{Value, json};

/// A stand-in for sending a message about a record: it asks the owner when an agent calls it, and
/// keeps a receipt of what left.
struct Mail;
#[async_trait::async_trait]
impl Module for Mail {
    fn name(&self) -> &'static str {
        "mail_demo"
    }
    fn register(&self, s: &mut Setup) {
        s.ops.add(Op::new(Effect::Send, "demo.send", "Send a message"), |c: Ctx, v: Value| async move {
            let key = format!("demo:{}", v["key"].as_str().unwrap_or_default());
            let r = c
                .external("demo.mail", &key, "Send a message", v.clone(), || async {
                    Dispatch::Confirmed(json!({"ok": true}))
                })
                .await?;
            Ok::<Value, Error>(json!({ "receipt": r.id }))
        });
    }
}

async fn ok(c: &Ctx, op: &str, v: Value) -> Value {
    c.call(op, v).await.unwrap_or_else(|e| panic!("{op}: {e:?}"))
}

async fn settled(me: &Ctx, id: &str) -> Value {
    for _ in 0..300 {
        let a = ok(me, "approvals.get", json!({"id": id})).await;
        if a["state"] != "approved" {
            return a;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    panic!("never ran")
}

#[tokio::test(flavor = "multi_thread")]
async fn erasing_fields_called_like_a_messages_keys_leaves_the_messages_whole() {
    let k = testkit::kernel(vec![Box::new(Business), Box::new(Mail)]).await;
    let (me, bot) = (owner(&k), agent(&k, "agt_1"));
    ok(
        &me,
        "objects.type_save",
        json!({ "name": "note_card", "title": "Note card", "plural": "Note cards", "title_field": "name", "fields": [
            { "key": "name", "title": "Name", "kind": "text" }, { "key": "to", "title": "To", "kind": "text" }, { "key": "text", "title": "Text", "kind": "text" } ] }),
    )
    .await;
    let rec = ok(
        &bot,
        "objects.create",
        json!({ "type": "note_card", "fields": { "name": "Trial entry", "text": "A note of its own" } }),
    )
    .await["id"]
        .clone();
    let about = json!({ "type": "note_card", "id": rec });
    // One the owner said yes to, which left; one still waiting.
    let send =
        |to: &str, text: &str, key: &str| json!({ "to": to, "text": text, "key": key, "about": about });
    let first = bot
        .call("demo.send", send("ravi@vendor.example", "Please pay invoice INVENTED-0001.", "a"))
        .await
        .unwrap_err();
    let first = first.data.unwrap()["approval_id"].as_str().unwrap().to_string();
    ok(&me, "approvals.answer", json!({ "id": first, "seen": testkit::seen(&first), "approve": true })).await;
    assert_eq!(settled(&me, &first).await["state"], "done");
    let waiting =
        bot.call("demo.send", send("meera@vendor.example", "Please pay today.", "b")).await.unwrap_err();
    let waiting = waiting.data.unwrap()["approval_id"].as_str().unwrap().to_string();
    let rows = |k: &Kernel| -> String {
        k.db()
            .read(|c| {
                Ok(c.query_row(
                    "SELECT (SELECT group_concat(summary||request, ';') FROM receipts)||'|'||(SELECT group_concat(state||input, ';') FROM approvals WHERE tool='demo.send')",
                    [],
                    |r| r.get::<_, String>(0),
                )?)
            })
            .unwrap()
    };
    let before = rows(&k);

    // The agent asks to erase them; the owner's yes runs it.
    if let Err(e) = bot.call("objects.erase_fields", json!({ "ids": [rec], "fields": ["to", "text"] })).await
    {
        let id = e.data.unwrap()["approval_id"].as_str().unwrap().to_string();
        ok(&me, "approvals.answer", json!({ "id": id, "seen": testkit::seen(&id), "approve": true })).await;
        settled(&me, &id).await;
    }
    assert_eq!(rows(&k), before, "a message about the record was changed");
    assert!(ok(&me, "objects.get", json!({"id": rec})).await["fields"].get("text").is_none());

    // The waiting one still asks, with every word it had; the owner reads it again, since the
    // record it names changed.
    let a = ok(&me, "approvals.get", json!({ "id": waiting })).await;
    assert_eq!(a["state"], "pending");
    assert_eq!(a["input"]["to"], "meera@vendor.example");
}

/// A request still waiting to change the erased fields is withdrawn, not left to bring them back.
#[tokio::test(flavor = "multi_thread")]
async fn a_waiting_change_to_the_erased_fields_is_withdrawn() {
    struct Careful;
    #[async_trait::async_trait]
    impl Module for Careful {
        fn name(&self) -> &'static str {
            "careful"
        }
        fn register(&self, s: &mut Setup) {
            s.autonomy(|_, _, _| Ok(Autonomy::Suggest));
        }
    }
    let k = testkit::kernel(vec![Box::new(Business), Box::new(Careful)]).await;
    let (me, bot) = (owner(&k), agent(&k, "agt_1"));
    let customer = ok(
        &me,
        "objects.create",
        json!({ "type": "customer", "fields": { "name": "Asha Rao", "email": "asha@example.test" } }),
    )
    .await;
    let rec = &customer["id"];
    let fields = json!({"email": "asha.new@example.test"});
    let direct = bot.call("objects.update", json!({"id":rec, "fields":fields})).await.unwrap_err();
    assert_eq!(direct.code, Code::Denied);
    let e = bot
        .call("objects.customer_edit", json!({"id":rec, "version":customer["version"], "fields":fields}))
        .await
        .unwrap_err();
    assert_eq!(e.code, Code::ApprovalRequired);
    let id = e.data.unwrap()["approval_id"].as_str().unwrap().to_string();
    ok(&me, "objects.erase_fields", json!({ "ids": [rec], "fields": ["email"] })).await;
    let a = ok(&me, "approvals.get", json!({ "id": id })).await;
    assert_eq!(a["state"], "withdrawn", "{a}");
    assert!(!a.to_string().contains("asha.new@example.test"), "{a}");
}
