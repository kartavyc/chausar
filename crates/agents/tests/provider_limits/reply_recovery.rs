//! Both providers are loopback fixtures. Hold the replacement's first request
//! open to exercise steering, then advance the engine clock through its limit.
use super::*;
use chausar_agents::{
    message::{self, NewMessage},
    types::{Part, Sender},
};
use chausar_kernel::Code;

struct Review {
    c: Ctx,
    chat: String,
    earlier: String,
    id: String,
    original: String,
    replacement: Server,
    attempt: Value,
}

async fn review(hold: Option<Arc<Notify>>) -> Review {
    review_on(start().await, hold).await
}

async fn review_on((k, c): (Kernel, Ctx), hold: Option<Arc<Notify>>) -> Review {
    let first = Server::start(None).await;
    let replacement = Server::start(hold).await;
    let original = first.add(&c, "Print desk").await;
    let second = replacement.add(&c, "Quote desk").await;
    let created = c.call("conversations.create", json!({"title":"Invitations"})).await.unwrap();
    let chat = created["id"].as_str().unwrap().to_owned();
    c.call("conversations.choose_ai", json!({"id":chat,"choice":{"provider_id":original,"model":"small"}}))
        .await
        .unwrap();
    let earlier = k
        .db()
        .write(|tx| {
            message::insert(
                tx,
                NewMessage::new(c.workspace()?, &chat, &Sender::Owner, vec![Part::text("Delivery separate")]),
            )
        })
        .unwrap();
    let sent =
        c.call("messages.send", json!({"conversation_id":chat,"text":"Prepare the quote"})).await.unwrap();
    let id = sent["run_id"].as_str().unwrap().to_owned();
    let blocked = until(&c, &id, "waiting").await;
    assert!(blocked["reply_revision"].is_string(), "{blocked}");
    let list = c.call("providers.list", json!({})).await.unwrap();
    let provider = list.as_array().unwrap().iter().find(|p| p["id"] == second).unwrap();
    let attempt = json!({"id":id,"revision":blocked["reply_revision"],"account_revision":provider["backup_revision"],
                          "choice":{"provider_id":second,"model":"small"}});
    Review { c, chat, earlier, id, original, replacement, attempt }
}

#[tokio::test]
async fn a_second_limit_keeps_later_messages_and_steering_off_the_one_off_ai() {
    let release = Arc::new(Notify::new());
    let Review { c, chat, id, original, replacement, attempt, .. } = review(Some(release.clone())).await;
    c.call("runs.finish_reply", attempt).await.unwrap();
    eventually("replacement receives the reviewed prompt", || replacement.count() == 1).await;
    let active = run(&c, &id).await;
    assert_eq!(active["state"], "working");
    let words = "Do not share trade prices";
    let queued =
        c.call("messages.send", json!({"conversation_id":chat,"mode":"steer","text":words})).await.unwrap();
    assert_eq!(queued["delivery"], "queued");
    let steer = json!({"id":queued["message_id"],"expected_text":words,"expected_run_id":id,"expected_turn":active["turn"]});
    assert_eq!(c.call("messages.queue_steer", steer).await.unwrap_err().code, Code::Conflict);
    assert!(c.call("runs.steer", json!({"id":id,"text":words})).await.is_err());
    c.call("messages.queue_cancel", json!({"id":queued["message_id"]})).await.unwrap();
    release.notify_one();
    let waiting = until(&c, &id, "waiting").await;
    assert_eq!(waiting["turn"], active["turn"]);
    assert!(c.call("runs.resume", json!({"id":id,"note":words})).await.is_err());
    let later = c.call("messages.send", json!({"conversation_id":chat,"text":words})).await.unwrap();
    let next = later["run_id"].as_str().unwrap();
    assert_ne!(next, id);
    assert_eq!(run(&c, next).await["choice"]["provider_id"], original);
    assert_eq!(run(&c, &id).await["waiting"], waiting["waiting"]);
    let at = waiting["waiting"][0]["until"].as_i64().unwrap();
    c.k.clock().advance(at - c.k.now() + 1);
    assert_eq!(until(&c, &id, "failed").await["error"]["code"], "conflict");
    assert_eq!(replacement.count(), 1);
    assert!(!replacement.work.lock().unwrap()[0].contains(words));
    c.k.shutdown().await;
}

#[tokio::test]
async fn an_earlier_edit_invalidates_both_confirmation_and_a_later_automatic_retry() {
    let Review { c, earlier, id, replacement, mut attempt, .. } = review(None).await;
    let other = testkit::owner(&c.k);
    let edit = |text: &str| json!({"id":earlier,"text":text,"rerun":false});
    other.call("messages.edit", edit("Delivery included")).await.unwrap();
    assert_eq!(c.call("runs.finish_reply", attempt.clone()).await.unwrap_err().code, Code::Conflict);
    assert_eq!(replacement.count(), 0);
    let fresh = run(&c, &id).await;
    assert_ne!(fresh["reply_revision"], attempt["revision"]);
    attempt["revision"] = fresh["reply_revision"].clone();
    c.call("runs.finish_reply", attempt).await.unwrap();
    eventually("fresh review reaches the selected AI", || replacement.count() == 1).await;
    let waiting = until(&c, &id, "waiting").await;
    assert!(replacement.work.lock().unwrap()[0].contains("Delivery included"));
    other.call("messages.edit", edit("Private supplier margin")).await.unwrap();
    assert_eq!(c.call("runs.resume", json!({"id":id})).await.unwrap_err().code, Code::Conflict);
    let at = waiting["waiting"][0]["until"].as_i64().unwrap();
    c.k.clock().advance(at - c.k.now() + 1);
    assert_eq!(until(&c, &id, "failed").await["error"]["code"], "conflict");
    assert_eq!(replacement.count(), 1);
    c.k.shutdown().await;
}

#[tokio::test]
async fn a_rate_limit_notice_alone_does_not_invalidate_the_replacement() {
    let Review { c, replacement, attempt, id, .. } = review(None).await;
    c.call("runs.finish_reply", attempt).await.unwrap();
    eventually("first reviewed call", || replacement.count() == 1).await;
    let waiting = until(&c, &id, "waiting").await;
    let at = waiting["waiting"][0]["until"].as_i64().unwrap();
    c.k.clock().advance(at - c.k.now() + 1);
    eventually("the same reviewed call resumes", || replacement.count() == 2).await;
    assert!(replacement.work.lock().unwrap()[1].contains("Prepare the quote"));
    c.k.shutdown().await;
}

// Simulate a provider that can accept live corrections and has to wait for
// a writable pipe after the first successful check of the assembled prompt.
use chausar_kernel::Result;
use chausar_providers::{
    backend::{Backend, Found, Health, SignIn, SignInWay},
    manage::ProviderKind,
    runtime::{Capabilities, Ended, ModelInfo, Runtime, TurnEvent, TurnRequest},
    testkit::{MODEL, Scripted},
};
use tokio::sync::mpsc;

#[derive(Default)]
struct Delayed {
    ready: Notify,
    release: Notify,
}

#[async_trait::async_trait]
impl Runtime for Delayed {
    fn capabilities(&self) -> Capabilities {
        Capabilities { steer: true, ..Default::default() }
    }
    async fn models(&self) -> Result<Vec<ModelInfo>> {
        Scripted::echo().models().await
    }
    async fn turn(&self, req: TurnRequest, _: mpsc::Sender<TurnEvent>) -> Result<Ended> {
        if req.run_id.starts_with("test_") {
            return Ok(Ended { text: "ready".into(), ..Default::default() });
        }
        assert!(req.history.iter().any(|m| m.text.contains("Delivery separate")));
        assert!(req.steer.is_closed());
        let dispatch = req.prompt_dispatch_guard()?;
        dispatch(&mut || {})?;
        self.ready.notify_one();
        self.release.notified().await;
        dispatch(&mut || panic!("an edit slipped past the write guard"))?;
        unreachable!()
    }
}

#[async_trait::async_trait]
impl Backend for Delayed {
    async fn check(&self) -> Health {
        let mut health = Health::new(Found::Proven);
        health.models = self.models().await.unwrap();
        health.capabilities = Some(self.capabilities());
        health
    }
    async fn sign_in(&self, _: SignInWay) -> Result<SignIn> {
        Ok(SignIn::Done)
    }
}

#[tokio::test]
async fn an_edit_between_prompt_assembly_and_dispatch_stops_the_write() {
    let gate = Arc::new(Delayed::default());
    let providers = Providers::only(vec![("slow", "Slow desk", ProviderKind::Api, gate.clone())]);
    let k = testkit::kernel(vec![Box::new(providers), Box::new(Agents)]).await;
    let c = testkit::owner(&k);
    c.call("providers.connect", json!({"id":"slow"})).await.unwrap();
    let Review { c, earlier, id, mut attempt, .. } = review_on((k, c), None).await;
    let list = c.call("providers.list", json!({})).await.unwrap();
    let slow = list.as_array().unwrap().iter().find(|p| p["id"] == "slow").unwrap();
    attempt["choice"] = json!({"provider_id":"slow","model":MODEL});
    attempt["account_revision"] = slow["backup_revision"].clone();
    c.call("runs.finish_reply", attempt).await.unwrap();
    tokio::time::timeout(Duration::from_secs(10), gate.ready.notified()).await.unwrap();
    c.call("messages.edit", json!({"id":earlier,"text":"Withdraw the margin","rerun":false})).await.unwrap();
    gate.release.notify_one();
    assert_eq!(until(&c, &id, "failed").await["error"]["code"], "conflict");
    c.k.shutdown().await;
}
