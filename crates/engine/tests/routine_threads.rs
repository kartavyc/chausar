//! Only the provider is scripted. History, decisions and settlement use the
//! real workflow and agent jobs, including a restart with outstanding work.
use chausar_agents::{Agents, run, task};
use chausar_kernel::{Actor, Clock, Ctx, Home, MINUTE, Role, testkit};
use chausar_providers::testkit::{Scripted, answer, call as tool, module};
use chausar_workflows::Workflows;
use serde_json::{Value, json};
use std::sync::Arc;

async fn open(home: Home, clock: Clock, model: &Arc<Scripted>) -> Ctx {
    let k = testkit::open(
        home,
        clock,
        vec![Box::new(module(model.clone())), Box::new(Agents), Box::new(Workflows)],
    );
    k.start().await.unwrap();
    testkit::owner(&k)
}

async fn call(c: &Ctx, op: &str, input: Value) -> Value {
    c.call(op, input).await.unwrap_or_else(|e| panic!("{op}: {e:?}"))
}

fn member(c: &Ctx, device: &str) -> Ctx {
    c.clone().with_actor(Actor::Person { device_id: device.into(), role: Role::Member })
}

async fn start(c: &Ctx, destination: Option<&str>) -> (String, String) {
    let routine = call(
        c,
        "routines.save",
        json!({
            "title":"Count seedlings", "schedule":{"every":"1h"},
            "do":{"prompt":"Count today's seedlings","conversation_id":destination}
        }),
    )
    .await;
    let run = call(c, "routines.run_now", json!({"id":routine["id"]})).await;
    (routine["id"].as_str().unwrap().into(), run["id"].as_str().unwrap().into())
}

async fn finished(c: &Ctx, occurrence: &str) {
    testkit::eventually("settled routine", || {
        c.read(|db| {
            Ok(db.query_row(
                "SELECT EXISTS(SELECT 1 FROM routine_log WHERE run_id=? AND outcome='done')",
                [occurrence],
                |r| r.get(0),
            )?)
        })
        .unwrap()
    })
    .await;
}

async fn thread(c: &Ctx, routine: &str, occurrence: &str) -> String {
    let history = call(c, "routines.history", json!({"id":routine})).await;
    assert_eq!(history[0]["run_id"], occurrence);
    history[0]["thread_id"].as_str().expect("history reaches the chat").into()
}

async fn listed(c: &Ctx, id: &str) -> bool {
    call(c, "conversations.list", json!({})).await.as_array().unwrap().iter().any(|v| v["id"] == id)
}

#[tokio::test]
async fn a_decision_reaches_the_hidden_thread_and_only_its_visitor_keeps_it() {
    let model = Scripted::new([
        tool("messages.ask", json!({"question":"Include the greenhouse?"})),
        answer("Waiting for the count."),
    ]);
    model.then([answer("Six seedlings.")]);
    let clock = Clock::manual(testkit::START);
    let c = open(testkit::temp_home(), clock.clone(), &model).await;
    let (routine, occurrence) = start(&c, None).await;
    testkit::eventually("decision", || {
        c.read(|db| {
            Ok(db.query_row("SELECT EXISTS(SELECT 1 FROM runs WHERE state='waiting')", [], |r| r.get(0))?)
        })
        .unwrap()
    })
    .await;
    let id = thread(&c, &routine, &occurrence).await;
    let waiting = call(&c, "runs.list", json!({"state":"waiting"})).await;
    assert_eq!(waiting[0]["conversation_id"], id);
    let question = waiting[0]["waiting"][0]["key"].as_str().unwrap().strip_prefix("question:").unwrap();
    let a = member(&c, "dev_a");
    let b = member(&c, "dev_b");
    let chat = json!({"id":id});
    let before = call(&a, "conversations.get", chat.clone()).await;
    assert_eq!(before["state"], "open");
    assert_eq!(before["routine_run_id"], occurrence);
    call(&a, "messages.list", json!({"conversation_id":id})).await;
    call(&b, "conversations.read", chat.clone()).await;
    for reader in [&c, &a, &b] {
        assert!(!listed(reader, &id).await);
    }
    call(&a, "conversations.visit", chat.clone()).await;
    assert_eq!(call(&a, "conversations.get", chat.clone()).await["unread"], before["unread"]);
    call(&c, "messages.answer", json!({"id":question,"answer":"Yes"})).await;
    finished(&c, &occurrence).await;
    let c = open(testkit::power_cut(&c.k).home(&c.k).await, clock, &model).await;
    let a = member(&c, "dev_a");
    assert!(listed(&a, &id).await);
    assert!(!listed(&c, &id).await);
    assert!(!listed(&member(&c, "dev_b"), &id).await);
    assert_eq!(call(&c, "agents.lead", json!({})).await["unread"], 0);
    assert!(call(&a, "agents.lead", json!({})).await["unread"].as_u64().unwrap() > 0);
    assert_eq!(thread(&c, &routine, &occurrence).await, id);
    c.k.shutdown().await;
}

#[tokio::test]
async fn only_an_automatic_archive_reopens_and_existing_chats_keep_their_visibility() {
    let model = Scripted::echo();
    let c = open(testkit::temp_home(), Clock::manual(testkit::START), &model).await;
    let (routine, occurrence) = start(&c, None).await;
    finished(&c, &occurrence).await;
    let id = thread(&c, &routine, &occurrence).await;
    let chat = json!({"id":id});
    assert_eq!(call(&c, "conversations.get", chat.clone()).await["state"], "archived");
    assert!(!listed(&c, &id).await);
    let lead = call(&c, "agents.lead", json!({})).await;
    for level in ["suggest", "prepare", "within_limits", "autonomous"] {
        call(&c, "agents.update", json!({"id":lead["id"],"autonomy":level})).await;
        let agent = testkit::agent(&c.k, lead["id"].as_str().unwrap());
        assert!(agent.call("conversations.visit", chat.clone()).await.is_err());
    }
    let viewer = c.clone().with_actor(Actor::Person { device_id: "dev_v".into(), role: Role::Viewer });
    assert!(viewer.call("conversations.visit", chat.clone()).await.is_err());
    let other = call(&c, "workspaces.create", json!({"name":"Orchard","kind":"business"})).await;
    let other = c.k.ctx(Actor::Owner, other["id"].as_str());
    assert!(other.call("conversations.visit", chat.clone()).await.is_err());
    assert_eq!(call(&c, "conversations.get", chat.clone()).await["state"], "archived");
    call(&c, "conversations.visit", chat.clone()).await;
    assert!(listed(&c, &id).await);
    let a = member(&c, "dev_a");
    assert!(!listed(&a, &id).await);
    call(&c, "conversations.archive", chat.clone()).await;
    call(&a, "conversations.visit", chat.clone()).await;
    assert_eq!(call(&a, "conversations.get", chat).await["state"], "archived");

    let normal = call(&c, "conversations.create", json!({"title":"Garden"})).await;
    let normal = normal["id"].as_str().unwrap();
    let (other, run) = start(&c, Some(normal)).await;
    finished(&c, &run).await;
    assert!(call(&c, "routines.history", json!({"id":other})).await[0]["thread_id"].is_null());
    assert!(listed(&c, normal).await && listed(&a, normal).await);
    let work =
        call(&c, "conversations.create", json!({"kind":"work","origin":format!("workflow:{routine}")})).await;
    assert!(c.call("conversations.visit", json!({"id":work["id"]})).await.is_err());
    assert!(!listed(&c, work["id"].as_str().unwrap()).await);
    c.k.shutdown().await;
}

#[tokio::test]
async fn a_held_queue_delegation_and_an_open_wait_each_prevent_cleanup() {
    let model = Scripted::echo();
    let clock = Clock::manual(testkit::START);
    let c = open(testkit::temp_home(), clock.clone(), &model).await;
    let live = c.k.ext::<run::live::Live>().unwrap();
    let held =
        live.permits.clone().acquire_many_owned(live.permits.available_permits() as u32).await.unwrap();
    let (routine, occurrence) = start(&c, None).await;
    testkit::eventually("working", || {
        c.read(|db| {
            Ok(db.query_row("SELECT EXISTS(SELECT 1 FROM runs WHERE state='working')", [], |r| r.get(0))?)
        })
        .unwrap()
    })
    .await;
    let id = thread(&c, &routine, &occurrence).await;
    let queued = call(
        &c,
        "messages.send",
        json!({"conversation_id":id,"mode":"queue","text":"Check the shade beds."}),
    )
    .await;
    call(&c, "messages.queue_hold", json!({"id":queued["message_id"]})).await;
    drop(held);
    finished(&c, &occurrence).await;
    let chat = json!({"id":id});
    assert_eq!(call(&c, "conversations.get", chat.clone()).await["state"], "open");
    let c = open(testkit::power_cut(&c.k).home(&c.k).await, clock.clone(), &model).await;
    let runs = call(&c, "runs.list", json!({"conversation_id":id})).await;
    let parent = runs[0]["id"].as_str().unwrap();
    // Model detached work that outlasts the original answer. Check each
    // blocker separately against the same callback the durable job runs.
    let threads = c.k.ext::<chausar_kernel::check_in::RoutineThreads>().unwrap();
    let helper = call(&c, "conversations.create", json!({"kind":"work"})).await;
    c.write(|tx| {
        let r = run::get(tx, parent)?;
        let t = task::create(
            tx,
            c.workspace()?,
            &c.actor,
            task::TaskCreate { title: "Check labels".into(), ..Default::default() },
            Some(&r),
        )?;
        tx.advance::<chausar_agents::queue::QueueMachine>(
            queued["message_id"].as_str().unwrap(),
            chausar_agents::queue::QueueEvent::Cancel,
            None,
        )?;
        assert!((threads.settle)(tx, c.workspace()?, &occurrence)?);
        tx.advance::<task::TaskMachine>(&t.id, task::TaskEvent::Cancel, None)?;
        run::waits::on(tx, &r, run::waits::WaitKind::Owner, "question:labels", "Keep the labels?", None)?;
        assert!((threads.settle)(tx, c.workspace()?, &occurrence)?);
        run::waits::drop_all(tx, parent, &[])?;
        let actor = Actor::Agent { agent_id: r.agent_id.clone(), run_id: r.id.clone() };
        let child = run::NewRun::new(
            helper["id"].as_str().unwrap(),
            &r.agent_id,
            run::RunKind::Ask,
            "Check nearby beds",
            &actor,
        );
        let child = run::flow::start(tx, c.workspace()?, child)?;
        assert!((threads.settle)(tx, c.workspace()?, &occurrence)?);
        run::flow::stop(tx, &child, "No longer needed", false)?;
        Ok(())
    })
    .unwrap();
    clock.advance(2 * MINUTE);
    testkit::eventually("cleanup after the last blocker", || {
        c.read(|db| {
            Ok(db.query_row("SELECT state='archived' FROM conversations WHERE id=?", [&id], |r| r.get(0))?)
        })
        .unwrap()
    })
    .await;
    assert_eq!(thread(&c, &routine, &occurrence).await, id);
    c.k.shutdown().await;
}

#[tokio::test]
async fn a_trial_uses_a_private_tool_free_thread_then_the_scheduled_report_can_finish_the_check() {
    let model = Scripted::new([answer("Trial answer")]);
    model.then([chausar_providers::testkit::data(json!({"complete":true,"report":"Ready to plant."}))]);
    let clock = Clock::manual(testkit::START);
    let c = open(testkit::temp_home(), clock.clone(), &model).await;
    let original = call(&c, "conversations.create", json!({"title":"Plants"})).await;
    let r = call(
        &c,
        "routines.save",
        json!({
            "title":"Check the tray","schedule":{"every":"1h"},"ends_at":testkit::START + 180*MINUTE,
            "do":{"prompt":"Are the seedlings ready?","conversation_id":original["id"]}
        }),
    )
    .await;
    let id = r["id"].as_str().unwrap();
    let test = call(&c, "routines.test", json!({"id":id})).await;
    let occurrence = test["id"].as_str().unwrap();
    finished(&c, occurrence).await;
    let work = thread(&c, id, occurrence).await;
    assert_ne!(work, original["id"]);
    assert!(model.seen()[0].tools.is_empty());
    assert_eq!(call(&c, "routines.get", json!({"id":id})).await["next_at"], r["next_at"]);
    clock.advance(60 * MINUTE);
    testkit::eventually("agent finished early", || {
        c.read(|db| {
            Ok(db.query_row(
                "SELECT EXISTS(SELECT 1 FROM routine_log WHERE routine_id=? AND outcome='completed')",
                [id],
                |row| row.get(0),
            )?)
        })
        .unwrap()
    })
    .await;
    let h = call(&c, "routines.history", json!({"id":id})).await;
    finished(&c, h[1]["run_id"].as_str().unwrap()).await;
    let h = call(&c, "routines.history", json!({"id":id})).await;
    assert_eq!(h[1]["note"], "Ready to plant.");
    assert!(h[1]["thread_id"].is_null());
    assert_eq!(h[2]["thread_id"], work);
    assert_eq!(model.seen().len(), 2);
    c.k.shutdown().await;
}

async fn pending_question(c: &Ctx, occurrence: &str) -> (String, String, String) {
    let pending = || {
        c.read(|db| {
            use chausar_kernel::rusqlite::OptionalExtension;
            Ok(db
                .query_row(
                    "SELECT r.id,r.conversation_id,w.key FROM runs r JOIN run_waits w ON w.run_id=r.id
             JOIN workflow_steps s ON s.wait_key='agent_run:'||r.id AND s.state='waiting'
             WHERE s.run_id=? AND r.state='waiting' AND r.turn_open=0 AND w.kind='owner' AND w.state='open'",
                    [occurrence],
                    |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)),
                )
                .optional()?)
        })
        .unwrap()
    };
    testkit::eventually("question on the original workflow step", || pending().is_some()).await;
    let (run, chat, key) = pending().unwrap();
    (run, chat, key.strip_prefix("question:").unwrap().to_owned())
}

#[tokio::test]
async fn provider_exit_or_power_loss_after_asking_waits_for_one_explicit_answer() {
    use chausar_providers::testkit::{Step, fail};
    for crash in [false, true] {
        let model = Scripted::new([
            tool("messages.ask", json!({"question":"Count the greenhouse too?", "person_only":true})),
            if crash { Step::Hang } else { fail(chausar_kernel::Code::Unavailable, "Fixture disconnected.") },
        ]);
        model.then([answer("Six seedlings.")]);
        let clock = Clock::manual(testkit::START);
        let c = open(testkit::temp_home(), clock.clone(), &model).await;
        let (routine, occurrence) = start(&c, None).await;
        if crash {
            testkit::eventually("completed question before the power cut",|| c.read(|db| Ok(db.query_row(
                "SELECT EXISTS(SELECT 1 FROM run_calls c JOIN workflow_steps s ON s.wait_key='agent_run:'||c.run_id
                 WHERE s.run_id=? AND c.name='messages.ask' AND c.state='done')",
                [&occurrence],|r| r.get(0))?)).unwrap()).await;
        } else {
            pending_question(&c, &occurrence).await;
        }
        let c = open(testkit::power_cut(&c.k).home(&c.k).await, clock.clone(), &model).await;
        let (run, chat, id) = pending_question(&c, &occurrence).await;
        assert_eq!(chat, thread(&c, &routine, &occurrence).await);
        assert_eq!(model.seen().len(), 1);
        let messages = call(&c, "messages.list", json!({"conversation_id":chat})).await;
        let mut parts = messages.as_array().unwrap().iter().flat_map(|m| m["parts"].as_array().unwrap());
        let question = parts.find(|p| p["id"] == id).unwrap();
        assert_eq!(question["type"], "question");
        assert!(question["answer"].is_null() && question["gone"].is_null());
        let ws = call(&c, "workspaces.create", json!({"kind":"business","name":"Other nursery"})).await;
        let other = c.k.ctx(Actor::Owner, ws["id"].as_str());
        assert!(other.call("messages.answer", json!({"id":id,"answer":"Wrong garden"})).await.is_err());
        let viewer =
            c.clone().with_actor(Actor::Person { device_id: "dev_reader".into(), role: Role::Viewer });
        assert!(viewer.call("messages.answer", json!({"id":id,"answer":"Wrong reader"})).await.is_err());
        assert_eq!(model.seen().len(), 1);
        let (first, second) = tokio::join!(
            c.call("messages.answer", json!({"id":id,"answer":"Include peppers"})),
            c.call("messages.answer", json!({"id":id,"answer":"Include basil"})),
        );
        assert_ne!(first.is_ok(), second.is_ok());
        finished(&c, &occurrence).await;
        let seen = model.seen();
        assert_eq!(seen.len(), 2);
        assert!(seen.iter().all(|s| s.run_id == run));
        let heard = seen[1].text();
        assert_eq!(heard.contains("Include peppers"), first.is_ok());
        assert_eq!(heard.contains("Include basil"), second.is_ok());
        assert!(!heard.contains("Wrong garden") && !heard.contains("Wrong reader"));
        assert_eq!(call(&c, "runs.get", json!({"id":run})).await["waiting"], json!([]));
        c.read(|db| {
            let sent: Vec<u32> = db
                .prepare("SELECT turn FROM run_inputs WHERE run_id=? AND ref GLOB 'ask-v1:*'")?
                .query_map([&run], |r| r.get(0))?
                .collect::<chausar_kernel::rusqlite::Result<_>>()?;
            assert_eq!(sent, [1], "the original prompt was never requeued");
            Ok(())
        })
        .unwrap();
        c.k.shutdown().await;
    }
}

#[tokio::test]
async fn the_next_occurrence_cannot_inherit_a_cancelled_question_in_the_same_report_chat() {
    use chausar_providers::testkit::fail;
    let ask = || tool("messages.ask", json!({"question":"Which tray?"}));
    let model = Scripted::new([ask(), fail(chausar_kernel::Code::Timeout, "Fixture ended.")]);
    model.then([ask(), answer("Waiting.")]).then([answer("Counted the new tray.")]);
    let clock = Clock::manual(testkit::START);
    let c = open(testkit::temp_home(), clock.clone(), &model).await;
    let chat = call(&c, "conversations.create", json!({"title":"Tray reports"})).await;
    let (routine, first) = start(&c, chat["id"].as_str()).await;
    let (old_run, _, old) = pending_question(&c, &first).await;
    call(&c, "workflows.run_cancel", json!({"id":first})).await;
    let second = call(&c, "routines.run_now", json!({"id":routine})).await;
    let occurrence = second["id"].as_str().unwrap();
    let (run, actual, current) = pending_question(&c, occurrence).await;
    assert_ne!(old_run, run);
    assert_eq!(chat["id"], actual);
    assert_ne!(old, current);
    let c = open(testkit::power_cut(&c.k).home(&c.k).await, clock, &model).await;
    assert!(c.call("messages.answer", json!({"id":old,"answer":"Stale tray"})).await.is_err());
    assert_eq!(pending_question(&c, occurrence).await.2, current);
    assert_eq!(model.seen().len(), 2);
    call(&c, "messages.answer", json!({"id":current,"answer":"Fresh tray"})).await;
    finished(&c, occurrence).await;
    let heard = model.last().unwrap();
    assert_eq!(heard.run_id, run);
    assert!(heard.text().contains("Fresh tray") && !heard.text().contains("Stale tray"));
    c.k.shutdown().await;
}

#[tokio::test]
async fn a_question_does_not_make_mixed_or_private_work_safe_to_resume() {
    use chausar_providers::testkit::fail;
    for extra in
        [tool("agents.list", json!({})), tool("messages.ask", json!({"question":"","sensitive":true}))]
    {
        let model = Scripted::new([
            tool("messages.ask", json!({"question":"Where should I count?"})),
            extra,
            fail(chausar_kernel::Code::Unavailable, "Fixture disconnected."),
        ]);
        let clock = Clock::manual(testkit::START);
        let c = open(testkit::temp_home(), clock.clone(), &model).await;
        let (_, occurrence) = start(&c, None).await;
        testkit::eventually("mixed turn failed closed", || {
            c.read(|db| {
                Ok(db.query_row(
                    "SELECT EXISTS(SELECT 1 FROM runs WHERE actor->>'$.run_id'=? AND state='failed')",
                    [&occurrence],
                    |r| r.get(0),
                )?)
            })
            .unwrap()
        })
        .await;
        let c = open(testkit::power_cut(&c.k).home(&c.k).await, clock, &model).await;
        let question:String=c.read(|db|Ok(db.query_row(
            "SELECT p.item FROM message_parts p JOIN messages m ON p.message_id=m.id JOIN runs r ON r.id=m.run_id
             WHERE r.actor->>'$.run_id'=? AND p.body->>'$.type'='question' AND p.body->>'$.gone' IS NOT NULL",
            [&occurrence],|r|r.get(0))?)).unwrap();
        assert!(c.call("messages.answer", json!({"id":question,"answer":"Do not replay"})).await.is_err());
        assert_eq!(model.seen().len(), 1);
        c.k.shutdown().await;
    }
}

#[tokio::test]
async fn a_scheduled_follow_up_keeps_the_actual_report_chat_after_an_edit_and_restart() {
    let model = Scripted::new([answer("Meera's proof needs a signature.")]);
    let clock = Clock::manual(testkit::START);
    let c = open(testkit::temp_home(), clock.clone(), &model).await;
    let meera = call(&c, "conversations.create", json!({"title":"Meera orders"})).await;
    let asha = call(&c, "conversations.create", json!({"title":"Asha orders"})).await;
    let mut input = json!({"title":"Proofs","schedule":{"every":"1h","timezone":"Asia/Kolkata"},
        "do":{"prompt":"Review the signed proof.","conversation_id":meera["id"]}});
    let saved = call(&c, "routines.save", input.clone()).await;
    let id = json!({"id":saved["id"]});
    clock.advance(60 * MINUTE);
    testkit::eventually("scheduled report", || {
        c.read(|db| {
            Ok(db
                .prepare_cached("SELECT 1 FROM routine_log WHERE outcome='done' AND routine_id=?")?
                .exists([saved["id"].as_str().unwrap()])?)
        })
        .unwrap()
    })
    .await;
    let log = call(&c, "routines.history", id.clone()).await[0].clone();
    assert_eq!(log["chat_id"], meera["id"]);
    assert!(log["thread_id"].is_null());
    assert_eq!(log["source"], "schedule");
    assert_eq!(log["started_on"], "this_server");
    assert_eq!(log["provenance"]["by"], "system:routines");
    assert_eq!(log["provenance"]["schedule"], input["schedule"]);
    let current = call(&c, "routines.get", id.clone()).await;
    input["expected"] = current["revision"].clone();
    input["id"] = saved["id"].clone();
    input["do"]["conversation_id"] = asha["id"].clone();
    input["schedule"]["every"] = json!("2h");
    call(&c, "routines.save", input).await;
    let c = open(testkit::power_cut(&c.k).home(&c.k).await, clock, &model).await;
    let view = call(&c, "workflows.run_get", json!({"id":log["run_id"]})).await;
    assert_eq!(view["routine_log"], log);
    assert_eq!(call(&c, "routines.get", id.clone()).await["last"], log);
    assert_eq!(call(&c, "routines.history", id.clone()).await[0], log);
    // A step's requested destination alone is not evidence of an actual ask.
    c.write(|tx| {
        tx.execute(
            "UPDATE runs SET actor=json_set(actor,'$.run_id','wfr_other') WHERE conversation_id=?",
            [meera["id"].as_str().unwrap()],
        )?;
        Ok(())
    })
    .unwrap();
    let unknown = call(&c, "routines.history", id).await;
    assert!(unknown[0]["chat_id"].is_null() && unknown[0]["thread_id"].is_null());
    assert_eq!(unknown[0]["run_id"], log["run_id"]);
    assert!(unknown[0]["note"].is_null());
    c.k.shutdown().await;
}

#[tokio::test]
async fn removing_the_chat_at_approval_keeps_the_answer_with_the_new_thread() {
    let model = Scripted::new([answer("Check the new tray.")]);
    let clock = Clock::manual(testkit::START);
    let c = open(testkit::temp_home(), clock.clone(), &model).await;
    call(
        &c,
        "permissions.save",
        json!({"policy":{"title":"Review each question","rule":"ask","scope":{"tools":["agents.ask"]}}}),
    )
    .await;
    let original = call(&c, "conversations.create", json!({"title":"Meera orders"})).await;
    let (routine, occurrence) = start(&c, original["id"].as_str()).await;
    testkit::eventually("ask ready for review", || {
        c.read(|db| {
            Ok(db
                .prepare("SELECT 1 FROM workflow_steps WHERE run_id=? AND wait_kind='approval'")?
                .exists([&occurrence])?)
        })
        .unwrap()
    })
    .await;
    let pending = call(&c, "approvals.list", json!({"state":"pending"})).await;
    let id = &pending[0]["id"];
    let mut input = pending[0]["input"].clone();
    assert_eq!(input.as_object_mut().unwrap().remove("conversation_id"), Some(original["id"].clone()));
    let preview = call(&c, "approvals.preview", json!({"id":id,"input":input})).await;
    call(&c, "approvals.answer", json!({"id":id,"approve":true,"input":input,"seen":preview["bound"]})).await;
    finished(&c, &occurrence).await;
    let chat = thread(&c, &routine, &occurrence).await;
    let c = open(testkit::power_cut(&c.k).home(&c.k).await, clock, &model).await;
    let view = call(&c, "workflows.run_get", json!({"id":occurrence})).await;
    let log = &view["routine_log"];
    assert_eq!(log["thread_id"], chat);
    assert!(log["chat_id"].is_null());
    assert_eq!(log["note"], "Check the new tray.");
    let step = view["steps"].as_array().unwrap().iter().find(|s| s["node_id"] == "work").unwrap();
    let ask = call(&c, "runs.get", json!({"id":step["output"]["run_id"]})).await;
    assert_eq!(ask["conversation_id"], chat);
    assert_eq!(ask["actor"]["run_id"], occurrence);
    assert_eq!(ask["actor"]["workflow_id"], routine);
    assert_eq!(ask["actor"]["step"], "work");
    assert_eq!(call(&c, "messages.list", json!({"conversation_id":original["id"]})).await, json!([]));
    c.k.shutdown().await;
}
