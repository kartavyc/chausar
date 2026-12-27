//! What the owner sees before saying yes to a message: who it goes to by name, but only when the
//! business records name exactly one person, and the account it leaves from.

mod common;

use axum::routing::post;
use chausar_kernel::{Code, Ctx, Effect, Error, Module, Op, Setup, testkit};
use common::*;
use serde_json::{Value, json};

/// A stand-in for the business module's `objects.query`, with invented people.
struct Records;
#[async_trait::async_trait]
impl Module for Records {
    fn name(&self) -> &'static str {
        "records_stub"
    }
    fn register(&self, s: &mut Setup) {
        s.ops.add(Op::read("objects.query", "Stub query"), |_: Ctx, i: Value| async move {
            let people = [
                ("obj_asha", "Asha Traders", "+91 98000 00142", "asha@example.test"),
                ("obj_ravi", "Ravi Kumar", "+91 98111 22233", "shared@example.test"),
                ("obj_ravi2", "Ravi Kumar (old)", "+91 98111 22244", "shared@example.test"),
            ];
            let w = &i["where"][0];
            let (field, value) = (w["field"].as_str().unwrap(), w["value"].as_str().unwrap().to_string());
            let rows: Vec<Value> = people
                .iter()
                .filter(|(_, _, phone, email)| {
                    let digits: String = phone.chars().filter(char::is_ascii_digit).collect();
                    if field == "email" { email.contains(&value) } else { digits.contains(&value) }
                })
                .map(|(id, name, phone, email)| json!({ "id": id, "title": name, "fields": { "name": name, "phone": phone, "email": email } }))
                .collect();
            Ok::<Value, Error>(json!({ "rows": rows, "total": rows.len() }))
        });
    }
}

async fn bot(axum::extract::Path((bot, m)): axum::extract::Path<(String, String)>) -> axum::Json<Value> {
    let name = if bot.contains("111") { "asha_shop_bot" } else { "ravi_shop_bot" };
    axum::Json(match m.as_str() {
        "getMe" => {
            json!({ "ok": true, "result": { "id": 1, "is_bot": true, "first_name": name, "username": name } })
        }
        _ => json!({ "ok": true, "result": [] }),
    })
}

#[tokio::test(flavor = "multi_thread")]
async fn the_owner_sees_who_and_from_where() {
    let k = testkit::kernel(vec![Box::new(chausar_connect::Connect::default()), Box::new(Records)]).await;
    let ctx = testkit::owner(&k);
    let summary = |f: &chausar_kernel::Facts| f.summary.clone().unwrap_or_default();

    let (_, f) = ctx
        .facts(
            "inbox.send",
            &json!({ "channel": "whatsapp", "to": "+91 98000 00142", "text": "Hi", "key": "k1" }),
        )
        .await
        .unwrap();
    assert!(summary(&f).starts_with("Send a WhatsApp to Asha Traders"), "{f:?}");
    assert_eq!(f.recipient.as_deref(), Some("+91 98000 00142"), "rules match the bare address");
    assert_eq!(f.object_id.as_deref(), Some("obj_asha"));
    assert_eq!(f.recipient_name.as_deref(), Some("Asha Traders"));
    assert_eq!(f.recipient_note, None);
    assert_eq!(f.account, None);
    assert_eq!(f.connector.as_deref(), Some("whatsapp"));
    assert!(summary(&f).contains("account not chosen yet"), "no WhatsApp account: {f:?}");
    assert_eq!(f.effect, Some(Effect::Send));

    // The same number written the way WhatsApp gives it still matches by its digits.
    let (_, f) = ctx
        .facts(
            "inbox.send",
            &json!({ "channel": "whatsapp", "to": "919800000142", "text": "Hi", "key": "k2" }),
        )
        .await
        .unwrap();
    assert!(summary(&f).contains("Asha Traders"), "{f:?}");

    // Two records share this address: say so, never pick one.
    let (_, f) = ctx
        .facts(
            "inbox.send",
            &json!({ "channel": "gmail", "to": "shared@example.test", "text": "Hi", "key": "k3" }),
        )
        .await
        .unwrap();
    assert!(!summary(&f).contains("Ravi"), "{f:?}");
    assert_eq!(f.recipient.as_deref(), Some("shared@example.test"));
    assert_eq!(f.recipient_name, None);
    assert_eq!(f.recipient_note.as_deref(), Some("Matches 2 records"));
    assert!(summary(&f).starts_with("Send an email to shared@example.test"), "{f:?}");
    assert_eq!(f.object_id, None);

    // Nobody: said plainly.
    let (_, f) = ctx
        .facts(
            "inbox.send",
            &json!({ "channel": "gmail", "to": "new@example.test", "text": "Hi", "key": "k4" }),
        )
        .await
        .unwrap();
    assert_eq!(f.recipient.as_deref(), Some("new@example.test"));
    assert_eq!(f.recipient_note.as_deref(), Some("Not in your records"));
    assert!(summary(&f).starts_with("Send an email to new@example.test"), "{f:?}");

    // A Telegram chat id is never matched to a phone, even when its digits would.
    let url = serve(axum::Router::new().route("/{bot}/{method}", post(bot))).await;
    let cfg = json!({ "base_url": url, "long_poll_seconds": 0, "poll_seconds": 600 });
    let a = connect(&ctx, "telegram", json!({ "token": "111:a" }), cfg.clone()).await;
    let (_, f) = ctx.facts("telegram.send", &json!({ "to": "9198000001", "text": "Hi" })).await.unwrap();
    assert!(!summary(&f).contains("Asha"), "{f:?}");
    assert!(summary(&f).contains("asha_shop_bot"), "the only account, by name: {f:?}");
    assert!(f.account.as_deref().unwrap().contains("asha_shop_bot"), "{f:?}");
    assert_eq!(f.recipient.as_deref(), Some("9198000001"));

    // With a second bot the account is not guessed, in the facts or when sending.
    let b = connect(&ctx, "telegram", json!({ "token": "222:b" }), cfg).await;
    let (_, f) = ctx.facts("telegram.send", &json!({ "to": "777", "text": "Hi" })).await.unwrap();
    assert!(summary(&f).contains("account not chosen yet"), "{f:?}");
    let e = ctx.call("telegram.send", json!({ "to": "777", "text": "Hi" })).await.unwrap_err();
    assert_eq!(e.code, Code::InvalidInput, "{e:?}");
    assert_eq!(e.data.as_ref().unwrap()["choices"].as_array().unwrap().len(), 2, "{e:?}");
    let (_, f) =
        ctx.facts("telegram.send", &json!({ "to": "777", "text": "Hi", "connection_id": b })).await.unwrap();
    assert!(summary(&f).contains("ravi_shop_bot"), "{f:?}");
    let _ = a;

    // An agent is never sent to the owner for something that cannot run.
    let agent = testkit::agent(&k, "agent_desk");
    let e = agent.call("telegram.send", json!({ "to": "777", "text": "Hi" })).await.unwrap_err();
    assert_eq!(e.code, Code::InvalidInput, "which account first: {e:?}");
    let e = agent.call("gmail.send", json!({ "to": "asha@example.test", "text": "Hi" })).await.unwrap_err();
    assert_eq!(e.code, Code::AuthRequired, "not connected first: {e:?}");
    let e = agent
        .call(
            "inbox.send",
            json!({ "channel": "whatsapp", "to": "+91 98000 00142", "text": "Hi", "key": "a1" }),
        )
        .await
        .unwrap_err();
    assert_eq!(e.code, Code::AuthRequired, "{e:?}");
    ctx.call("connections.remove", json!({ "id": b })).await.unwrap();
    let e = agent
        .call("telegram.send", json!({ "to": "777", "text": "Hi", "connection_id": b }))
        .await
        .unwrap_err();
    assert_eq!(e.code, Code::AuthRequired, "a removed account: {e:?}");
    let approvals: i64 =
        k.db().read(|c| Ok(c.query_row("SELECT count(*) FROM approvals", [], |r| r.get(0))?)).unwrap();
    assert_eq!(approvals, 0, "nobody was asked about calls that could not run");
    // One account left: now it can run, so the owner is asked.
    let e = agent.call("telegram.send", json!({ "to": "777", "text": "Hi" })).await.unwrap_err();
    assert_eq!(e.code, Code::ApprovalRequired, "{e:?}");

    // Calendar invitations name the people invited.
    let (_, f) = ctx
        .facts("calendar.book", &json!({ "title": "Fitting", "start_at": testkit::START, "duration_minutes": 30, "key": "c1", "attendees": ["asha@example.test", "x@example.test"] }))
        .await
        .unwrap();
    assert!(summary(&f).contains("Invite Asha Traders, x@example.test (not in your records)"), "{f:?}");
    assert_eq!(f.recipient.as_deref(), Some("asha@example.test"));
    assert_eq!(f.recipients, vec!["x@example.test".to_string()], "every guest, bare");
    assert_eq!(f.recipient_name.as_deref(), Some("Asha Traders"));
    assert_eq!(f.effect, Some(Effect::Send));
    k.shutdown().await;
}
