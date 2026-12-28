//! A private side turn can outlive an edit or removal of its source.
mod common;

use chausar_agents::{
    message::{self, NewMessage},
    types::{Part, Sender},
};
use chausar_kernel::{Code, Result, testkit::eventually};
use chausar_providers::{
    ProviderHub,
    runtime::{Capabilities, Ended, Input, ModelInfo, PlanStep, Runtime, TurnEvent, TurnRequest},
    testkit::{Scripted, answer},
};
use common::{Desk, id, text};
use serde_json::json;
use std::{sync::Arc, time::Duration};
use tokio::sync::{Notify, mpsc};

const SOURCE: &str = "The sample is a blue lantern.";
const REVISED: &str = "The sample is a copper lantern.";
const HOLD: &str = "Review the sample.";
const DRAFT: &str = "Checking the sample.";
const LATE: &str = "Late blue lantern reply.";
const BOUND: &str = "side-before-change";
const LATE_STARTED: &str = "side-late-started";
const LATE_ENDED: &str = "side-late-ended";

struct Delayed {
    brain: Arc<Scripted>,
    entered: Notify,
    release: Notify,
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
        let held = req.input.iter().any(|part| matches!(part, Input::Text { text } if text.contains(HOLD)));
        if !held {
            return self.brain.turn(req, events).await;
        }
        assert!(req.input.iter().any(|part| matches!(part, Input::Text { text } if text.contains(SOURCE))));
        events.send(TurnEvent::Started { session: Some(BOUND.into()), model: None }).await.unwrap();
        events.send(TurnEvent::TextDelta { item: "draft".into(), text: DRAFT.into() }).await.unwrap();
        self.entered.notify_one();
        // Simulate an adapter draining output after cancellation.
        self.release.notified().await;
        let steps = vec![PlanStep { text: LATE.into(), state: "active".into() }];
        for event in [
            TurnEvent::Plan { steps },
            TurnEvent::TextDelta { item: "draft".into(), text: LATE.into() },
            TurnEvent::Started { session: Some(LATE_STARTED.into()), model: None },
            TurnEvent::Text { item: "final".into(), text: LATE.into(), last: true },
        ] {
            events.send(event).await.unwrap();
        }
        Ok(Ended { text: LATE.into(), session: Some(LATE_ENDED.into()), ..Default::default() })
    }

    async fn forget(&self, session: &str) -> Result<bool> {
        self.brain.forget(session).await
    }
}

async fn fixture() -> (Desk, Arc<Delayed>, String, String, String, String) {
    let brain = Scripted::replying(|_| vec![answer("Current sample reviewed.")]);
    let runtime = Arc::new(Delayed { brain: brain.clone(), entered: Notify::new(), release: Notify::new() });
    let hub = ProviderHub::empty();
    hub.add("delayed", "Delayed fixture", runtime.clone());
    let d = Desk::on(hub, brain).await;
    let parent = d.ok("conversations.create", json!({})).await;
    let chat = id(&parent);
    let owner = d.owner();
    let source = owner
        .write(|tx| {
            message::insert(
                tx,
                NewMessage::new(owner.workspace()?, &chat, &Sender::Owner, vec![Part::text(SOURCE)]),
            )
        })
        .unwrap();
    let anchor = d.ok("messages.get", json!({"id":source})).await;
    let side = id(&d
        .ok(
            "conversations.open_message_side",
            json!({
                "id":chat, "message_id":source, "expected_updated_at":anchor["updated_at"],
                "agent_id":parent["agent_ids"][0], "title":"Sample review",
            }),
        )
        .await);
    let run = text(&d.say(&side, HOLD).await, "run_id");
    tokio::time::timeout(Duration::from_secs(10), runtime.entered.notified()).await.unwrap();
    eventually("the old session and draft to be saved", || {
        sessions(&d, &side) == [BOUND]
            && d.k
                .db()
                .read(|db| {
                    Ok(db
                        .prepare_cached(
                            "SELECT 1 FROM messages m JOIN message_parts p ON p.message_id=m.id
             WHERE m.run_id=? AND m.state='writing' AND p.body->>'$.text'=?",
                        )?
                        .exists([run.as_str(), DRAFT])?)
                })
                .unwrap()
    })
    .await;
    (d, runtime, chat, source, side, run)
}

fn sessions(d: &Desk, chat: &str) -> Vec<String> {
    d.k.db()
        .read(|db| {
            let mut q = db.prepare_cached(
                "SELECT session FROM agent_sessions WHERE conversation_id=?1 AND session IS NOT NULL
             UNION SELECT session FROM agent_session_history WHERE conversation_id=?1 ORDER BY session",
            )?;
            Ok(q.query_map([chat], |r| r.get(0))?.collect::<rusqlite::Result<Vec<_>>>()?)
        })
        .unwrap()
}

async fn wait_for_cleanup(d: &Desk) {
    eventually("the old and late sessions to be released", || {
        d.clock.advance(1_000);
        let forgotten = d.brain.forgotten();
        [BOUND, LATE_STARTED, LATE_ENDED].iter().all(|id| forgotten.iter().any(|s| s.as_str() == *id))
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn editing_a_side_source_stops_its_reply_and_fresh_work_reads_the_revision() {
    let (d, runtime, chat, source, side, old) = fixture().await;
    d.ok("messages.edit", json!({"id":source,"text":REVISED})).await;
    assert_eq!(d.run(&old).await["state"], "stopped");
    assert!(sessions(&d, &side).is_empty());
    assert_eq!(id(&d.ok("conversations.message_sides", json!({"id":chat})).await[0]), side);

    let next = text(&d.say(&side, "Review the revised sample.").await, "run_id");
    d.until(&next, "done").await;
    let seen = d.brain.last().unwrap();
    assert_eq!(seen.run_id, next);
    assert!(seen.session.is_none());
    assert!(seen.text().contains(REVISED) && !seen.text().contains(SOURCE));
    assert!(seen.history.iter().all(|part| !part.text.contains(SOURCE)));
    let current = sessions(&d, &side);
    assert_eq!(current.len(), 1);

    let mut signals = d.k.signals();
    runtime.release.notify_one();
    wait_for_cleanup(&d).await;
    let stopped = d.run(&old).await;
    assert!(stopped["result"].is_null());
    assert_eq!(stopped["plan"], json!([]));
    assert!(d.said(&side).await.iter().all(|line| !line.contains(LATE)));
    assert_eq!(sessions(&d, &side), current);
    while let Ok(signal) = signals.try_recv() {
        assert!(!signal.data.to_string().contains(LATE));
    }
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn erasing_a_side_source_removes_the_branch_even_when_its_provider_finishes_late() {
    let (d, runtime, chat, source, side, run) = fixture().await;
    d.ok("messages.remove", json!({"id":source})).await;
    runtime.release.notify_one();
    wait_for_cleanup(&d).await;
    assert_eq!(d.ok("conversations.message_sides", json!({"id":chat})).await, json!([]));
    for (op, id) in [("conversations.get", side.as_str()), ("runs.get", run.as_str())] {
        assert_eq!(d.call(op, json!({"id":id})).await.unwrap_err().code, Code::NotFound);
    }
    assert!(sessions(&d, &side).is_empty());
    assert_eq!(d.ok("messages.search", json!({"query":LATE})).await, json!([]));
    d.k.shutdown().await;
}
