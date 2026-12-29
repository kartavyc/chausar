//! Real message storage, files, policy and scheduling. Only the model is scripted.
use chausar_kernel::{
    Actor, Clock, Code, Ctx, Result, Role,
    rusqlite::params,
    testkit::{self, START, eventually},
};
use chausar_providers::{
    ProviderHub,
    runtime::{Capabilities, Ended, Input, ModelInfo, Runtime, TurnEvent, TurnRequest},
    testkit::{PROVIDER, Scripted, Step, answer},
};
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{Notify, mpsc};

const EXCLUDE: &str = "messages.exclude_image";

async fn desk(brain: &Arc<Scripted>) -> Ctx {
    let mut modules = chausar_engine::modules();
    modules.retain(|m| m.name() != "providers");
    modules.push(Box::new(chausar_providers::testkit::module(brain.clone())));
    let k = testkit::open(testkit::temp_home(), Clock::manual(START), modules);
    k.start().await.unwrap();
    testkit::owner(&k)
}

async fn file(c: &Ctx, name: &str) -> Value {
    c.call("files.write", json!({"path":name,"text":name})).await.unwrap()["id"].clone()
}

async fn sent(c: &Ctx, chat: &Value, files: Value) -> Value {
    let s = c
        .call("messages.send", json!({"conversation_id":chat["id"],"files":files,"text":"Compare swatches"}))
        .await
        .unwrap();
    c.call("messages.get", json!({"id":s["message_id"]})).await.unwrap()
}

// A current owner attachment has a profile reference immediately before its pixels.
// Exclusion must remove both, including when the turn is rebuilt from history.
fn assert_reference(text: &str, id: &Value) {
    let reference = json!({"file_id":id,"version":1});
    assert!(text.contains(&reference.to_string()), "{text}");
}

fn request(m: &Value, part: usize) -> Value {
    json!({"message_id":m["id"],"conversation_id":m["conversation_id"],"part":part,
        "file_id":m["parts"][part]["file_id"],"expected_updated_at":m["updated_at"]})
}

async fn idle(c: &Ctx, chat: &Value) {
    eventually("all turns finished", || {
        c.read(|db| {
            Ok(db.query_row(
                "SELECT NOT EXISTS(SELECT 1 FROM runs WHERE conversation_id=? AND state<>'done')",
                [chat["id"].as_str().unwrap()],
                |r| r.get(0),
            )?)
        })
        .unwrap()
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn exclusion_survives_history_quotes_tools_rerun_branch_and_side_question() {
    let brain = Scripted::replying(|_| vec![answer("Checked.")]);
    let c = desk(&brain).await;
    let chat = c.call("conversations.create", json!({})).await.unwrap();
    let a = file(&c, "plumsecret.png").await;
    let b = file(&c, "mint.png").await;
    let d = file(&c, "labels.txt").await;
    let m = sent(&c, &chat, json!([a, b, d])).await;
    idle(&c, &chat).await;
    let first = brain.last().unwrap();
    let [
        _,
        Input::Text { text: plum },
        Input::Image { .. },
        Input::Text { text: mint },
        Input::Image { .. },
        Input::Text { .. },
    ] = first.input.as_slice()
    else {
        panic!("unexpected attachment order: {:?}", first.input);
    };
    assert_reference(plum, &a);
    assert_reference(mint, &b);
    assert!(first.text().contains("plumsecret.png"));
    c.write(|tx| {
        tx.execute(
            "UPDATE conversations SET summary='stale summary',summary_upto=? WHERE id=?",
            params![m["seq"].as_i64(), chat["id"].as_str()],
        )?;
        Ok(())
    })
    .unwrap();
    let req = request(&m, 1);
    let (x, y) = tokio::join!(c.call(EXCLUDE, req.clone()), c.call(EXCLUDE, req));
    let updated = x.unwrap();
    assert_eq!(updated, y.unwrap());
    assert!(updated["updated_at"].as_i64() > m["updated_at"].as_i64());
    let mut expected = m["parts"].clone();
    expected[1]["excluded_at"] = json!(START);
    assert_eq!(updated["parts"], expected);
    assert_eq!(c.call("messages.get", json!({"id":m["id"]})).await.unwrap(), updated);
    assert!(c.call("files.read", json!({"id":a,"version":1})).await.is_ok());
    c.read(|db| {
        let n: i64 = db.query_row(
            "SELECT count(*) FROM events WHERE entity_id=? AND json_extract(data,'$.image_excluded')=1",
            [m["id"].as_str().unwrap()],
            |r| r.get(0),
        )?;
        assert_eq!(n, 1);
        Ok(())
    })
    .unwrap();
    let agent = testkit::agent(&c.k, chat["agent_ids"][0].as_str().unwrap());
    for (op, input) in [
        ("messages.get", json!({"id":m["id"]})),
        ("messages.list", json!({"conversation_id":chat["id"]})),
        ("messages.search", json!({"query":"plumsecret"})),
        ("messages.react", json!({"id":m["id"],"emoji":"👍"})),
        ("messages.pin", json!({"id":m["id"],"pinned":true})),
    ] {
        let result = agent.call(op, input).await.unwrap().to_string();
        assert!(!result.contains("plumsecret") && !result.contains(a.as_str().unwrap()), "{op}: {result}");
    }
    c.call("messages.send", json!({"conversation_id":chat["id"],"text":"Which one?","reply_to":m["id"]}))
        .await
        .unwrap();
    idle(&c, &chat).await;
    let next = brain.last().unwrap();
    assert!(next.session.is_none());
    assert!(next.history.iter().any(|h| h.text.contains("mint.png")));
    assert!(next.text().contains("mint.png"));
    assert!(!format!("{next:?}").contains("stale summary"));
    c.call("messages.edit", json!({"id":m["id"],"text":"Please compare again","rerun":true})).await.unwrap();
    idle(&c, &chat).await;
    let rerun = brain.last().unwrap();
    // The remaining picture is visible, but an edited message can no longer
    // authorize that picture for a profile change.
    let [_, Input::Image { path, .. }, Input::Text { text }] = rerun.input.as_slice() else {
        panic!("{rerun:?}")
    };
    assert!(!rerun.text().contains("changes.portrait"));
    assert!(!rerun.text().contains(b.as_str().unwrap()));
    assert_eq!(std::fs::read_to_string(path).unwrap(), "mint.png");
    assert!(text.contains("labels.txt") && text.contains(d.as_str().unwrap()));
    let branch = c.call("conversations.branch", json!({"id":chat["id"]})).await.unwrap();
    let copies = c.call("messages.list", json!({"conversation_id":branch["id"]})).await.unwrap();
    assert!(copies.as_array().unwrap().iter().any(|x| x["parts"][1]["excluded_at"] == START));
    brain.can(Capabilities::default());
    c.call(
        "conversations.side_question",
        json!({"conversation_id":chat["id"],"agent_id":chat["agent_ids"][0],
        "question":"Which colors?","expected_choice":{}}),
    )
    .await
    .unwrap();
    let side = brain.last().unwrap();
    assert!(side.text().contains("Please compare again"));
    assert!(matches!(side.input.as_slice(), [Input::Text { .. }]));
    for turn in &brain.seen()[1..] {
        assert!(!format!("{turn:?}").contains("plumsecret"), "{turn:?}");
        assert!(!format!("{turn:?}").contains(a.as_str().unwrap()), "{turn:?}");
    }
    c.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn only_the_current_author_can_change_a_matching_image_in_a_shared_chat() {
    let brain = Scripted::replying(|_| vec![answer("Checked.")]);
    let owner = desk(&brain).await;
    let shared = owner.call("workspaces.create", json!({"name":"Fabric","kind":"business"})).await.unwrap();
    let ws = shared["id"].as_str().unwrap();
    let c = owner.k.ctx(Actor::Owner, Some(ws));
    c.write(|tx| {
        for (name, role) in [("Mina", "member"), ("Kavi", "member"), ("Reader", "viewer")] {
            tx.execute(
                "INSERT INTO devices(id,name,role,token_hash,created_at,workspaces) VALUES(?1,?1,?2,?1,0,?3)",
                params![name, role, json!([ws]).to_string()],
            )?;
        }
        Ok(())
    })
    .unwrap();
    let person = |name: &str, role| c.clone().with_actor(Actor::Person { device_id: name.into(), role });
    let mina = person("Mina", Role::Member);
    let chat = c.call("conversations.create", json!({"kind":"group"})).await.unwrap();
    let a = file(&c, "lilac.png").await;
    let b = file(&c, "sample.txt").await;
    let m = sent(&mina, &chat, json!([a, a, b])).await;
    idle(&c, &chat).await;
    let input = request(&m, 2);
    for who in [&owner, &c, &person("Kavi", Role::Member), &person("Reader", Role::Viewer)] {
        assert!(who.call(EXCLUDE, input.clone()).await.is_err());
    }
    let id = chat["agent_ids"][0].as_str().unwrap();
    let agent = c.clone().with_actor(Actor::Agent { agent_id: id.into(), run_id: "run_test".into() });
    let flow = c.clone().with_actor(Actor::Workflow {
        workflow_id: "workflow_test".into(),
        run_id: "run_test".into(),
        step: None,
        reach: None,
    });
    for level in ["suggest", "prepare", "within_limits", "autonomous"] {
        c.call("agents.update", json!({"id":id,"autonomy":level})).await.unwrap();
        for who in [&agent, &flow] {
            assert!(who.call(EXCLUDE, input.clone()).await.is_err(), "{level}");
        }
    }
    for (field, value) in [
        ("part", json!(0)),
        ("part", json!(15)),
        ("file_id", b),
        ("conversation_id", json!("other")),
        ("expected_updated_at", json!(0)),
        ("sender", json!("Mina")),
    ] {
        let mut bad = input.clone();
        bad[field] = value;
        assert!(mina.call(EXCLUDE, bad).await.is_err(), "{field}");
    }
    assert!(mina.call(EXCLUDE, request(&m, 3)).await.is_err());
    let now = mina.call(EXCLUDE, input.clone()).await.unwrap();
    assert!(now["parts"][1]["excluded_at"].is_null());
    assert!(now["parts"][2]["excluded_at"].is_number());
    assert_eq!(c.call("messages.get", json!({"id":m["id"]})).await.unwrap(), now);
    assert!(mina.call(EXCLUDE, request(&m, 1)).await.is_err());
    c.write(|tx| {
        tx.execute("UPDATE devices SET role='viewer' WHERE id='Mina'", [])?;
        Ok(())
    })
    .unwrap();
    assert!(mina.call(EXCLUDE, input).await.is_err());
    assert!(mina.call(EXCLUDE, request(&now, 1)).await.is_err());
    c.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_turn_in_progress_cannot_restore_its_session_and_a_new_attachment_is_independent() {
    let brain = Scripted::new([Step::AwaitSteer, answer("Finished.")]);
    brain.then([answer("Next.")]).then([answer("New copy.")]);
    let c = desk(&brain).await;
    let chat = c.call("conversations.create", json!({})).await.unwrap();
    let a = file(&c, "ochre.png").await;
    let original = sent(&c, &chat, json!([a])).await;
    eventually("the initial request reached the model", || brain.last().is_some()).await;
    c.call(EXCLUDE, request(&original, 1)).await.unwrap();
    let joined = c
        .call("messages.send", json!({"conversation_id":chat["id"],"text":"Finish now","mode":"steer"}))
        .await
        .unwrap();
    assert_eq!(joined["delivery"], "steered");
    idle(&c, &chat).await;
    c.call("messages.send", json!({"conversation_id":chat["id"],"text":"Continue"})).await.unwrap();
    idle(&c, &chat).await;
    let next = brain.last().unwrap();
    assert!(next.session.is_none());
    assert!(!format!("{next:?}").contains("ochre.png"));
    assert!(!format!("{next:?}").contains(a.as_str().unwrap()));
    let again = sent(&c, &chat, json!([a])).await;
    idle(&c, &chat).await;
    assert!(again["parts"][1]["excluded_at"].is_null());
    let attached = brain.last().unwrap();
    let [_, Input::Text { text }, Input::Image { .. }] = attached.input.as_slice() else {
        panic!("unexpected reattachment: {:?}", attached.input);
    };
    assert_reference(text, &a);
    c.k.shutdown().await;
}

const STALE_SUMMARY: &str = "Compare peach.png with indigo.png.";

struct HeldSummary {
    brain: Arc<Scripted>,
    ready: Notify,
    release: Notify,
}

#[async_trait::async_trait]
impl Runtime for HeldSummary {
    fn capabilities(&self) -> Capabilities {
        self.brain.capabilities()
    }

    async fn models(&self) -> Result<Vec<ModelInfo>> {
        self.brain.models().await
    }

    async fn turn(&self, req: TurnRequest, events: mpsc::Sender<TurnEvent>) -> Result<Ended> {
        let result = self.brain.turn(req, events).await?;
        if result.text == STALE_SUMMARY {
            self.ready.notify_one();
            self.release.notified().await;
        }
        Ok(result)
    }

    async fn forget(&self, session: &str) -> Result<bool> {
        self.brain.forget(session).await
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_late_summary_is_discarded_and_the_next_one_omits_only_the_chosen_image() {
    let fresh_summary = "Use indigo.png as the reference.";
    let newest = "Keep this latest request verbatim.";
    let brain = Scripted::new([answer("Checked.")]);
    brain
        .then([answer("Noted.")])
        .then([answer(STALE_SUMMARY)])
        .then([answer(fresh_summary)])
        .then([answer("Continued.")]);
    let c = desk(&brain).await;
    let runtime =
        Arc::new(HeldSummary { brain: brain.clone(), ready: Notify::new(), release: Notify::new() });
    c.k.ext::<ProviderHub>().unwrap().add(PROVIDER, "Scripted", runtime.clone());
    let chat = c.call("conversations.create", json!({})).await.unwrap();
    let by_id = json!({"id":chat["id"]});
    let a = file(&c, "peach.png").await;
    let b = file(&c, "indigo.png").await;
    let original = sent(&c, &chat, json!([a, b])).await;
    idle(&c, &chat).await;
    // The latest request and its reply stay verbatim, so the swatches are in the prefix to fold.
    c.call("messages.send", json!({"conversation_id":chat["id"],"text":newest})).await.unwrap();
    idle(&c, &chat).await;

    let compact = c.call("conversations.compact_now", by_id.clone());
    tokio::pin!(compact);
    tokio::select! {
        result = &mut compact => panic!("compaction finished before the scripted response was held: {result:?}"),
        ready = tokio::time::timeout(Duration::from_secs(30), runtime.ready.notified()) => {
            ready.expect("the scripted summary reached the response gate");
        }
    }
    let prompt = brain.last().unwrap().text();
    assert!(prompt.contains("peach.png") && prompt.contains("indigo.png"), "{prompt}");
    c.call(EXCLUDE, request(&original, 1)).await.unwrap();
    runtime.release.notify_one();
    assert_eq!(compact.await.unwrap_err().code, Code::Conflict);
    let view = c.call("conversations.context", by_id.clone()).await.unwrap();
    assert!(view["summary"].is_null());
    assert_eq!(view["messages_summarised"], 0);

    c.call("conversations.compact_now", by_id.clone()).await.unwrap();
    let prompt = brain.last().unwrap().text();
    assert!(prompt.contains("indigo.png"));
    assert!(!prompt.contains("peach.png"));
    assert!(!prompt.contains(newest));
    let view = c.call("conversations.context", by_id).await.unwrap();
    assert_eq!(view["summary"], fresh_summary);
    assert_eq!(view["messages_summarised"], 2);

    c.call("messages.send", json!({"conversation_id":chat["id"],"text":"Continue with the reference."}))
        .await
        .unwrap();
    idle(&c, &chat).await;
    let next = brain.last().unwrap();
    assert!(next.session.is_none());
    assert!(next.history.iter().any(|past| past.text.contains(fresh_summary)));
    assert!(next.history.iter().any(|past| past.text.contains(newest)));
    assert!(!format!("{next:?}").contains("peach.png"));
    c.k.shutdown().await;
}
