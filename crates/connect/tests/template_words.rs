//! Safety finding 61: a message with a WhatsApp template says what the template says, read from the
//! account, at every door that hands one to the service (`inbox.send`, `inbox.draft`, the
//! connector's own `whatsapp.send`). Words written beside it that differ are refused, the question
//! shows the filled words, the conversation and the receipt keep what the service was given, and
//! a template whose words cannot be read is refused.

mod common;

use axum::extract::State;
use axum::routing::{get, post};
use chausar_kernel::approval::{self, Answer};
use chausar_kernel::{Code, Kernel, testkit};
use common::*;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

const TO: &str = "+919811100000";
const APPOINTMENT: &str = "Hello Asha, your appointment is at 10:30.";

#[derive(Default)]
struct Graph {
    sent: Mutex<Vec<Value>>,
    /// The body of the payment template, so a test can change what the account says.
    payment: Mutex<String>,
}

fn list(g: &Graph) -> Value {
    json!({ "data": [
        { "name": "appointment_reminder", "language": "en", "status": "APPROVED",
          "components": [{ "type": "BODY", "text": "Hello {{1}}, your appointment is at {{2}}." }] },
        { "name": "final_payment_notice", "language": "en", "status": "APPROVED",
          "components": [{ "type": "BODY", "text": g.payment.lock().unwrap().clone() }] },
    ] })
}

async fn desk(business_account: bool) -> (Kernel, Arc<Graph>) {
    let g = Arc::new(Graph::default());
    *g.payment.lock().unwrap() = "Final notice: {{1}} is due now. Pay at {{2}}.".into();
    let url = serve(
        axum::Router::new()
            .route(
                "/{id}/messages",
                post(|State(g): State<Arc<Graph>>, axum::Json(b): axum::Json<Value>| async move {
                    g.sent.lock().unwrap().push(b);
                    let n = g.sent.lock().unwrap().len();
                    axum::Json(json!({ "messages": [{ "id": format!("wamid.out{n}") }] }))
                }),
            )
            .route(
                "/{waba}/message_templates",
                get(|State(g): State<Arc<Graph>>| async move { axum::Json(list(&g)) }),
            )
            .fallback(|| async {
                axum::Json(json!({ "verified_name": "Cafe", "display_phone_number": "+91 90000 00000" }))
            })
            .with_state(g.clone()),
    )
    .await;
    let k = kernel(Some(Outreach::default())).await;
    let mut values = json!({ "token": "EAAtest", "phone_number_id": "1550", "app_secret": "app-secret", "verify_token": "my phrase" });
    if business_account {
        values["business_account_id"] = json!("9001");
    }
    connect(&testkit::owner(&k), "whatsapp", values, json!({ "base_url": url })).await;
    (k, g)
}

fn payment() -> Value {
    json!({ "name": "final_payment_notice", "language": "en", "params": ["INR 50,000", "https://pay.example/x"] })
}
fn reminder() -> Value {
    json!({ "name": "appointment_reminder", "language": "en", "params": ["Asha", "10:30"] })
}

/// Every door, the way an agent or the owner would call it, with the same words and template.
fn doors(text: Option<&str>, template: Value, n: usize) -> Vec<(&'static str, Value)> {
    let mut a = json!({ "to": TO, "channel": "whatsapp", "template": template, "key": format!("k{n}a") });
    let mut b = a.clone();
    b["key"] = json!(format!("k{n}b"));
    let mut c = json!({ "to": TO, "template": template, "key": format!("k{n}c") });
    if let Some(t) = text {
        a["text"] = json!(t);
        b["text"] = json!(t);
        c["text"] = json!(t);
    }
    vec![("inbox.send", a), ("inbox.draft", b), ("whatsapp.send", c)]
}

fn nothing_kept(k: &Kernel) -> i64 {
    k.db().read(|c| Ok(c.query_row("SELECT COUNT(*) FROM inbox_messages", [], |r| r.get(0))?)).unwrap()
}

/// The proof from the sixth review: the appointment words asked for, the payment template given.
#[tokio::test(flavor = "multi_thread")]
async fn other_words_beside_a_template_are_refused_at_every_door() {
    let (k, g) = desk(true).await;
    let owner = testkit::owner(&k);
    let agent = testkit::agent(&k, "agt_x");
    for (who, name) in [(&owner, "owner"), (&agent, "agent")] {
        for (op, input) in doors(Some(APPOINTMENT), payment(), if name == "owner" { 1 } else { 2 }) {
            let e = who.call(op, input).await.unwrap_err();
            assert!(
                e.message.contains("no words of its own") && e.message.contains("INR 50,000"),
                "{name} {op}: {e:?}"
            );
            assert_ne!(e.code, Code::ApprovalRequired, "{name} {op}: refused before anyone is asked");
        }
    }
    assert!(g.sent.lock().unwrap().is_empty(), "nothing reached the service");
    assert_eq!(nothing_kept(&k), 0, "nothing was kept as written either");
    k.shutdown().await;
}

/// The question shows what the template says; the yes is to that, the service gets the template,
/// and the conversation keeps the filled words, never the agent's.
#[tokio::test(flavor = "multi_thread")]
async fn the_question_shows_the_filled_words_and_the_conversation_keeps_them() {
    let (k, g) = desk(true).await;
    let owner = testkit::owner(&k);
    let agent = testkit::agent(&k, "agt_x");
    // The words may be written out in full, spaced differently: they are the template's.
    let ask = json!({ "to": TO, "channel": "whatsapp", "text": "Hello Asha,  your appointment is at 10:30.", "template": reminder(), "key": "w1" });
    let e = agent.call("inbox.send", ask).await.unwrap_err();
    assert_eq!(e.code, Code::ApprovalRequired, "{e:?}");
    let id = e.data.unwrap()["approval_id"].as_str().unwrap().to_string();
    let facts = k.db().read(|c| approval::get(c, &id)).unwrap().facts;
    let shown = serde_json::to_string(&facts.shown).unwrap();
    assert!(
        shown.contains(&format!("\"Message\",\"text\":\"{APPOINTMENT}\"")) || shown.contains(APPOINTMENT),
        "{shown}"
    );
    assert!(facts.summary.unwrap_or_default().contains(APPOINTMENT), "the one line says it too");
    approval::answer(
        &owner,
        Answer {
            id: id.clone(),
            approve: true,
            note: None,
            remember: None,
            limits: None,
            input: None,
            seen: Some(testkit::seen(&id)),
        },
    )
    .await
    .unwrap();
    testkit::eventually("the message to leave", || !g.sent.lock().unwrap().is_empty()).await;
    let sent = g.sent.lock().unwrap().clone();
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert_eq!(sent[0]["type"], "template");
    assert_eq!(sent[0]["template"]["name"], "appointment_reminder");
    let kept: Vec<String> = k
        .db()
        .read(|c| {
            let mut q = c.prepare("SELECT text FROM inbox_messages WHERE direction='out'")?;
            Ok(q.query_map([], |r| r.get::<_, String>(0))?.collect::<Result<_, _>>()?)
        })
        .unwrap();
    assert_eq!(kept, vec![APPOINTMENT.to_string()], "the conversation keeps what was sent");
    // The receipt keeps the same words as the input the service was given.
    let receipts: Vec<String> = k
        .db()
        .read(|c| {
            let mut q = c.prepare("SELECT request FROM receipts")?;
            Ok(q.query_map([], |r| r.get::<_, String>(0))?.collect::<Result<_, _>>()?)
        })
        .unwrap();
    assert!(receipts.iter().any(|r| r.contains(APPOINTMENT)), "{receipts:?}");
    k.shutdown().await;
}

/// The account changed what the template says after the question: the yes does not carry over.
#[tokio::test(flavor = "multi_thread")]
async fn a_template_reworded_by_the_account_after_the_question_takes_the_yes_back() {
    let (k, g) = desk(true).await;
    let owner = testkit::owner(&k);
    let agent = testkit::agent(&k, "agt_x");
    let ask = json!({ "to": TO, "channel": "whatsapp", "template": payment(), "key": "r1" });
    let e = agent.call("inbox.send", ask).await.unwrap_err();
    assert_eq!(e.code, Code::ApprovalRequired, "{e:?}");
    let id = e.data.unwrap()["approval_id"].as_str().unwrap().to_string();
    *g.payment.lock().unwrap() = "Final notice: {{1}} is due now. Pay to the new account at {{2}}.".into();
    let r = approval::answer(
        &owner,
        Answer {
            id: id.clone(),
            approve: true,
            note: None,
            remember: None,
            limits: None,
            input: None,
            seen: Some(testkit::seen(&id)),
        },
    )
    .await;
    // Either the yes is refused at once, or the send stops: nothing leaves either way.
    if r.is_ok() {
        for _ in 0..20 {
            tokio::time::sleep(std::time::Duration::from_millis(30)).await;
        }
    }
    assert!(g.sent.lock().unwrap().is_empty(), "{:?}", g.sent.lock().unwrap());
    k.shutdown().await;
}

/// A template whose words cannot be read from the account is not sent, at any door.
#[tokio::test(flavor = "multi_thread")]
async fn a_template_that_cannot_be_read_is_refused_at_every_door() {
    let (k, g) = desk(false).await;
    let owner = testkit::owner(&k);
    for (op, input) in doors(None, reminder(), 1) {
        let e = owner.call(op, input).await.unwrap_err();
        assert!(e.message.contains("could not be read") || e.message.contains("cannot see"), "{op}: {e:?}");
    }
    let (k2, g2) = desk(true).await;
    let owner2 = testkit::owner(&k2);
    // A name the account does not hold.
    let ghost = json!({ "name": "no_such_template", "language": "en", "params": [] });
    for (op, input) in doors(None, ghost, 1) {
        let e = owner2.call(op, input).await.unwrap_err();
        assert!(e.message.contains("not an approved template"), "{op}: {e:?}");
    }
    assert!(g.sent.lock().unwrap().is_empty() && g2.sent.lock().unwrap().is_empty());
    k.shutdown().await;
    k2.shutdown().await;
}

fn shown_of(k: &Kernel, id: &str) -> String {
    serde_json::to_string(&k.db().read(|c| approval::get(c, id)).unwrap().facts.shown).unwrap()
}

/// The connector's own `whatsapp.send`, asked of an agent with a template and no words of its own:
/// the question says what the template says, not only its name and values; the yes is to that.
#[tokio::test(flavor = "multi_thread")]
async fn a_direct_whatsapp_send_asks_with_the_filled_words_and_the_yes_is_bound_to_them() {
    let (k, g) = desk(true).await;
    let owner = testkit::owner(&k);
    let agent = testkit::agent(&k, "agt_x");
    let ask = json!({ "to": TO, "template": payment(), "key": "d1" });
    let e = agent.call("whatsapp.send", ask).await.unwrap_err();
    assert_eq!(e.code, Code::ApprovalRequired, "{e:?}");
    let id = e.data.unwrap()["approval_id"].as_str().unwrap().to_string();
    let shown = shown_of(&k, &id);
    assert!(
        shown.contains("Final notice: INR 50,000 is due now. Pay at https://pay.example/x.")
            && shown.contains("final_payment_notice")
            && shown.contains("Message"),
        "{shown}"
    );
    // The account rewords the template after the question: the yes does not carry over.
    *g.payment.lock().unwrap() = "Final notice: {{1}} is due now. Pay to the new account at {{2}}.".into();
    let r = approval::answer(
        &owner,
        Answer {
            id: id.clone(),
            approve: true,
            note: None,
            remember: None,
            limits: None,
            input: None,
            seen: Some(testkit::seen(&id)),
        },
    )
    .await;
    if r.is_ok() {
        for _ in 0..20 {
            tokio::time::sleep(std::time::Duration::from_millis(30)).await;
        }
    }
    assert!(g.sent.lock().unwrap().is_empty(), "{:?}", g.sent.lock().unwrap());
    k.shutdown().await;
}

/// Every verb that sends or publishes says every field it was given, so one added later cannot ask
/// without its words: a marker in each text field must be on the screen.
#[tokio::test(flavor = "multi_thread")]
async fn every_sending_verb_shows_everything_it_is_given() {
    let k = kernel(Some(Outreach::default())).await;
    let agent = testkit::agent(&k, "agt_x");
    let mut walked = 0;
    for m in hub(&k).manifests() {
        for v in m
            .verbs
            .iter()
            .filter(|v| matches!(v.effect, chausar_kernel::Effect::Send | chausar_kernel::Effect::Publish))
        {
            let mut input = serde_json::Map::new();
            let mut markers = vec![];
            for (field, def) in v.input_schema["properties"].as_object().into_iter().flatten() {
                let text = def["type"] == "string"
                    || def["type"].as_array().is_some_and(|t| t.iter().any(|x| x == "string"));
                if text && !matches!(field.as_str(), "connection_id" | "key") {
                    // Mail validates all three recipient lists before it builds the review.
                    // Keep a distinct, valid mailbox in each so we test the review itself.
                    let marker = if matches!(m.id.as_str(), "gmail" | "outlook" | "mail")
                        && v.name == "send"
                        && matches!(field.as_str(), "to" | "cc" | "bcc")
                    {
                        format!("zz-{field}-zz@example.test")
                    } else {
                        format!("zz-{field}-zz")
                    };
                    input.insert(field.clone(), json!(marker));
                    markers.push(marker);
                }
            }
            let name = format!("{}.{}", m.id, v.name);
            let (_, f) =
                agent.facts(&name, &Value::Object(input)).await.unwrap_or_else(|e| panic!("{name}: {e:?}"));
            let shown = serde_json::to_string(&f.shown).unwrap();
            assert!(f.unread.is_none() && shown.contains("From") && f.content.is_some(), "{name}: {shown}");
            for marker in markers {
                assert!(shown.contains(&marker), "{name} does not say {marker}: {shown}");
            }
            walked += 1;
        }
    }
    assert!(walked >= 8, "only {walked} sending verbs found");
    k.shutdown().await;
}
