//! Only fictional sign-ins in private temporary homes. The program records
//! which login got the turn and rejects a foreign resume ID.
use super::*;
use chausar_kernel::{Actor, Autonomy, Code, MINUTE, Reach};

async fn setup() -> (Ctx, String, String) {
    let (c, other) = start().await;
    for id in [MAIN, &other] {
        fs::write(folder(c.k.home(), id).join("mode"), "answer").unwrap();
    }
    let lead = c.call("agents.lead", json!({})).await.unwrap();
    (c, other, lead["id"].as_str().unwrap().to_owned())
}

async fn read(c: &Ctx, id: &str) -> Value {
    c.call("agents.ai_pool", json!({"id":id})).await.unwrap()
}

fn allow(id: &str, review: &Value) -> Value {
    json!({"id":id,"revision":review["revision"],"reviewed":[review["logins"][0]["revision"],review["logins"][1]["revision"]]})
}

async fn enable(c: &Ctx, id: &str) {
    let review = read(c, id).await;
    assert_eq!(review["available"], true, "{review}");
    assert_eq!(review["logins"].as_array().unwrap().len(), 2, "{review}");
    let saved = c.call("agents.set_ai_pool", allow(id, &review)).await.unwrap();
    assert_eq!(saved["enabled"], true);
}

async fn chat(c: &Ctx, id: &str) -> String {
    c.call("conversations.create", json!({"agent_ids":[id]})).await.unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

async fn send(c: &Ctx, chat: &str) -> run::Run {
    let sent = c.call("messages.send", json!({"conversation_id":chat,"text":"Which venue?"})).await.unwrap();
    let id = sent["run_id"].as_str().unwrap();
    let read = || c.read(|db| run::get(db, id)).unwrap();
    testkit::eventually("fixture reply", || !read().state.is_open()).await;
    read()
}

fn calls(c: &Ctx, id: &str, method: &str) -> usize {
    fs::read_to_string(folder(c.k.home(), id).join("calls")).unwrap().matches(method).count()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn selected_once_and_accounted_for_even_after_restart() {
    let (c, other, id) = setup().await;
    let original = chat(&c, &id).await;
    assert_eq!(send(&c, &original).await.result, Some("Reply for codex".into()));
    enable(&c, &id).await;
    assert_eq!(send(&c, &original).await.result, Some("Reply for codex".into()));
    let fresh = chat(&c, &id).await;
    let run = send(&c, &fresh).await;
    assert_eq!(run.result, Some(format!("Reply for {other}")), "{run:?}");
    assert!(run.tried.is_empty());
    assert_eq!(run.choice.provider_id.as_ref(), Some(&other));
    assert_eq!(run.choice.model.as_deref(), Some("model-a"));
    let record: (String, String, i64, Option<i64>) = c
        .read(|db| {
            Ok(db.query_row(
                "SELECT provider_id,model,tokens_in,cost_micros FROM usage_records WHERE run_id=?",
                [&run.id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )?)
        })
        .unwrap();
    assert_eq!(record, (other.clone(), "model-a".into(), 10, None));
    let transcript = c.call("messages.list", json!({"conversation_id":fresh})).await.unwrap();
    assert_eq!(transcript[0]["run_id"], run.id);
    assert_eq!(transcript[0]["provenance"], json!({"provider":other, "model":"model-a"}));
    let home = c.k.home().clone();
    c.k.shutdown().await;
    let c = open(home).await;
    assert_eq!(read(&c, &id).await["enabled"], true);
    c.k.clock().advance(MINUTE);
    let next = send(&c, &fresh).await;
    assert_eq!(next.result, Some(format!("Reply for {other}")), "{next:?}");
    assert_eq!(calls(&c, &other, "thread/resume"), 1);
    assert_eq!(account(&c, MAIN).await["default"], true);
    c.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stale_stops_but_explicit_choices_and_wait_for_ai_stay_manual() {
    let (c, other, id) = setup().await;
    enable(&c, &id).await;
    c.k.clock().advance(MINUTE);
    let run = send(&c, &chat(&c, &id).await).await;
    assert_eq!(run.state, RunState::Failed, "{run:?}");
    assert_eq!(run.turn, 0);
    assert!(run.error.unwrap().recovery.is_some());
    for login in [MAIN, &other] {
        assert_eq!(calls(&c, login, "turn/start"), 1);
    }
    let picked = chat(&c, &id).await;
    c.call("conversations.choose_ai", json!({"id":picked,"choice":{"provider_id":MAIN}})).await.unwrap();
    assert_eq!(send(&c, &picked).await.result, Some("Reply for codex".into()));
    c.call("agents.update", json!({"id":id,"wait_for_ai":true})).await.unwrap();
    assert_eq!(send(&c, &chat(&c, &id).await).await.result, Some("Reply for codex".into()));
    c.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn grant_is_host_only_and_a_new_grant_cannot_revive_an_old_review() {
    let (c, other, id) = setup().await;
    let review = read(&c, &id).await;
    let input = allow(&id, &review);
    for autonomy in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        c.call("agents.update", json!({"id":id,"autonomy":autonomy})).await.unwrap();
        let workflow = c.clone().with_actor(Actor::Workflow {
            workflow_id: "w".into(),
            run_id: "r".into(),
            step: None,
            reach: Some(Reach { agents: vec![id.clone()], autonomy, tools: None, author: None }),
        });
        for caller in [workflow, testkit::agent(&c.k, &id)] {
            assert!(caller.call("agents.ai_pool", json!({"id":id})).await.is_err());
            assert!(caller.call("agents.set_ai_pool", input.clone()).await.is_err());
        }
    }
    for caller in
        [c.clone().with_paired(true), c.clone().with_remote_origin(true), c.clone().with_local_script()]
    {
        for (op, i) in [("agents.ai_pool", json!({"id":id})), ("agents.set_ai_pool", input.clone())] {
            assert_eq!(caller.call(op, i).await.unwrap_err().code, Code::Denied);
        }
    }
    let ws = c.call("workspaces.create", json!({"kind":"business","name":"B"})).await.unwrap();
    let other_ws = c.k.ctx(chausar_kernel::Actor::Owner, ws["id"].as_str());
    assert!(other_ws.call("agents.set_ai_pool", input.clone()).await.is_err());
    assert!(
        c.call(
            "settings.set",
            json!({"key":format!("account:primary-pool:{}:{id}",c.workspace().unwrap()),"value":input})
        )
        .await
        .is_err()
    );
    enable(&c, &id).await;
    assert!(c.call("agents.set_ai_pool", input.clone()).await.is_err());
    let pinned = chat(&c, &id).await;
    assert_eq!(send(&c, &pinned).await.choice.provider_id.as_ref(), Some(&other));
    let previous = allow(&id, &read(&c, &id).await);
    c.call("providers.allow_work", json!({"id":other,"allowed":false})).await.unwrap();
    let p = account(&c, &other).await;
    c.call("providers.allow_work", json!({"id":other,"allowed":true,"reviewed":p["work_revision"]}))
        .await
        .unwrap();
    assert!(c.call("agents.set_ai_pool", previous).await.is_err());
    let r = send(&c, &pinned).await;
    assert_eq!(r.state, RunState::Failed, "{r:?}");
    assert_eq!(calls(&c, &other, "thread/resume"), 0);
    let fresh = send(&c, &chat(&c, &id).await).await;
    assert_eq!(fresh.choice.provider_id.as_deref(), Some(MAIN), "{fresh:?}");
    c.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ties_keep_the_usual_login_and_a_changed_live_login_never_sees_the_thread() {
    let (c, other, id) = setup().await;
    enable(&c, &id).await;
    c.write(|tx| {
        tx.execute(
            "UPDATE providers SET limits=(SELECT limits FROM providers WHERE id='codex') WHERE id=?",
            [&other],
        )?;
        Ok(())
    })
    .unwrap();
    let fresh = chat(&c, &id).await;
    let first = send(&c, &fresh).await;
    assert_eq!(first.choice.provider_id.as_deref(), Some(MAIN), "{first:?}");
    fs::write(folder(c.k.home(), MAIN).join("switched"), "").unwrap();
    let next = send(&c, &fresh).await;
    assert_eq!(next.state, RunState::Failed, "{next:?}");
    assert_eq!(calls(&c, MAIN, "thread/resume"), 0);
    assert_eq!(calls(&c, &other, "turn/start"), 1);
    assert_eq!(calls(&c, MAIN, "turn/start"), 2);
    c.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn disabled_review_cannot_be_replayed_and_agent_pins_win() {
    let (c, other, id) = setup().await;
    let old = allow(&id, &read(&c, &id).await);
    enable(&c, &id).await;
    let saved = read(&c, &id).await;
    let off = c
        .call("agents.set_ai_pool", json!({"id":id,"revision":saved["revision"],"reviewed":[]}))
        .await
        .unwrap();
    assert_eq!(off["enabled"], false);
    assert!(c.call("agents.set_ai_pool", old).await.is_err());
    enable(&c, &id).await;
    c.call("agents.update", json!({"id":id,"ai":{"provider_id":MAIN,"model":"model-a"}})).await.unwrap();
    assert_eq!(read(&c, &id).await["available"], false);
    assert_eq!(send(&c, &chat(&c, &id).await).await.result, Some("Reply for codex".into()));
    assert_eq!(calls(&c, &other, "turn/start"), 1);
    c.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_paused_first_message_keeps_the_original_login_ahead_of_a_scheduled_switch() {
    let (c, other, id) = setup().await;
    enable(&c, &id).await;
    let chat = chat(&c, &id).await;
    c.call("conversations.pause", json!({"id":chat})).await.unwrap();
    c.call("messages.send", json!({"conversation_id":chat,"text":"Before the switch"})).await.unwrap();
    let choice = json!({"provider_id":other,"model":"model-a","effort":null});
    let scheduled =
        c.call("conversations.schedule_ai", json!({"id":chat,"next":{"choice":choice}})).await.unwrap();
    assert!(scheduled["choice"].is_null());
    assert_eq!(scheduled["next_ai"]["choice"], choice);
    for login in [MAIN, &other] {
        assert_eq!(calls(&c, login, "turn/start"), 1);
    }
    c.call("conversations.resume", json!({"id":chat})).await.unwrap();
    testkit::eventually("scheduled login after the original reply", || {
        c.read(|db| {
            Ok(db
                .prepare_cached(
                    "SELECT 1 FROM conversations WHERE id=? AND next_ai IS NULL AND ai_choice IS NOT NULL",
                )?
                .exists([&chat])?)
        })
        .unwrap()
    })
    .await;
    assert_eq!(calls(&c, MAIN, "turn/start"), 2);
    assert_eq!(calls(&c, &other, "turn/start"), 1);
    c.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_restored_request_with_no_remaining_grant_does_not_use_the_default() {
    let (c, other, id) = setup().await;
    enable(&c, &id).await;
    let chat = chat(&c, &id).await;
    // The offer is captured at admission. Remove it after the run is
    // persisted and before any worker can choose the first account.
    c.write(|tx| {
        tx.execute_batch(
            "CREATE TRIGGER restore_after_admission AFTER INSERT ON runs
             BEGIN DELETE FROM settings WHERE key GLOB 'account:primary-pool:*'; END;",
        )?;
        Ok(())
    })
    .unwrap();
    let run = send(&c, &chat).await;
    assert_eq!(run.state, RunState::Failed, "{run:?}");
    for login in [MAIN, &other] {
        assert_eq!(calls(&c, login, "turn/start"), 1);
    }
    c.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_withdrawn_opening_cannot_become_a_pin_on_the_next_send_or_restart() {
    let (c, other, id) = setup().await;
    enable(&c, &id).await;
    let fresh = chat(&c, &id).await;
    // Simulate a restore between committing the login and taking the turn.
    c.write(|tx| {
        tx.execute_batch(
            "CREATE TRIGGER withdraw_after_binding AFTER UPDATE OF ai_choice ON conversations
             WHEN NEW.ai_choice->>'$.pool_revision' IS NOT NULL
             BEGIN DELETE FROM settings WHERE key GLOB 'account:primary-pool:*'; END;",
        )?;
        Ok(())
    })
    .unwrap();
    for _ in 0..2 {
        let blocked = send(&c, &fresh).await;
        assert_eq!(blocked.choice.provider_id.as_ref(), Some(&other));
        assert_eq!(blocked.state, RunState::Failed, "{blocked:?}");
        assert_eq!(blocked.turn, 0);
    }
    let home = c.k.home().clone();
    c.k.shutdown().await;
    let c = open(home).await;
    // Reviewing the same selection again creates a different grant.
    enable(&c, &id).await;
    assert_eq!(send(&c, &fresh).await.state, RunState::Failed);
    for login in [MAIN, &other] {
        assert_eq!(calls(&c, login, "turn/start"), 1);
    }
    let previous = c.call("conversations.get", json!({"id":fresh})).await.unwrap()["choice"].clone();
    c.call("conversations.choose_ai", json!({"id":fresh,"previous":previous,"choice":{"provider_id":MAIN}}))
        .await
        .unwrap();
    assert_eq!(send(&c, &fresh).await.result.as_deref(), Some("Reply for codex"));
    assert_eq!(calls(&c, MAIN, "turn/start"), 2);
    assert_eq!(calls(&c, &other, "turn/start"), 1);
    c.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stale_opening_stays_on_the_selected_login_until_it_can_accept() {
    let (c, other, id) = setup().await;
    enable(&c, &id).await;
    let fresh = chat(&c, &id).await;
    let limits: String = c
        .read(|db| Ok(db.query_row("SELECT limits FROM providers WHERE id=?", [&other], |r| r.get(0))?))
        .unwrap();
    c.write(|tx| {
        tx.execute_batch(
            "CREATE TRIGGER expire_after_binding AFTER UPDATE OF ai_choice ON conversations
             WHEN NEW.ai_choice->>'$.pool_revision' IS NOT NULL
             BEGIN UPDATE providers SET limits='[]' WHERE id=NEW.ai_choice->>'$.provider_id'; END;",
        )?;
        Ok(())
    })
    .unwrap();
    for _ in 0..2 {
        let blocked = send(&c, &fresh).await;
        assert_eq!(blocked.choice.provider_id.as_ref(), Some(&other));
        assert_eq!(blocked.state, RunState::Failed, "{blocked:?}");
        assert_eq!(blocked.turn, 0);
    }
    c.write(|tx| {
        tx.execute_batch("DROP TRIGGER expire_after_binding")?;
        tx.execute("UPDATE providers SET limits=? WHERE id=?", [&limits, &other])?;
        Ok(())
    })
    .unwrap();
    assert_eq!(send(&c, &fresh).await.result, Some(format!("Reply for {other}")));
    let saved = read(&c, &id).await;
    c.call("agents.set_ai_pool", json!({"id":id,"revision":saved["revision"],"reviewed":[]})).await.unwrap();
    c.k.clock().advance(MINUTE);
    assert_eq!(send(&c, &fresh).await.result, Some(format!("Reply for {other}")));
    assert_eq!(calls(&c, MAIN, "turn/start"), 1);
    assert_eq!(calls(&c, &other, "turn/start"), 3);
    c.k.shutdown().await;
}
