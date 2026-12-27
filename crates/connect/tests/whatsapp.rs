//! WhatsApp Cloud API: webhook verification and signatures through `Routes`, messages and
//! delivery statuses filed once, the 24-hour window, and templates outside it.

mod common;

use axum::routing::post;
use chausar_kernel::{Code, testkit};
use common::*;
use hmac::{KeyInit, Mac};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

fn sign(secret: &str, body: &str) -> String {
    let mut m = hmac::Hmac::<sha2::Sha256>::new_from_slice(secret.as_bytes()).unwrap();
    m.update(body.as_bytes());
    format!("sha256={}", hex::encode(m.finalize().into_bytes()))
}

#[tokio::test(flavor = "multi_thread")]
async fn webhooks_are_verified_and_the_window_is_kept() {
    let sent: Arc<Mutex<Vec<Value>>> = Arc::default();
    let s2 = sent.clone();
    let graph = serve(
        axum::Router::new()
            .route(
                "/{id}/messages",
                post(move |axum::Json(b): axum::Json<Value>| {
                    let s = s2.clone();
                    async move {
                        s.lock().unwrap().push(b);
                        let n = s.lock().unwrap().len();
                        axum::Json(json!({ "messaging_product": "whatsapp", "messages": [{ "id": format!("wamid.out{n}") }] }))
                    }
                }),
            )
            .route(
                "/{waba}/message_templates",
                axum::routing::get(|| async {
                    axum::Json(json!({ "data": [{ "name": "booking_reminder", "language": "en", "status": "APPROVED",
                        "components": [{ "type": "BODY", "text": "Hi {{1}}, see you at {{2}}." }] }] }))
                }),
            )
            .fallback(|| async { axum::Json(json!({ "verified_name": "Cafe", "display_phone_number": "+91 90000 00000" })) }),
    )
    .await;
    let k = kernel(Some(Outreach::default())).await;
    let ctx = testkit::owner(&k);
    let id = connect(
        &ctx,
        "whatsapp",
        json!({ "token": "EAAtest", "phone_number_id": "1550", "business_account_id": "9001", "app_secret": "app-secret", "verify_token": "my phrase" }),
        json!({ "base_url": graph }),
    )
    .await;
    let hooks = serve(chausar_server::Routes::routes(&chausar_connect::wire::Hooks, &k)).await;
    let hook = format!("{hooks}/hooks/connect/whatsapp/{id}");
    let http = reqwest::Client::new();

    // Meta's verification handshake.
    let ok = http
        .get(&hook)
        .query(&[("hub.mode", "subscribe"), ("hub.verify_token", "my phrase"), ("hub.challenge", "1234")])
        .send()
        .await
        .unwrap();
    assert_eq!(ok.status(), 200);
    assert_eq!(ok.text().await.unwrap(), "1234");
    let bad = http
        .get(&hook)
        .query(&[("hub.mode", "subscribe"), ("hub.verify_token", "wrong"), ("hub.challenge", "1")])
        .send()
        .await
        .unwrap();
    assert_eq!(bad.status(), 403);

    let body = json!({ "object": "whatsapp_business_account", "entry": [{ "changes": [{ "field": "messages", "value": {
        "contacts": [{ "wa_id": "919811100000", "profile": { "name": "Ravi" } }],
        "messages": [{ "from": "919811100000", "id": "wamid.in1", "timestamp": "1767587000", "type": "text", "text": { "body": "Table for two at 8?" } }] } }] }] })
    .to_string();
    // A forged call is refused and files nothing.
    let forged = http
        .post(&hook)
        .header("x-hub-signature-256", sign("other", &body))
        .body(body.clone())
        .send()
        .await
        .unwrap();
    assert_eq!(forged.status(), 403);
    // Meta retries: the same message twice is filed once.
    for _ in 0..2 {
        let r = http
            .post(&hook)
            .header("x-hub-signature-256", sign("app-secret", &body))
            .header("content-type", "application/json")
            .body(body.clone())
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 200);
    }
    let threads = ctx.call("inbox.threads", json!({ "channel": "whatsapp" })).await.unwrap();
    assert_eq!(threads.as_array().unwrap().len(), 1);
    let t = threads[0]["id"].as_str().unwrap().to_string();
    assert_eq!(
        ctx.call("inbox.thread", json!({ "id": t })).await.unwrap()["messages"].as_array().unwrap().len(),
        1
    );

    // Inside the window: plain text.
    let r =
        ctx.call("inbox.send", json!({ "thread_id": t, "text": "Yes, booked.", "key": "w1" })).await.unwrap();
    assert_eq!(r["state"], "sent");
    assert_eq!(sent.lock().unwrap()[0]["type"], "text");
    assert_eq!(sent.lock().unwrap()[0]["to"], "919811100000");
    // Written to by number, as an assistant or a module does: the same conversation, so the 24 hours
    // since Ravi wrote count, and plain text goes.
    let r = ctx
        .call(
            "inbox.send",
            json!({ "to": "+91 98111 00000", "channel": "whatsapp", "text": "See you at 8.", "key": "w1b" }),
        )
        .await
        .unwrap();
    assert_eq!(r["state"], "sent", "{r}");
    assert_eq!(
        ctx.call("inbox.threads", json!({ "channel": "whatsapp" })).await.unwrap().as_array().unwrap().len(),
        1
    );

    // Delivery news, out of order: read before delivered. It ends at read.
    let status = |s: &str, ts: &str| {
        json!({ "entry": [{ "changes": [{ "value": { "statuses": [{ "id": "wamid.out1", "status": s, "timestamp": ts, "recipient_id": "919811100000" }] } }] }] }).to_string()
    };
    for (s, ts) in [("read", "1767588000"), ("delivered", "1767587900")] {
        let b = status(s, ts);
        http.post(&hook).header("x-hub-signature-256", sign("app-secret", &b)).body(b).send().await.unwrap();
    }
    let view = ctx.call("inbox.thread", json!({ "id": t })).await.unwrap();
    let out = view["messages"].as_array().unwrap().iter().find(|m| m["direction"] == "out").unwrap().clone();
    assert_eq!(out["delivery"], "read", "{out}");

    // A day later, text is refused with the way out; a template goes.
    k.clock().advance(25 * 3_600_000);
    let e = ctx
        .call("inbox.send", json!({ "thread_id": t, "text": "Still coming?", "key": "w2" }))
        .await
        .unwrap_err();
    assert_eq!(e.code, Code::NotAllowedNow, "{e:?}");
    assert!(e.recovery.unwrap().to_lowercase().contains("template"));
    let mut request = json!({ "thread_id": t, "template": { "name": "booking_reminder", "language": "en", "params": ["Ravi", "8 pm"] }, "key": "w3" });
    let r = ctx.call("inbox.send", request.clone()).await.unwrap();
    let again = ctx.call("inbox.send", request.clone()).await.unwrap();
    assert_eq!(r["message"]["id"], again["message"]["id"], "template replay reuses the original message");
    request["template"]["params"][1] = json!("9 pm");
    assert_eq!(ctx.call("inbox.send", request).await.unwrap_err().code, Code::InvalidInput);
    assert!(r["state"] == "sent" || r["state"] == "queued", "{r}");
    // WhatsApp took it and says later that it was not delivered, and why. Whoever sent it needs the
    // reason: a limit is not a wrong number.
    let news = json!({ "entry": [{ "changes": [{ "value": { "statuses": [{ "id": "wamid.out2", "status": "failed", "timestamp": "1767680000",
        "recipient_id": "919811100000", "errors": [{ "code": 131049, "title": "Not delivered to maintain healthy ecosystem engagement" }] }] } }] }] }).to_string();
    http.post(&hook)
        .header("x-hub-signature-256", sign("app-secret", &news))
        .body(news)
        .send()
        .await
        .unwrap();
    let (data, error): (String, String) = k
        .db()
        .read(|c| {
            Ok((
                c.query_row("SELECT data FROM events WHERE topic='inbox' AND kind='delivery' ORDER BY seq DESC LIMIT 1", [], |r| r.get(0))?,
                c.query_row("SELECT error FROM inbox_outbox WHERE state='failed'", [], |r| r.get(0))?,
            ))
        })
        .unwrap();
    let data: Value = serde_json::from_str(&data).unwrap();
    assert_eq!(
        (data["delivery_failure"].as_bool(), data["error"]["code"].as_i64()),
        (Some(true), Some(131049)),
        "{data}"
    );
    assert!(error.contains("healthy ecosystem"), "{error}");
    k.shutdown().await;
}
