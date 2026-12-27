//! What is deleted here is deleted from the runtime's own copy of the conversation as well.
mod common;
use chausar_kernel::testkit::eventually;
use chausar_kernel::{Code, Error};
use chausar_providers::ProviderHub;
use chausar_providers::runtime::{Capabilities, Ended, ModelInfo, Runtime, TurnEvent, TurnRequest};
use chausar_providers::testkit::{Scripted, answer, data};
use common::*;
use serde_json::json;
use std::sync::Arc;
use std::time::Duration;

fn kept(d: &Desk) -> i64 {
    let n = |c: &rusqlite::Connection| {
        Ok(c.query_row("SELECT count(*) FROM agent_sessions WHERE session IS NOT NULL", [], |r| r.get(0))?)
    };
    d.k.db().read(n).expect("counts")
}
async fn forgotten(d: &Desk, want: &[&str]) {
    let (brain, all) = (d.brain.clone(), want.iter().map(|s| s.to_string()).collect::<Vec<_>>());
    // While a conversation is busy its session is left alone, and tried again a little later.
    eventually("the runtime to forget", || {
        d.clock.advance(1000);
        all.iter().all(|s| brain.forgotten().contains(s))
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_deleted_conversation_is_deleted_everywhere() {
    let d = Desk::new(Scripted::echo()).await;
    let (conv, other) = (d.chat().await, d.chat().await);
    for c in [&conv, &other] {
        d.until(&text(&d.say(c, "A secret recipe").await, "run_id"), "done").await;
    }
    assert_eq!((kept(&d), d.brain.forgotten()), (2, vec![]));
    d.ok("conversations.remove", json!({ "id": conv })).await;
    forgotten(&d, &["scripted_0"]).await;
    assert_eq!((kept(&d), d.brain.forgotten()), (1, vec!["scripted_0".to_string()]), "and only that one");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_memory_forgotten_during_a_turn_does_not_live_on_in_its_session() {
    let d = Desk::new(Scripted::echo()).await;
    let m = d.ok("memory.save", json!({ "text": "Zubin prefers calls after six" })).await;
    let conv = d.chat().await;
    d.until(&text(&d.say(&conv, "When should I call Zubin?").await, "run_id"), "done").await;
    assert_eq!(kept(&d), 1);
    // The next turn goes on in that session, and is still running when the memory goes.
    d.brain.then([chausar_providers::testkit::Step::AwaitSteer, answer("Done.")]);
    let run = text(&d.say(&conv, "And where?").await, "run_id");
    d.turns(2).await;
    assert_eq!(d.brain.last().and_then(|s| s.session).as_deref(), Some("scripted_0"));
    d.ok("memory.forget", json!({ "id": m["id"] })).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(d.brain.forgotten(), Vec::<String>::new(), "not under a turn that is using it");
    d.ok("messages.send", json!({ "conversation_id": conv, "text": "Hurry", "mode": "steer" })).await;
    d.until(&run, "done").await;
    assert_eq!(kept(&d), 0, "and it is not put back");
    d.clock.advance(60_000);
    forgotten(&d, &["scripted_0"]).await;
    // The conversation itself goes on in a new one.
    d.until(&text(&d.say(&conv, "Still there?").await, "run_id"), "done").await;
    assert_eq!(d.brain.last().and_then(|s| s.session), None);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_passing_question_leaves_nothing_with_the_runtime() {
    let d = Desk::new(Scripted::replying(|s| {
        if s.system.contains("You check finished work") {
            return vec![data(
                json!({ "findings": [{ "number": 1, "met": true, "evidence": "Here it is." }] }),
            )];
        }
        vec![answer("The letter is written.")]
    }))
    .await;
    let lead = d.lead().await;
    let ask = json!({ "title": "Write the letter", "criteria": ["A letter exists"], "agent_id": lead["id"] });
    d.ok("tasks.create", ask).await;
    forgotten(&d, &["scripted_1"]).await;
    assert!(d.brain.seen()[1].system.contains("You check finished work"));
    assert_eq!(
        (kept(&d), d.brain.forgotten()),
        (1, vec!["scripted_1".to_string()]),
        "the work keeps its own"
    );
}

/// A program that cannot delete a conversation, and says so or fails each time.
struct Keeps(Arc<Scripted>, bool);
#[async_trait::async_trait]
impl Runtime for Keeps {
    fn capabilities(&self) -> Capabilities {
        self.0.capabilities()
    }
    async fn models(&self) -> chausar_kernel::Result<Vec<ModelInfo>> {
        self.0.models().await
    }
    async fn turn(
        &self,
        r: TurnRequest,
        events: tokio::sync::mpsc::Sender<TurnEvent>,
    ) -> chausar_kernel::Result<Ended> {
        self.0.turn(r, events).await
    }
    async fn forget(&self, _: &str) -> chausar_kernel::Result<bool> {
        if self.1 { Ok(false) } else { Err(Error::new(Code::Unavailable, "It cannot delete conversations.")) }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_owner_hears_when_a_copy_could_not_be_deleted() {
    let (brain, hub) = (Scripted::echo(), ProviderHub::empty());
    hub.add("keeps", "Keeps", Arc::new(Keeps(brain.clone(), false)));
    let d = Desk::on(hub, brain).await;
    let (conv, cleared) = (d.chat().await, d.chat().await);
    for c in [&conv, &cleared] {
        d.until(&text(&d.say(c, "A secret recipe").await, "run_id"), "done").await;
    }
    d.ok("conversations.remove", json!({ "id": cleared })).await;
    let gave_up = || {
        let sql = "SELECT state='failed' FROM jobs WHERE kind='agents.leave_session'";
        d.k.db().read(|c| Ok(c.query_row(sql, [], |r| r.get::<_, bool>(0))?)).expect("a job")
    };
    for _ in 0..200 {
        if gave_up() {
            break;
        }
        d.clock.advance(60 * 60_000);
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(gave_up(), "it is tried for a while and not for ever");
    tokio::time::sleep(Duration::from_millis(200)).await;
    let said = d.said(&conv).await;
    let told: Vec<&String> = said.iter().filter(|m| m.contains("could not delete its own copy")).collect();
    assert_eq!(told.len(), 1, "{said:#?}");
    assert!(told[0].starts_with("chausar: keeps could not"), "{told:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_owner_hears_at_once_when_a_provider_has_no_way_to_delete() {
    let (brain, hub) = (Scripted::echo(), ProviderHub::empty());
    hub.add("keeps", "Keeps", Arc::new(Keeps(brain.clone(), true)));
    let d = Desk::on(hub, brain).await;
    let (conv, cleared) = (d.chat().await, d.chat().await);
    for c in [&conv, &cleared] {
        d.until(&text(&d.say(c, "A secret recipe").await, "run_id"), "done").await;
    }
    d.ok("conversations.remove", json!({ "id": cleared })).await;
    let mut said = vec![];
    for _ in 0..100 {
        said = d.said(&conv).await;
        if said.iter().any(|m| m.contains("could not delete its own copy")) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("{said:#?}");
}

/// A question asked on its own leaves nothing with the program; a chat keeps its session.
#[tokio::test(flavor = "multi_thread")]
async fn a_question_on_its_own_leaves_nothing_with_the_program() {
    let d = Desk::new(Scripted::replying(|s| {
        vec![answer(if s.text().contains("When do we open") { "Seven." } else { "Hello." })]
    }))
    .await;
    let a = d.ok("agents.ask", json!({ "prompt": "When do we open?" })).await;
    assert_eq!(a["text"], "Seven.");
    let asked: Vec<String> = d.brain.seen().iter().filter_map(|s| s.session.clone()).collect();
    let made = format!("scripted_{}", d.brain.seen().len() - 1);
    let brain = d.brain.clone();
    let gone = made.clone();
    eventually("the question's session to go", move || brain.forgotten().contains(&gone)).await;
    let before = d.brain.forgotten();
    let conv = d.chat().await;
    let run = text(&d.say(&conv, "Hi").await, "run_id");
    d.until(&run, "done").await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(d.brain.forgotten(), before, "the chat keeps its own ({asked:?})");
}
