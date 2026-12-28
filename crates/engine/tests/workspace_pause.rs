//! Operator pauses are durable, scoped to one workspace and never a restore approval.
use chausar_agents::{Agents, run::live::Live};
use chausar_connect::{Inbound, connection, poll};
use chausar_kernel::hold::{self, Why};
use chausar_kernel::testkit::{self, eventually};
use chausar_kernel::{Actor, Clock, Code, Ctx, HOUR, NewEvent, Role};
use chausar_providers::testkit::{Scripted, Step, module};
use chausar_workflows::Workflows;
use serde_json::{Value, json};

const CHECK: &str = "workspaces.pause_status";
const SET: &str = "workspaces.set_paused";

async fn op(c: &Ctx, name: &str, input: Value) -> Value {
    c.call(name, input).await.unwrap_or_else(|err| panic!("{name}: {err:?}"))
}

async fn change(c: &Ctx, paused: bool) -> Value {
    let status = op(c, CHECK, json!({})).await;
    op(c, SET, json!({"paused": paused, "revision":status["revision"]})).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pause_stops_a_live_turn_freezes_its_queue_and_cancels_the_workflow() {
    let brain = Scripted::new([Step::Hang]);
    let k =
        testkit::kernel(vec![Box::new(module(brain.clone())), Box::new(Agents), Box::new(Workflows)]).await;
    let c = testkit::owner(&k);
    let other = op(&c, "workspaces.create", json!({"name":"Other studio","kind":"business"})).await;
    let neighbor = k.ctx(Actor::Owner, other["id"].as_str());
    let chat = op(&c, "conversations.create", json!({})).await;
    let request = json!({"conversation_id":chat["id"], "text":"Count the samples."});
    let active = op(&c, "messages.send", request.clone()).await;
    eventually("local model is working", || brain.last().is_some()).await;
    let queued =
        op(&c, "messages.send", json!({"conversation_id":chat["id"],"text":"Later","mode":"queue"})).await;
    assert_eq!(queued["delivery"], "queued");
    let workflow = json!({"definition":{
        "nodes":[{"id":"start","kind":"trigger","config":{"on":"manual"}},
                 {"id":"nap","kind":"wait","config":{"for":"3h"}}],
        "edges":[{"from":"start","to":"nap"}]
    }});
    let waiting = op(&c, "workflows.run", workflow.clone()).await;
    let paused = change(&c, true).await;
    assert_eq!(paused["hold"]["why"], "operator");
    assert_eq!(paused["inbound"], "refused");
    assert_eq!(paused["stopped_runs"], 2);
    assert_eq!(change(&c, true).await["stopped_runs"], 0);
    let live = k.ext::<Live>().unwrap();
    eventually("the provider turn has been cancelled", || live.driving().is_empty()).await;
    for (name, input) in [("messages.send", request), ("workflows.run", workflow.clone())] {
        assert_eq!(c.call(name, input).await.unwrap_err().code, Code::NotAllowedNow);
    }
    let elsewhere = op(&neighbor, "workflows.run", workflow).await;
    assert!(!k.is_held(neighbor.workspace().unwrap()));
    assert!(change(&c, false).await["hold"].is_null());
    assert_eq!(op(&c, "runs.get", json!({"id":active["run_id"]})).await["state"], "stopped");
    assert_eq!(op(&c, "workflows.run_get", json!({"id":waiting["id"]})).await["state"], "cancelled");
    assert_ne!(op(&neighbor, "workflows.run_get", json!({"id":elsewhere["id"]})).await["state"], "cancelled");
    let queue = op(&c, "messages.queue", json!({"conversation_id":chat["id"]})).await;
    assert_eq!(queue.as_array().unwrap().len(), 1);
    assert_eq!(queue[0]["state"], "after_stop");
    assert_eq!(brain.seen().len(), 1);
    k.shutdown().await;
}

#[tokio::test]
async fn admission_authority_is_current_and_a_restore_cannot_be_resumed() {
    let k = testkit::open(testkit::temp_home(), Clock::manual(testkit::START), chausar_engine::modules());
    let c = testkit::owner(&k);
    let ws = c.workspace().unwrap();
    let initial = op(&c, CHECK, json!({})).await;
    let input = json!({"revision":initial["revision"], "paused":true});
    for level in ["suggest", "prepare", "within_limits", "autonomous"] {
        let who = op(&c, "agents.create", json!({"name":level,"autonomy":level})).await;
        let agent = testkit::agent(&k, who["id"].as_str().unwrap());
        assert!(agent.call(SET, input.clone()).await.is_err());
    }
    for actor in [
        Actor::Person { device_id: "dev_member".into(), role: Role::Member },
        Actor::Person { device_id: "dev_reader".into(), role: Role::Viewer },
        Actor::system("test"),
        Actor::Workflow {
            workflow_id: "wf_sample".into(),
            run_id: "wfr_sample".into(),
            step: None,
            reach: None,
        },
    ] {
        let other = k.ctx(actor, Some(ws));
        assert!(other.call(CHECK, json!({})).await.is_err());
        assert!(other.call(SET, input.clone()).await.is_err());
    }
    assert!(!k.is_held(ws));
    c.write(|tx| {
        tx.execute("INSERT INTO devices(id,name,role,token_hash,created_at) VALUES('dev_pause','Tablet','owner','fictional',0)", [])?;
        Ok(())
    }).unwrap();
    let tablet = c.clone().with_device(Some("dev_pause"), true);
    let before = op(&tablet, CHECK, json!({})).await;
    c.write(|tx| {
        tx.execute("UPDATE devices SET revoked_at=1 WHERE id='dev_pause'", [])?;
        Ok(())
    })
    .unwrap();
    assert_eq!(
        tablet.call(SET, json!({"revision":before["revision"],"paused":true})).await.unwrap_err().code,
        Code::Denied
    );
    let first = change(&c, true).await;
    let wake = c.read(|db| k.waking(db, ws)).unwrap();
    assert!(k.wake("owner", ws, &wake.content, &hold::Keep::default()).is_err());
    change(&c, false).await;
    change(&c, true).await;
    let old = json!({"revision":first["revision"],"paused":false});
    assert_eq!(c.call(SET, old).await.unwrap_err().code, Code::Conflict);
    c.write(|tx| hold::put(tx, ws, Why::PutBack)).unwrap();
    for why in [Why::PutBack, Why::Arrived, Why::Leaving, Why::Left] {
        c.write(|tx| hold::put(tx, ws, why)).unwrap();
        let current = op(&c, CHECK, json!({})).await;
        for paused in [false, true] {
            assert_eq!(
                c.call(SET, json!({"revision":current["revision"],"paused":paused})).await.unwrap_err().code,
                Code::Conflict
            );
        }
        assert_eq!(c.read(|db| hold::get(db, ws)).unwrap().unwrap().why, why);
    }
}

#[tokio::test]
async fn refused_mail_leaves_no_cursor_or_message_and_missed_times_are_not_replayed() {
    let k = testkit::open(testkit::temp_home(), Clock::manual(testkit::START), chausar_engine::modules());
    let c = testkit::owner(&k);
    let ws = c.workspace().unwrap();
    let account = c.write(|tx| {
        tx.execute("INSERT INTO connections(id,workspace_id,connector,label,method,state,scopes,config,created_at,updated_at)
         VALUES('con_desk',?,'mail','Desk','password','ready','[]','{}',0,0)", [ws])?;
        connection::get(tx,ws,"con_desk")
    }).unwrap();
    let routine = op(
        &c,
        "routines.save",
        json!({"title":"Stock", "schedule":{"every":"1h"},
        "catch_up":"once", "do":{"prompt":"Count the samples."}}),
    )
    .await;
    change(&c, true).await;
    let mail = Inbound {
        from: "office@example.test".into(),
        external_id: "sample-5".into(),
        thread: "orders".into(),
        text: "Check an order".into(),
        sent_at: k.now(),
        ..Default::default()
    };
    let refused = poll::receive(&c, &account, &[mail], Some(&json!("next"))).unwrap_err();
    assert_eq!(refused.code, Code::NotAllowedNow);
    assert_eq!(refused.data.unwrap()["accepted"], false);
    k.clock().advance(3 * HOUR);
    change(&c, false).await;
    assert!(c.read(|db| connection::cursor(db, &account.id)).unwrap().is_none());
    assert!(
        !c.read(|db| Ok(db.prepare("SELECT 1 FROM inbox_seen WHERE workspace_id=?")?.exists([ws])?)).unwrap()
    );
    let current = op(&c, "routines.get", json!({"id":routine["id"]})).await;
    assert!(current["next_at"].as_i64().unwrap() > k.now());
    assert_eq!(current["last"]["outcome"], "missed");
}

#[derive(Clone, Default)]
struct Listener(std::sync::Arc<std::sync::Mutex<Vec<String>>>);

impl chausar_kernel::Module for Listener {
    fn name(&self) -> &'static str {
        "pause_test"
    }
    fn register(&self, setup: &mut chausar_kernel::Setup) {
        setup.subscribe("pause_test", &["orders"], self.clone());
        let calls = self.0.clone();
        setup.ops.add(
            chausar_kernel::Op::write("orders.edit", "Edit an order").owners_yes("Review this order."),
            move |_: Ctx, _: chausar_kernel::Empty| {
                let calls = calls.clone();
                async move {
                    calls.lock().unwrap().push("edited".into());
                    Ok(true)
                }
            },
        );
    }
}
#[async_trait::async_trait]
impl chausar_kernel::Subscriber for Listener {
    async fn on_event(
        &self,
        _: &chausar_kernel::Kernel,
        e: &chausar_kernel::Event,
    ) -> chausar_kernel::Result<()> {
        self.0.lock().unwrap().push(e.entity_id.clone());
        Ok(())
    }
}

#[tokio::test]
async fn a_subscriber_that_misses_the_whole_pause_never_sees_its_events() {
    let heard = Listener::default();
    let home = testkit::temp_home();
    let clock = Clock::manual(testkit::START);
    let k = testkit::open(home.clone(), clock.clone(), vec![Box::new(heard.clone())]);
    let c = testkit::owner(&k);
    let ws = c.workspace().unwrap();
    c.write(|tx| {
        tx.execute("INSERT INTO event_cursors(name,seq) VALUES('pause_test',0)", [])?;
        Ok(())
    })
    .unwrap();
    change(&c, true).await;
    c.write(|tx| tx.emit(NewEvent::new(ws, "orders", "created", "during", json!({})))).unwrap();
    k.shutdown().await;
    let reopened = testkit::open(home, clock, vec![Box::new(heard.clone())]);
    let owner = testkit::owner(&reopened);
    assert_eq!(op(&owner, CHECK, json!({})).await["hold"]["why"], "operator");
    change(&owner, false).await;
    owner.write(|tx| tx.emit(NewEvent::new(ws, "orders", "created", "after", json!({})))).unwrap();
    reopened.start().await.unwrap();
    eventually("subscriber caught up", || !heard.0.lock().unwrap().is_empty()).await;
    assert_eq!(*heard.0.lock().unwrap(), ["after"]);
    reopened.shutdown().await;
}

#[tokio::test]
async fn a_queued_yes_cannot_dispatch_after_an_operator_pause() {
    let listener = Listener::default();
    let k =
        testkit::open(testkit::temp_home(), Clock::manual(testkit::START), vec![Box::new(listener.clone())]);
    let c = testkit::owner(&k);
    let agent = testkit::agent(&k, "agt_sample");
    let asked = agent.call("orders.edit", json!({})).await.unwrap_err();
    assert_eq!(asked.code, Code::ApprovalRequired);
    let request = asked.data.unwrap()["approval_id"].as_str().unwrap().to_owned();
    let yes = json!({"id": request, "seen": testkit::seen(&request), "approve": true});
    change(&c, true).await;
    assert_eq!(c.call("approvals.answer", yes.clone()).await.unwrap_err().code, Code::NotAllowedNow);
    change(&c, false).await;
    assert_eq!(op(&c, "approvals.answer", yes).await["state"], "approved");
    change(&c, true).await;
    change(&c, false).await;
    k.start().await.unwrap();
    eventually("the old approval was refused", || {
        c.read(|db| {
            Ok(chausar_kernel::approval::get(db, &request)?.state
                == chausar_kernel::approval::ApprovalState::Failed)
        })
        .unwrap()
    })
    .await;
    assert!(listener.0.lock().unwrap().is_empty());
    k.shutdown().await;
}
