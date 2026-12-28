//! Provider events and session IDs can arrive after the source message changed.
mod common;

use chausar_kernel::{Result, testkit::eventually};
use chausar_providers::{
    ProviderHub,
    runtime::{Capabilities, Ended, Input, ModelInfo, Runtime, TurnEvent, TurnRequest},
    testkit::{Scripted, answer},
};
use common::*;
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{Notify, mpsc};

const SOURCE: &str = "Fictional blue lantern";
const HOLD: &str = "Hold this fixture turn";
const PREFIX: &str = "Checking the transcript.";
const STARTED: &str = "stale-session-started";
const ENDED: &str = "stale-session-ended";

struct Delayed {
    brain: Arc<Scripted>,
    entered: Notify,
    release: Notify,
    quoted: bool,
    streaming: bool,
}

#[async_trait::async_trait]
impl Runtime for Delayed {
    fn capabilities(&self) -> Capabilities {
        self.brain.capabilities()
    }

    async fn models(&self) -> Result<Vec<ModelInfo>> {
        self.brain.models().await
    }

    async fn turn(&self, req: TurnRequest, events: mpsc::Sender<TurnEvent>) -> Result<Ended> {
        let input = req.input.iter().find_map(|part| match part {
            Input::Text { text } if text.contains(HOLD) => Some(text),
            _ => None,
        });
        let Some(input) = input else { return self.brain.turn(req, events).await };
        assert_eq!(req.session.is_some(), self.quoted && self.streaming, "unexpected session binding");
        if self.quoted {
            assert!(input.contains(&format!("<outside source=\"quoted passage\">\n{SOURCE}\n</outside>")));
        } else {
            assert!(req.history.iter().any(|past| past.text.contains(SOURCE)));
        }
        if self.streaming {
            events.send(TurnEvent::TextDelta { item: "draft".into(), text: PREFIX.into() }).await.unwrap();
        }
        self.entered.notify_one();
        // The adapter has received the old words and can still send after cancellation.
        self.release.notified().await;
        if self.streaming {
            events.send(TurnEvent::TextDelta { item: "draft".into(), text: SOURCE.into() }).await.unwrap();
            events
                .send(TurnEvent::Started { session: Some(STARTED.into()), model: req.model })
                .await
                .unwrap();
            events
                .send(TurnEvent::Text { item: "final".into(), text: SOURCE.into(), last: true })
                .await
                .unwrap();
        }
        let text = if self.quoted { SOURCE } else { "Answered the new request." };
        Ok(Ended { text: text.into(), session: Some(ENDED.into()), ..Ended::default() })
    }

    async fn forget(&self, session: &str) -> Result<bool> {
        self.brain.forget(session).await
    }
}

async fn fixture(quoted: bool, streaming: bool) -> (Desk, Arc<Delayed>) {
    let brain = Scripted::replying(|_| vec![answer("Acknowledged.")]);
    let runtime = Arc::new(Delayed {
        brain: brain.clone(),
        entered: Notify::new(),
        release: Notify::new(),
        quoted,
        streaming,
    });
    let hub = ProviderHub::empty();
    hub.add("delayed", "Delayed fixture", runtime.clone());
    (Desk::on(hub, brain).await, runtime)
}

async fn post(d: &Desk, chat: &str, body: &str) -> Value {
    let sent = d.say(chat, body).await;
    d.until(&text(&sent, "run_id"), "done").await;
    d.ok("messages.get", json!({"id":sent["message_id"]})).await
}

async fn cleanup(d: &Desk, sessions: &[&str]) {
    eventually("all late provider copies to be cleaned up", || {
        d.clock.advance(1_000);
        sessions.iter().all(|wanted| d.brain.forgotten().iter().any(|id| id.as_str() == *wanted))
    })
    .await;
}

fn no_session(d: &Desk, chat: &str) {
    d.k.db()
        .read(|db| {
            let kept: bool = db.query_row(
                "SELECT EXISTS(SELECT 1 FROM agent_sessions WHERE conversation_id=?1
                 UNION ALL SELECT 1 FROM agent_session_history WHERE conversation_id=?1)",
                [chat],
                |r| r.get(0),
            )?;
            assert!(!kept);
            Ok(())
        })
        .unwrap();
}

async fn change_quoted_source(delete: bool, streaming: bool) {
    let (d, runtime) = fixture(true, streaming).await;
    let a = d.agent("Asha").await;
    let b = d.agent("Ravi").await;
    let chat = id(&d.ok("conversations.create", json!({"agent_ids":[a,b]})).await);
    let source = post(&d, &chat, &format!("@Asha {SOURCE}")).await;
    let other = post(&d, &chat, "@Asha Another fictional passage").await;
    let quoted = |m: &Value, words: &str, comment: &str| {
        let start = text(&m["parts"][0], "text").find(words).unwrap();
        json!({"message_id":m["id"],"revision":m["updated_at"],"part":0,"start":start,
               "end":start + words.len(),"comment":comment})
    };
    // Cover both the original agent’s existing session and a new reader of the same quotes.
    let reader = if streaming { "Asha" } else { "Ravi" };
    let sent = d.ok("messages.send", json!({
        "conversation_id":chat,"text":format!("@{reader} {HOLD}"),"request_id":uuid::Uuid::new_v4().to_string(),
        "quotes":[quoted(&other,"Another fictional passage","Keep this passage."), quoted(&source,SOURCE,"Keep this comment.")],
    })).await;
    let run = text(&sent, "run_id");
    tokio::time::timeout(Duration::from_secs(10), runtime.entered.notified()).await.unwrap();
    d.k.db()
        .read(|db| {
            let root: String =
                db.query_row("SELECT channel_request_id FROM runs WHERE id=?", [&run], |r| r.get(0))?;
            assert_eq!(root, text(&sent, "message_id"));
            assert_ne!(root, id(&source));
            Ok(())
        })
        .unwrap();
    if streaming {
        eventually("the agent's partial reply to exist", || {
            d.k.db().read(|db| Ok(db.prepare_cached(
                "SELECT 1 FROM message_parts p JOIN messages m ON m.id=p.message_id WHERE m.run_id=? AND p.body->>'$.text'=?",
            )?.exists([run.as_str(), PREFIX])?)).unwrap()
        }).await;
    }
    if delete {
        d.ok("messages.remove", json!({"id":source["id"]})).await;
    } else {
        d.ok("messages.edit", json!({"id":source["id"],"text":"@Asha Revised example"})).await;
    }
    let mut signals = d.k.signals();
    assert_eq!(d.run(&run).await["state"], "stopped");
    runtime.release.notify_one();
    if streaming {
        cleanup(&d, &[STARTED, ENDED]).await;
    } else {
        cleanup(&d, &[ENDED]).await;
    }
    no_session(&d, &chat);
    assert!(d.run(&run).await["result"].is_null());
    assert!(d.said(&chat).await.iter().all(|line| !line.contains(SOURCE)));
    while let Ok(signal) = signals.try_recv() {
        assert!(!signal.data.to_string().contains(SOURCE));
    }

    post(&d, &chat, "@Asha Check the remaining material").await;
    let next = d.brain.last().unwrap();
    assert!(next.session.is_none());
    assert!(next.history.iter().any(|past| past.text.contains("Keep this comment.")));
    assert!(next.history.iter().all(|past| !past.text.contains(SOURCE)));
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn deleting_one_quoted_source_stops_the_other_root_and_discards_late_streams_and_sessions() {
    change_quoted_source(true, true).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn editing_a_quoted_source_stops_the_other_root_and_discards_a_late_final_answer() {
    change_quoted_source(false, false).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_ordinary_edit_also_fences_a_fresh_provider_session() {
    let (d, runtime) = fixture(false, false).await;
    let chat = d.chat().await;
    let source = post(&d, &chat, SOURCE).await;
    // Start the held turn with no saved binding to distinguish it from the existing lost-session check.
    d.k.db()
        .write(|tx| {
            tx.execute("DELETE FROM agent_sessions WHERE conversation_id=?", [&chat])?;
            Ok(())
        })
        .unwrap();
    let run = text(&d.say(&chat, HOLD).await, "run_id");
    tokio::time::timeout(Duration::from_secs(10), runtime.entered.notified()).await.unwrap();
    d.ok("messages.edit", json!({"id":source["id"],"text":"Revised example"})).await;
    runtime.release.notify_one();
    d.until(&run, "done").await;
    cleanup(&d, &[ENDED]).await;
    no_session(&d, &chat);
    d.k.shutdown().await;
}
