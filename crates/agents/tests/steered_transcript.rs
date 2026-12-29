//! A correction changes the transcript boundary, not the identity of a turn or of a live call.
mod common;
use chausar_kernel::{Code, testkit::eventually};
use chausar_providers::runtime::{PlanStep, TurnEvent};
use chausar_providers::testkit::{Scripted, Step, answer, call, fail, say};
use common::*;
use serde_json::{Value, json};

fn plan(text: &str) -> Step {
    Step::Emit(TurnEvent::Plan { steps: vec![PlanStep { text: text.into(), state: "active".into() }] })
}

fn start(call: &str) -> Step {
    Step::Emit(TurnEvent::ToolStarted {
        call: call.into(),
        name: "fixture.page".into(),
        title: "Read a page".into(),
        input: json!({}),
    })
}

fn end(call: &str, ok: bool) -> Step {
    Step::Emit(TurnEvent::ToolEnded { call: call.into(), ok, output: json!({"reply":ok}) })
}

async fn steer(d: &Desk, chat: &str, run: &str, words: &str) -> String {
    let sent = d.ok("messages.send", json!({"conversation_id":chat,"mode":"steer","text":words})).await;
    assert_eq!(sent["delivery"], "steered");
    assert_eq!(sent["run_id"], run);
    text(&sent, "message_id")
}

async fn written(d: &Desk, run: &str, needle: &str) {
    eventually("the step is saved", || {
        d.k.db()
            .read(|db| {
                Ok(db
                    .prepare(
                        "SELECT 1 FROM messages m JOIN message_parts p ON p.message_id=m.id
             WHERE m.run_id=? AND instr(p.body,?)>0",
                    )?
                    .exists([run, needle])?)
            })
            .unwrap()
    })
    .await;
}

fn assert_settled_on_disk(d: &Desk, run: &str) {
    let unsettled = d.k.db().read(|db| Ok(db.prepare(
        "SELECT 1 FROM messages m LEFT JOIN message_parts p ON p.message_id=m.id
         WHERE m.run_id=? AND (m.state='writing' OR (p.body->>'$.type'='tool' AND p.body->>'$.state'='running'))"
    )?.exists([run])?)).unwrap();
    assert!(!unsettled, "an open message or tool was left in {run}");
}

async fn transcript(d: &Desk, chat: &str) -> Vec<Value> {
    let page = d.ok("messages.list", json!({"conversation_id":chat})).await;
    page.as_array().unwrap().iter().rev().cloned().collect()
}

fn tool<'a>(page: &'a [Value], call: &str) -> &'a Value {
    let found: Vec<_> =
        page.iter().flat_map(|m| m["parts"].as_array().unwrap()).filter(|p| p["call"] == call).collect();
    assert_eq!(found.len(), 1, "{page:#?}");
    found[0]
}

#[tokio::test(flavor = "multi_thread")]
async fn each_correction_owns_its_plan_but_a_tool_finishes_where_it_started() {
    let d = Desk::new(Scripted::new([
        plan("Initial"),
        start("across"),
        Step::AwaitSteer,
        plan("Second"),
        Step::AwaitSteer,
        call("runs.plan", json!({"steps":[{"text":"Final","state":"active"}]})),
        end("across", true),
        start("across"),
        end("across", false),
        answer("Ready."),
    ]))
    .await;
    let chat = d.chat().await;
    let run = text(&d.say(&chat, "Begin").await, "run_id");
    written(&d, &run, "across").await;
    let first = steer(&d, &chat, &run, "पहले जाँचें").await;
    written(&d, &run, "Second").await;
    let page = transcript(&d, &chat).await;
    assert_eq!(tool(&page, "across")["state"], "running");
    let second = steer(&d, &chat, &run, "Show the plan").await;
    let result = d.until(&run, "done").await;
    assert_eq!(result["plan"][0]["text"], "Final");
    assert_eq!(result["turn"], 1);
    let d = d.restart().await;
    let page = transcript(&d, &chat).await;
    assert_eq!(page.len(), 6, "{page:#?}");
    for (index, label) in [(1, "Initial"), (3, "Second"), (5, "Final")] {
        let plans: Vec<_> =
            page[index]["parts"].as_array().unwrap().iter().filter(|p| p["type"] == "plan").collect();
        assert_eq!(plans.len(), 1);
        assert_eq!(plans[0]["steps"][0]["text"], label);
    }
    assert_eq!(page[2]["id"], first);
    assert_eq!(page[4]["id"], second);
    for m in &page {
        assert_eq!(m["run_id"], run);
        assert_eq!(d.ok("messages.get", json!({"id":m["id"]})).await, *m);
    }
    assert_eq!(tool(&page[1..2], "across")["state"], "done");
    assert_eq!(tool(&page, "across")["output"], json!({"reply":true}));
    assert_eq!(d.brain.seen().len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn stop_settles_every_segment_before_replacement_and_fences_the_old_writer() {
    let d = Desk::new(Scripted::new([start("old"), Step::AwaitSteer, start("newer"), Step::Hang])).await;
    d.brain.then([start("fresh"), Step::AwaitSteer, answer("Finished.")]);
    let chat = d.chat().await;
    let old = text(&d.say(&chat, "Start").await, "run_id");
    written(&d, &old, "old").await;
    steer(&d, &chat, &old, "Keep going").await;
    written(&d, &old, "newer").await;
    let live = d.k.ext::<chausar_agents::run::live::Live>().unwrap();
    let writer = live.writer(&old).unwrap();
    writer.delta("partial", "Still", false).unwrap();
    writer.delta("partial", " working", false).unwrap();
    d.ok("runs.stop", json!({"id":old})).await;
    assert!(d.said(&chat).await.iter().any(|line| line.contains("Still working")));
    let page = transcript(&d, &chat).await;
    assert_settled_on_disk(&d, &old);
    assert!(page.iter().all(|m| m["state"] != "writing"));
    for key in ["old", "newer"] {
        assert_eq!(tool(&page, key)["state"], "interrupted");
    }
    let fresh = text(&d.say(&chat, "Start again").await, "run_id");
    written(&d, &fresh, "fresh").await;
    assert_ne!(old, fresh);
    assert_eq!(writer.delta("late", "Stale answer", false).unwrap_err().code, Code::Cancelled);
    d.ok("runs.stop", json!({"id":old})).await;
    assert_eq!(tool(&transcript(&d, &chat).await, "fresh")["state"], "running");
    steer(&d, &chat, &fresh, "Finish").await;
    d.until(&fresh, "done").await;
    let page = transcript(&d, &chat).await;
    assert_eq!(tool(&page, "fresh")["state"], "interrupted");
    assert_settled_on_disk(&d, &fresh);
    assert!(!format!("{page:?}").contains("Stale answer"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_crash_resumes_the_same_run_without_replaying_a_completed_write() {
    let note = || call("fixture.note", json!({"text":"Keep this"}));
    let d = Desk::new(Scripted::new([note(), start("before"), Step::AwaitSteer, say("Saved."), Step::Hang]))
        .await;
    d.brain.then([note(), start("after"), Step::AwaitSteer, end("after", true), answer("Resumed.")]);
    let chat = d.chat().await;
    let run = text(&d.say(&chat, "Keep notes").await, "run_id");
    written(&d, &run, "before").await;
    steer(&d, &chat, &run, "Use my wording").await;
    written(&d, &run, "Saved.").await;
    let d = d.crash().await;
    written(&d, &run, "after").await;
    let page = transcript(&d, &chat).await;
    assert_eq!(tool(&page, "before")["state"], "interrupted");
    assert_eq!(tool(&page, "after")["state"], "running");
    steer(&d, &chat, &run, "Finish").await;
    d.until(&run, "done").await;
    assert_eq!(d.world.noted.load(std::sync::atomic::Ordering::SeqCst), 1);
    assert_eq!(d.brain.seen().len(), 2);
    assert_eq!(tool(&transcript(&d, &chat).await, "after")["state"], "done");
    assert_settled_on_disk(&d, &run);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_provider_failure_preserves_the_results_already_seen() {
    for code in [Code::Cancelled, Code::Internal] {
        let d = Desk::new(Scripted::new([
            start("finished"),
            end("finished", false),
            start("open"),
            Step::AwaitSteer,
            say("Checking."),
            fail(code, "Interrupted."),
        ]))
        .await;
        let chat = d.chat().await;
        let run = text(&d.say(&chat, "Look").await, "run_id");
        written(&d, &run, "\"open\"").await;
        steer(&d, &chat, &run, "Look here").await;
        let result = d.until(&run, "failed").await;
        if code == Code::Internal {
            assert_eq!(result["error"]["code"], "uncertain");
        }
        let page = transcript(&d, &chat).await;
        assert_eq!(tool(&page, "finished")["state"], "failed");
        assert_eq!(tool(&page, "open")["state"], "interrupted");
        assert_settled_on_disk(&d, &run);
        assert_eq!(d.brain.seen().len(), 1);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn continued_streams_checkpoint_each_prefix_and_never_repeat_it() {
    let delta = |text: &str| Step::Emit(TurnEvent::TextDelta { item: "stream".into(), text: text.into() });
    let d = Desk::new(Scripted::new([
        delta("पहला"),
        delta(" भाग"),
        plan("One"),
        Step::AwaitSteer,
        delta(" दूसरा"),
        plan("Two"),
        Step::AwaitSteer,
        delta(" तीसरा"),
        Step::Emit(TurnEvent::Text {
            item: "stream".into(), text: "पहला भाग दूसरा तीसरा".into(), last: true
        }),
    ]))
    .await;
    let chat = d.chat().await;
    let run = text(&d.say(&chat, "Begin").await, "run_id");
    written(&d, &run, "One").await;
    steer(&d, &chat, &run, "अगला").await;
    written(&d, &run, "Two").await;
    steer(&d, &chat, &run, "अंतिम").await;
    d.until(&run, "done").await;
    let d = d.restart().await;
    assert_eq!(
        d.said(&chat).await,
        ["owner: Begin", "agent: पहला भाग", "owner: अगला", "agent:  दूसरा", "owner: अंतिम", "agent:  तीसरा"]
    );
    assert_eq!(d.brain.seen().len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn legacy_spinners_are_repaired_on_read_without_mutating_history() {
    let d =
        Desk::new(Scripted::new([start("orphan"), start("kept"), end("kept", true), answer("Done.")])).await;
    let chat = d.chat().await;
    let run = text(&d.say(&chat, "Begin").await, "run_id");
    d.until(&run, "done").await;
    let old = transcript(&d, &chat).await.pop().unwrap();
    d.k.db()
        .write(|tx| {
            tx.execute(
                "UPDATE message_parts SET body=json_set(body,'$.state','running')
            WHERE message_id=? AND body->>'$.call'='orphan'",
                [id(&old)],
            )?;
            Ok(())
        })
        .unwrap();
    let d = d.restart().await;
    let page = transcript(&d, &chat).await;
    assert_eq!(tool(&page, "orphan")["state"], "interrupted");
    assert_eq!(tool(&page, "kept")["state"], "done");
    assert_eq!(d.ok("messages.get", json!({"id":old["id"]})).await, old);
    assert!(
        d.k.db()
            .read(|db| Ok(db
                .prepare("SELECT 1 FROM message_parts WHERE message_id=? AND body->>'$.state'='running'")?
                .exists([id(&old)])?))
            .unwrap()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn stop_during_a_dispatched_tool_keeps_the_receipt_and_does_not_retry() {
    use std::sync::atomic::Ordering::SeqCst;
    let d =
        Desk::new(Scripted::new([call("fixture.post", json!({"to":"sample","text":"one request"}))])).await;
    let agent = id(&d.lead().await);
    d.ok("agents.update", json!({"id":agent,"autonomy":"autonomous"})).await;
    let chat = d.chat().await;
    let run = text(&d.say(&chat, "Post once").await, "run_id");
    eventually("the fictional post left", || d.world.posted.load(SeqCst) == 1).await;
    written(&d, &run, "call_1").await;
    assert_eq!(d.ok("runs.calls", json!({"id":run})).await[0]["state"], "started");
    d.ok("runs.stop", json!({"id":run})).await;
    assert_eq!(d.run(&run).await["error"]["code"], "uncertain");
    assert_eq!(tool(&transcript(&d, &chat).await, "call_1")["state"], "interrupted");
    let d = d.restart().await;
    d.ok("runs.stop", json!({"id":run})).await;
    assert_eq!(d.run(&run).await["error"]["code"], "uncertain");
    let receipts = d.ok("receipts.list", json!({})).await;
    assert_eq!(receipts.as_array().unwrap().len(), 1);
    assert_eq!(receipts[0]["state"], "uncertain");
    assert_eq!(receipts[0]["run_id"], run);
    assert_eq!(d.ok("runs.calls", json!({"id":run})).await[0]["state"], "lost");
    assert_eq!(d.world.posted.load(SeqCst), 1);
    assert_eq!(d.brain.seen().len(), 1);

    let error = d.call("runs.resume", json!({"id":run})).await.unwrap_err();
    assert_eq!(error.code, Code::Uncertain);
    d.brain.then([plan("Review only"), answer("No further action.")]);
    d.ok("runs.resume", json!({"id":run,"note":"Review only. Do not post again."})).await;
    assert_eq!(d.until(&run, "done").await["turn"], 2);
    let page = transcript(&d, &chat).await;
    assert_eq!(tool(&page, "call_1")["state"], "interrupted");
    assert_eq!(page.last().unwrap()["run_id"], run);
    assert_eq!(d.ok("receipts.list", json!({})).await[0]["state"], "uncertain");
    assert_eq!(d.world.posted.load(SeqCst), 1);
    assert_eq!(d.brain.seen().len(), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_late_close_cannot_take_the_replacement_turn_offline() {
    use chausar_agents::run::{self, live::Live};
    let d = Desk::new(Scripted::new([plan("Earlier"), start("first"), Step::Hang])).await;
    d.brain.then([
        plan("Replacement"),
        start("second"),
        Step::AwaitSteer,
        end("second", true),
        answer("Ready."),
    ]);
    let chat = d.chat().await;
    let id = text(&d.say(&chat, "Begin").await, "run_id");
    written(&d, &id, "first").await;
    let live = d.k.ext::<Live>().unwrap();
    let prior = live.writer(&id).unwrap();
    let turn =
        d.k.db()
            .write(|tx| {
                let r = run::get(tx, &id)?;
                run::drive::cut(tx, &r, "Interrupted.")?;
                Ok(r.turn)
            })
            .unwrap();
    written(&d, &id, "second").await;
    assert!(live.close(&id, turn, None, None).is_empty());
    live.cut(&id, turn.into());
    assert_eq!(prior.delta("reply", "Late", false).unwrap_err().code, Code::Cancelled);
    steer(&d, &chat, &id, "Continue").await;
    let r = d.until(&id, "done").await;
    assert_eq!(r["plan"][0]["text"], "Replacement");
    let page = transcript(&d, &chat).await;
    assert_eq!(tool(&page, "first")["state"], "interrupted");
    assert_eq!(tool(&page, "second")["state"], "done");
    assert_eq!(d.brain.seen().len(), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_provider_returning_success_after_stop_cannot_publish_or_redirect_its_answer() {
    use chausar_providers::runtime::{Capabilities, Ended, ModelInfo, Runtime, TurnRequest};
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };
    use tokio::sync::{Notify, mpsc};

    #[derive(Default)]
    struct Late {
        first: AtomicBool,
        finish: Notify,
    }
    #[async_trait::async_trait]
    impl Runtime for Late {
        fn capabilities(&self) -> Capabilities {
            Scripted::echo().capabilities()
        }
        async fn models(&self) -> chausar_kernel::Result<Vec<ModelInfo>> {
            Scripted::echo().models().await
        }
        async fn turn(
            &self,
            mut req: TurnRequest,
            events: mpsc::Sender<TurnEvent>,
        ) -> chausar_kernel::Result<Ended> {
            let send = |step| async {
                if let Step::Emit(event) = step {
                    events.send(event).await.unwrap();
                }
            };
            if !self.first.swap(true, Ordering::SeqCst) {
                send(start("stale")).await;
                req.cancel.cancelled().await;
                self.finish.notified().await;
                send(end("stale", true)).await;
                send(plan("Stale plan")).await;
                send(Step::Emit(TurnEvent::Text {
                    item: "answer".into(),
                    text: "Stale reply".into(),
                    last: true,
                }))
                .await;
                Ok(Ended { text: "Stale reply".into(), ..Default::default() })
            } else {
                send(plan("New plan")).await;
                req.steer.recv().await.unwrap();
                Ok(Ended { text: "New reply".into(), ..Default::default() })
            }
        }
    }
    let late = Arc::new(Late::default());
    let hub = chausar_providers::ProviderHub::empty();
    hub.add("late", "Late", late.clone());
    let d = Desk::on(hub, Scripted::echo()).await;
    let chat = d.chat().await;
    let old = text(&d.say(&chat, "Begin").await, "run_id");
    written(&d, &old, "stale").await;
    let queued = d.ok("messages.send", json!({"conversation_id":chat,"mode":"queue","text":"Replace"})).await;
    d.ok(
        "messages.queue_now",
        json!({"id":queued["message_id"],"expected_run_id":old,"expected_turn":1,"expected_text":"Replace"}),
    )
    .await;
    let fresh = text(&d.ok("messages.get", json!({"id":queued["message_id"]})).await, "run_id");
    written(&d, &fresh, "New plan").await;
    late.finish.notify_one();
    let live = d.k.ext::<chausar_agents::run::live::Live>().unwrap();
    eventually("old turn released", || !live.driving().contains(&old)).await;
    assert_eq!(d.run(&old).await["state"], "stopped");
    assert_eq!(d.run(&old).await["plan"], json!([]));
    assert_eq!(d.run(&fresh).await["plan"][0]["text"], "New plan");
    steer(&d, &chat, &fresh, "Go ahead").await;
    assert_eq!(d.until(&fresh, "done").await["result"], "New reply");
    let page = transcript(&d, &chat).await;
    assert_eq!(tool(&page, "stale")["state"], "interrupted");
    assert!(!format!("{page:?}").contains("Stale"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_request_to_two_agents_does_not_pick_an_arbitrary_inspector() {
    let d = Desk::new(Scripted::new([Step::Hang])).await;
    d.brain.then([Step::Hang]);
    let team = [d.agent("One").await, d.agent("Two").await];
    let chat =
        id(&d.ok("conversations.create", json!({"kind":"group","title":"Team","agent_ids":team})).await);
    let sent = d.ok("messages.send", json!({"conversation_id":chat,"to":team,"text":"Start"})).await;
    let m = d.ok("messages.get", json!({"id":sent["message_id"]})).await;
    assert!(m["run_id"].is_null());
    assert!(transcript(&d, &chat).await.iter().any(|item| item == &m));
    d.ok("runs.stop", json!({"conversation_id":chat})).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_orphaned_host_call_stops_spinning_without_erasing_late_evidence() {
    use chausar_agents::toolbox::{CallEvent, CallMachine};
    let d = Desk::new(Scripted::new([call("fixture.slow_send", json!({"to":"sample"}))])).await;
    let agent = id(&d.lead().await);
    d.ok("agents.update", json!({"id":agent,"autonomy":"autonomous"})).await;
    let chat = d.chat().await;
    let run = text(&d.say(&chat, "Start").await, "run_id");
    eventually("the simulated call began", || d.world.sent.load(std::sync::atomic::Ordering::SeqCst) == 1)
        .await;
    let calls = || d.ok("runs.calls", json!({"id":run}));
    let call = id(&calls().await[0]);
    d.ok("runs.stop", json!({"id":run})).await;
    assert_eq!(calls().await[0]["state"], "lost");
    // Drain the provider's cancellation. Its local "Stopped" error cannot
    // settle the send as failed, even if it arrived after the first read.
    let d = d.restart().await;
    let calls = || d.ok("runs.calls", json!({"id":run}));
    let pending = calls().await;
    assert_eq!(pending[0]["state"], "lost", "{pending}");
    assert!(pending[0]["output"].is_null());
    // A host result can still settle the original call. It cannot reopen the run.
    d.k.db()
        .write(|tx| {
            tx.execute(
                "UPDATE run_calls SET output=? WHERE id=?",
                [json!({"confirmed":true}).to_string(), call.clone()],
            )?;
            tx.advance::<CallMachine>(&call, CallEvent::Finish, None)?;
            Ok(())
        })
        .unwrap();
    let saved = calls().await;
    assert_eq!(saved[0]["state"], "done");
    assert_eq!(saved[0]["output"]["confirmed"], true);
    assert_eq!(d.run(&run).await["state"], "stopped");
    assert_eq!(d.brain.seen().len(), 1);
}
