//! Forgetting a person takes out their identity as their records hold it, and nothing of anybody
//! else's: not another person with the same first name, not the other people a message went to
//! together with them. A receipt keeps its bones (safety review five, finding 43).
use chausar_business::Business;
use chausar_kernel::testkit::{self, owner};
use chausar_kernel::*;
use serde_json::{Value, json};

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

fn receipt(k: &Kernel, key: &str) -> (String, String, i64, Value) {
    k.db()
        .read(|c| {
            Ok(c.query_row(
                "SELECT tool, state, created_at, request FROM receipts WHERE key=?",
                [key],
                |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        serde_json::from_str(&r.get::<_, String>(3)?).unwrap(),
                    ))
                },
            )?)
        })
        .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn somebody_with_the_same_first_name_and_the_others_on_a_message_are_left_alone() {
    let k = testkit::kernel(vec![Box::new(Business), Box::new(Mail)]).await;
    let me = owner(&k);
    me.call(
        "objects.create",
        json!({ "type": "customer", "fields": { "name": "Asha Rao", "email": "asha.rao@example.test" } }),
    )
    .await
    .unwrap();
    let other = me
        .call("objects.create", json!({ "type": "customer", "fields": { "name": "Asha Mehta", "email": "asha.mehta@example.test" } }))
        .await
        .unwrap()["id"]
        .clone();
    let to_both = json!({ "to": ["asha.rao@example.test", "ravi@example.test"], "text": "Dear Asha Rao and Ravi, the workshop is on Friday.", "key": "group" });
    let to_other = json!({ "to": ["asha.mehta@example.test"], "text": "Dear Asha, your order is ready.", "key": "other" });
    me.call("demo.send", to_both).await.unwrap();
    me.call("demo.send", to_other.clone()).await.unwrap();
    let before_other = receipt(&k, "demo:other");

    me.call("privacy.forget", json!({ "subject": "asha.rao@example.test" })).await.unwrap();

    // Asha Mehta: her record and her message are whole.
    let o = me.call("objects.get", json!({ "id": other })).await.unwrap();
    assert_eq!(o["fields"]["name"], "Asha Mehta");
    assert_eq!(receipt(&k, "demo:other"), before_other);
    // The message to both: that it was sent, when and how stays, and Ravi stays; Asha Rao goes.
    let (tool, state, at, req) = receipt(&k, "demo:group");
    assert_eq!((tool.as_str(), state.as_str()), ("demo.mail", "confirmed"));
    assert!(at > 0);
    let text = req.to_string();
    assert!(!text.contains("asha.rao@example.test") && !text.contains("Asha Rao"), "{text}");
    assert!(text.contains("ravi@example.test"), "{text}");
}
