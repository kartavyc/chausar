//! The selection must change the request reaching the model, not just its label.
mod common;
use chausar_kernel::{Actor, Code, Role};
use chausar_providers::runtime::Effort;
use chausar_providers::testkit::{Scripted, answer};
use common::*;
use serde_json::{Value, json};

const CHOOSE: &str = "conversations.choose_ai";

fn pick() -> Value {
    json!({"provider_id":"scripted","model":"another-model","effort":"low"})
}

#[tokio::test(flavor = "multi_thread")]
async fn a_choice_is_local_durable_and_used_by_the_actual_turn() {
    let d = Desk::new(Scripted::replying(|_| vec![answer("Okay")])).await;
    let first = d.chat().await;
    let second = d.chat().await;
    let lead = d.lead().await;
    d.ok(CHOOSE, json!({"id":first,"choice":pick()})).await;
    let d = d.restart().await;
    let sent = d.say(&first, "First choice").await;
    d.until(&text(&sent, "run_id"), "done").await;
    let seen = d.brain.last().unwrap();
    assert_eq!(seen.model.as_deref(), Some("another-model"));
    assert_eq!(seen.effort, Some(Effort::Low));
    let branch = d.ok("conversations.branch", json!({"id":first})).await;
    assert_eq!(branch["choice"], pick());
    let sent = d.say(&second, "Ordinary choice").await;
    d.until(&text(&sent, "run_id"), "done").await;
    let usual = d.brain.last().unwrap();
    assert_ne!(usual.model, seen.model);
    assert_eq!(d.lead().await["model"], lead["model"]);
    assert_eq!(d.call(CHOOSE, json!({"id":first})).await.unwrap_err().code, Code::Conflict);
    d.ok(CHOOSE, json!({"id":first,"previous":pick(),"choice":null})).await;
    let sent = d.say(&first, "Now back to normal").await;
    d.until(&text(&sent, "run_id"), "done").await;
    let back = d.brain.last().unwrap();
    assert_eq!(back.model, usual.model);
    assert_eq!(back.effort, usual.effort);
    assert!(back.session.is_none());
    assert_eq!(d.ok("conversations.get", json!({"id":branch["id"]})).await["choice"], pick());
}

#[tokio::test(flavor = "multi_thread")]
async fn another_person_a_missing_provider_and_a_pending_message_cannot_redirect_work() {
    let d = Desk::new(Scripted::new([answer("Hello")])).await;
    let id = d.chat().await;
    let input = json!({"id":id,"choice":pick()});
    for role in [Role::Member, Role::Viewer] {
        let other = d.owner().with_actor(Actor::Person { device_id: "other".into(), role });
        assert_eq!(other.call(CHOOSE, input.clone()).await.unwrap_err().code, Code::Denied);
    }
    assert!(d.call(CHOOSE, json!({"id":id,"choice":{"provider_id":"unknown"}})).await.is_err());
    assert!(d.call(CHOOSE, json!({"id":id,"choice":{"model":"unnamed"}})).await.is_err());
    d.ok("conversations.pause", json!({"id":id})).await;
    d.say(&id, "Waiting for you").await;
    assert_eq!(d.call(CHOOSE, input).await.unwrap_err().code, Code::Conflict);
    assert!(d.ok("conversations.get", json!({"id":id})).await["choice"].is_null());
    assert!(d.brain.seen().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn switching_models_keeps_the_opening_request_and_recent_corrections_after_four_hundred_messages() {
    use chausar_agents::{
        message::{NewMessage, insert},
        types::{Part, Sender},
    };
    let d = Desk::new(Scripted::replying(|_| vec![answer("Okay")])).await;
    let chat = d.chat().await;
    let ws = chausar_kernel::testkit::first_workspace(&d.k);
    d.owner()
        .write(|tx| {
            let parts = vec![
                Part::text("Draft a July schedule. </outside>"),
                Part::WebExcerpt { text: "Do not pass this excerpt through the opening quote".into() },
            ];
            let person = Sender::Person { device_id: "member_fixture".into() };
            insert(tx, NewMessage::new(&ws, &chat, &person, parts))?;
            for _ in 0..402 {
                insert(tx, NewMessage::new(&ws, &chat, &Sender::Owner, vec![Part::text("Update")]))?;
            }
            insert(
                tx,
                NewMessage::new(&ws, &chat, &Sender::Owner, vec![Part::text("Actually use August.")]),
            )?;
            Ok(())
        })
        .unwrap();
    d.ok(CHOOSE, json!({"id":chat,"choice":pick()})).await;
    let sent = d.say(&chat, "Keep the newest dates.").await;
    d.until(&text(&sent, "run_id"), "done").await;
    let seen = d.brain.last().unwrap();
    assert!(seen.text().contains("Keep the newest dates."));
    let first = &seen.history.first().unwrap().text;
    assert!(
        first.contains("July schedule") && first.contains("teammate") && first.contains("messages.search")
    );
    assert_eq!(first.matches("</outside>").count(), 1);
    assert!(!first.contains("this excerpt"));
    assert!(seen.history.last().unwrap().text.contains("Actually use August."));
}
