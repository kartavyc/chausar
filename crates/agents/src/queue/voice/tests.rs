use super::*;
use chausar_kernel::{Clock, testkit};
use chausar_providers::{
    manage::Providers,
    runtime::{Capabilities, Ended, ModelInfo, Runtime, Steering, TurnEvent, TurnRequest},
    testkit::Scripted,
};
use serde_json::json;
use tokio::sync::mpsc;

// No workers, provider calls, microphones or files. A 200 ms WAV of silence.
fn sample() -> String {
    "UklGRiQZAABXQVZFZm10IBAAAAABAAEAgD4AAAB9AAACABAAZGF0YQAZAAAA".to_owned() + &"A".repeat(8532)
}

async fn fixture(brain: Arc<dyn Runtime>) -> (Kernel, String, String, Vec<ModelInfo>) {
    let k = testkit::open(
        testkit::temp_home(),
        Clock::manual(testkit::START),
        vec![Box::new(Providers::known(&[])), Box::new(crate::Agents)],
    );
    let c = testkit::owner(&k);
    let ws = c.workspace().unwrap();
    let hub = k.ext::<ProviderHub>().unwrap();
    let mut models = brain.models().await.unwrap();
    models[0].capabilities.audio = true;
    hub.add("fixture", "Fixture", brain);
    let (agent, chat) = c
        .write(|tx| {
            tx.execute(
                "INSERT INTO providers(id,name,kind,state,models,connected_at,created_at,updated_at)
            VALUES('fixture','Fixture','api','ready',?,1,1,1)",
                [serde_json::to_string(&models)?],
            )?;
            let agent = agent::create(
                tx,
                ws,
                agent::AgentCreate { name: "Mira".into(), ..Default::default() },
                false,
            )?;
            let chat = conversation::create(
                tx,
                ws,
                conversation::ConversationCreate { agent_ids: vec![agent.id.clone()], ..Default::default() },
            )?;
            Ok((agent.id, chat.id))
        })
        .unwrap();
    (k, agent, chat, models)
}

#[tokio::test]
async fn voice_belongs_to_one_unedited_message_and_one_authorized_model() {
    let (k, agent, chat, models) = fixture(Scripted::echo()).await;
    let c = testkit::owner(&k);
    let ws = c.workspace().unwrap();
    let hub = k.ext::<ProviderHub>().unwrap();
    let query = json!({"conversation_id":chat,"agent_id":agent});
    let to = c.call("voice.chat_target", query.clone()).await.unwrap();
    assert_eq!(to["model"], models[0].id);
    let request = json!({"conversation_id":chat,"text":"कल क्या है?","recipient":to,"audio":sample()});
    assert!(c.clone().with_remote_origin(true).call("voice.send_message", request.clone()).await.is_err());
    for level in ["suggest", "prepare", "within_limits", "autonomous"] {
        c.call("agents.update", json!({"id":agent,"autonomy":level})).await.unwrap();
        let assistant = testkit::agent(&k, &agent);
        assert!(assistant.call("voice.chat_target", query.clone()).await.is_err());
        assert!(assistant.call("voice.send_message", request.clone()).await.is_err());
    }
    let member =
        c.clone().with_actor(Actor::Person { device_id: "other".into(), role: chausar_kernel::Role::Member });
    assert!(member.call("voice.send_message", request.clone()).await.is_err());
    assert!(k.ext::<Recordings>().unwrap().0.lock().unwrap().is_empty());
    let sent = c.call("voice.send_message", request.clone()).await.unwrap();
    let id = sent["run_id"].as_str().unwrap();
    let mid = sent["message_id"].as_str().unwrap();
    let mut guard = None;
    c.write(|tx| {
        let msg = message::get(tx, mid)?;
        assert!(matches!(msg.parts.as_slice(), [Part::Text { text }] if text == "कल क्या है?"));
        assert!(crate::queue::spoken::key_after_edit(tx, mid, false)?.is_some());
        tx.advance::<run::RunMachine>(id, run::RunEvent::Start, None)?;
        tx.execute("UPDATE runs SET turn=1,turn_open=1 WHERE id=?", [id])?;
        let work = run::get(tx, id)?;
        let inputs = crate::context::undelivered(tx, id)?;
        let provider = hub.resolve_in(tx, ws, &work.choice)?;
        assert!(take(&c, tx, &work, &provider, &inputs, &mut guard)?.is_some());
        assert!(take(&c, tx, &work, &provider, &inputs, &mut guard)?.is_none());
        Ok(())
    })
    .unwrap();
    let guard = guard.unwrap();
    guard().unwrap();

    // A later message queues as text, with no WAV in the queue entry or the editable draft.
    let queued = c.call("voice.send_message", request.clone()).await.unwrap();
    assert_eq!(queued["delivery"], "queued");
    let queue = c.call("messages.queue", json!({"conversation_id":chat})).await.unwrap();
    assert!(!queue.to_string().contains("UklGR"));
    let store = k.ext::<Recordings>().unwrap();
    assert_eq!(store.0.lock().unwrap().len(), 1);
    c.call("messages.queue_edit", json!({"id":queued["message_id"],"text":"Edited"})).await.unwrap();
    assert!(store.0.lock().unwrap().is_empty());
    // Same client, same model, different signed-in account. Neither a pending
    // upload nor an old review from an open Voice window may follow it.
    c.write(|tx| {
        tx.emit(chausar_kernel::NewEvent {
            workspace_id: None,
            topic: "providers".into(),
            kind: "review_account_changed".into(),
            entity_id: "fixture".into(),
            data: json!({}),
        })?;
        Ok(())
    })
    .unwrap();
    let changed = c.call("voice.chat_target", query.clone()).await.unwrap();
    assert_eq!(changed["model"], to["model"]);
    assert_ne!(changed["client_id"], to["client_id"]);
    assert!(guard().is_err());
    let stale = c.call("voice.send_message", request).await.unwrap();
    assert_eq!(stale["delivery"], "queued");
    assert!(store.0.lock().unwrap().is_empty());
    let mut conflicting = models[0].clone();
    conflicting.is_default = false;
    conflicting.capabilities.audio = false;
    c.write(|tx| {
        tx.execute(
            "UPDATE providers SET models=? WHERE id='fixture'",
            [json!([models[0], conflicting]).to_string()],
        )?;
        Ok(())
    })
    .unwrap();
    assert!(c.call("voice.chat_target", query.clone()).await.unwrap().is_null());
    c.write(|tx| {
        tx.execute("UPDATE providers SET models='[]' WHERE id='fixture'", [])?;
        Ok(())
    })
    .unwrap();
    assert!(c.call("voice.chat_target", query).await.unwrap().is_null());
    assert!(guard().is_err());
}

// Observe only which turns received an attachment, never the audio.
struct Listener {
    brain: Arc<Scripted>,
    heard: Mutex<Vec<String>>,
}

#[async_trait::async_trait]
impl Runtime for Listener {
    fn capabilities(&self) -> Capabilities {
        self.brain.capabilities()
    }
    async fn models(&self) -> Result<Vec<ModelInfo>> {
        self.brain.models().await
    }
    async fn turn(&self, req: TurnRequest, events: mpsc::Sender<TurnEvent>) -> Result<Ended> {
        self.brain.turn(req, events).await
    }
    async fn turn_with_voice(
        &self,
        req: TurnRequest,
        events: mpsc::Sender<TurnEvent>,
        receipts: &mut Option<Steering>,
        _voice: VoiceAttachment,
    ) -> Result<Ended> {
        req.prompt_guard.as_ref().expect("voice must have a dispatch guard")()?;
        self.heard.lock().unwrap().push(req.run_id.clone());
        self.brain.turn_tracked(req, events, receipts).await
    }
}

#[tokio::test]
async fn voice_reaches_the_run_with_its_transcript_but_never_after_capability_loss() {
    let brain = Scripted::echo();
    brain.can(Capabilities { audio: true, ..brain.capabilities() });
    let listener = Arc::new(Listener { brain, heard: Mutex::default() });
    let (k, agent, chat, mut models) = fixture(listener.clone()).await;
    let c = testkit::owner(&k);
    let to = c.call("voice.chat_target", json!({"conversation_id":chat,"agent_id":agent})).await.unwrap();
    let mut expected = Vec::new();
    for text in ["Only words.", "कल क्या है?", "Capability removed."] {
        let sent = if text == "Only words." {
            c.call("messages.send", json!({"conversation_id":chat,"text":text})).await
        } else {
            c.call(
                "voice.send_message",
                json!({"conversation_id":chat,"text":text,"recipient":to,"audio":sample()}),
            )
            .await
        }
        .unwrap();
        let id = sent["run_id"].as_str().unwrap();
        if text == "कल क्या है?" {
            expected.push(id.to_owned());
        }
        let work = c
            .write(|tx| {
                if text == "Capability removed." {
                    models[0].capabilities.audio = false;
                    tx.execute(
                        "UPDATE providers SET models=? WHERE id='fixture'",
                        [serde_json::to_string(&models)?],
                    )?;
                }
                // Run the actual turn without lending a tool server or starting the scheduler.
                tx.execute("UPDATE runs SET tools='[]' WHERE id=?", [id])?;
                tx.advance::<run::RunMachine>(id, run::RunEvent::Start, None)?;
                run::get(tx, id)
            })
            .unwrap();
        let live = k.ext::<run::live::Live>().unwrap();
        run::turn::take(&k, &live, work, &k.stopping()).await.unwrap();
        let seen = listener.brain.last().unwrap();
        assert_eq!(seen.run_id, id);
        assert!(seen.text().contains(text));
        assert!(!format!("{seen:?}").contains("UklGR"));
        assert_eq!(*listener.heard.lock().unwrap(), expected);
    }
}
