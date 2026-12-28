//! Workflow event consumers share their inputs and outputs with the workspace.
use chausar_agents::{
    Agents,
    message::{self, MessageEvent, MessageState, NewMessage},
    types::{Part, Sender},
};
use chausar_kernel::hold::{self, Why};
use chausar_kernel::job::{self, JobState};
use chausar_kernel::{Actor, Ctx, Event, Kernel, NewJob, Role, rusqlite::params, testkit};
use chausar_providers::testkit::Scripted;
use serde_json::{Value, json};

async fn op(c: &Ctx, name: &str, input: Value) -> Value {
    c.call(name, input).await.unwrap_or_else(|e| panic!("{name}: {e:?}"))
}

fn id(v: &Value) -> &str {
    v["id"].as_str().unwrap()
}

async fn publish(c: &Ctx, title: &str, definition: Value) -> Value {
    let saved = op(c, "workflows.save", json!({"title":title,"definition":definition})).await;
    op(c, "workflows.publish", json!({"id":saved["id"]})).await;
    saved["id"].clone()
}

fn held_for_workflows(k: &Kernel, seq: i64) -> bool {
    k.db()
        .read(|c| {
            Ok(c.query_row(
                "SELECT EXISTS(SELECT 1 FROM held_events WHERE subscriber='workflows' AND seq=?)",
                [seq],
                |r| r.get(0),
            )?)
        })
        .unwrap()
}

fn deletion(k: &Kernel, after: i64, chat: &str) -> Event {
    k.db()
        .events_after(after, 200)
        .unwrap()
        .into_iter()
        .find(|e| e.topic == "conversations" && e.kind == "deleted" && e.entity_id == chat)
        .expect("conversation deletion")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn private_side_deletion_cannot_wake_or_start_a_shared_workflow() {
    let k = testkit::kernel(vec![
        Box::new(chausar_providers::testkit::module(Scripted::echo())),
        Box::new(Agents),
        Box::new(chausar_server::ServerModule::default()),
        Box::new(chausar_workflows::Workflows),
    ])
    .await;
    let owner = testkit::owner(&k);
    let ws = owner.workspace().unwrap();
    k.db().write(|tx| {
        tx.execute("UPDATE workspaces SET kind='business' WHERE id=?", [ws])?;
        for device in ["reader", "peer"] {
            tx.execute(
                "INSERT INTO devices(id,name,role,token_hash,created_at,workspaces) VALUES(?1,?1,'member',?1,0,?2)",
                params![device, json!([ws]).to_string()],
            )?;
        }
        Ok(())
    }).unwrap();
    let person =
        |device: &str| k.ctx(Actor::Person { device_id: device.into(), role: Role::Member }, Some(ws));
    let (reader, peer) = (person("reader"), person("peer"));
    let agent = op(&owner, "agents.lead", json!({})).await;
    for device in ["reader", "peer"] {
        op(
            &owner,
            "devices.set_agents",
            json!({"id":device,"workspace_id":ws,"agents":{(id(&agent)):"chat"}}),
        )
        .await;
    }
    let chat = op(&owner, "conversations.create", json!({"agent_ids":[id(&agent)]})).await;
    let source = owner
        .write(|tx| {
            message::insert(
                tx,
                NewMessage::new(ws, id(&chat), &Sender::Owner, vec![Part::text("Shared fixture message")]),
            )
        })
        .unwrap();
    let revision = op(&reader, "messages.get", json!({"id":source})).await["updated_at"].clone();
    let side = op(
        &reader,
        "conversations.open_message_side",
        json!({"id":id(&chat),"message_id":source,"expected_updated_at":revision,"agent_id":id(&agent),"title":"Private fixture"}),
    )
    .await;
    let transcript = owner
        .write(|tx| {
            message::insert(
                tx,
                NewMessage {
                    state: MessageState::Writing,
                    ..NewMessage::new(ws, id(&side), &Sender::Owner, vec![Part::text("Private transcript")])
                },
            )
        })
        .unwrap();
    let wait_for_deletion = publish(
        &owner,
        "Wait for a conversation deletion",
        json!({"nodes":[
            {"id":"start","kind":"trigger","config":{"on":"manual"}},
            {"id":"wait","kind":"wait","config":{"event":{"topic":"conversations","event":"deleted"}}},
            {"id":"end","kind":"end","config":{"result":"{{ nodes.wait.output.event.entity_id }}"}}
        ],"edges":[{"from":"start","to":"wait"},{"from":"wait","to":"end"}]}),
    )
    .await;
    let event_workflow = publish(
        &owner,
        "Start on a chat event",
        json!({"nodes":[
            {"id":"deleted","kind":"trigger","config":{"on":"event","topic":"conversations","event":"deleted"}},
            {"id":"message","kind":"trigger","config":{"on":"event","topic":"messages","event":"state"}},
            {"id":"end","kind":"end","config":{}}
        ],"edges":[{"from":"deleted","to":"end"},{"from":"message","to":"end"}]}),
    )
    .await;
    let run = op(&owner, "workflows.run", json!({"id":wait_for_deletion})).await;
    let start_id = event_workflow.as_str().unwrap();
    let trigger = k
        .db()
        .read(|c| {
            Ok(c.query_row(
                "SELECT id FROM workflow_triggers WHERE workflow_id=? AND node_id='deleted'",
                [start_id],
                |r| r.get::<_, String>(0),
            )?)
        })
        .unwrap();
    let wait_state = || {
        k.db()
            .read(|c| {
                Ok(c.query_row(
                    "SELECT state FROM workflow_steps WHERE run_id=? AND node_id='wait'",
                    [id(&run)],
                    |r| r.get::<_, String>(0),
                )?)
            })
            .ok()
    };
    testkit::eventually("the workflow to be waiting", || wait_state().as_deref() == Some("waiting")).await;

    // Keep the deletion in the event log until the subscriber can replay it.
    k.db().write(|tx| hold::put(tx, ws, Why::Arrived)).unwrap();
    let cursor = k.db().last_seq().unwrap();
    // This state event has only the message ID. The live message is gone by replay.
    assert!(owner.write(|tx| message::close(tx, &transcript, MessageEvent::Finish, None)).unwrap());
    let message_state = k
        .db()
        .events_after(cursor, 200)
        .unwrap()
        .into_iter()
        .find(|e| e.topic == "messages" && e.kind == "state" && e.entity_id == transcript)
        .expect("private message state");
    op(&owner, "messages.remove", json!({"id":source})).await;
    let private = deletion(&k, cursor, id(&side));
    let reader_binding = private.data["side_reader"].as_str().expect("a reader-bound deletion");
    let visible = |c: &Ctx| k.event_for(&c.actor, &k.theirs(&c.actor, Some(ws)).unwrap(), private.clone());
    assert!(visible(&reader).is_some());
    assert!(visible(&peer).is_none());
    testkit::eventually("the subscriber to hold the private deletion", || {
        held_for_workflows(&k, private.seq)
    })
    .await;

    // Simulate a trigger job already queued before the privacy rule was applied.
    let queued = k
        .db()
        .write(|tx| {
            let queued =
                tx.enqueue(NewJob::new(ws, "workflows.fire", json!({"id":trigger,"event":private})))?;
            hold::lift(tx, ws)?;
            Ok(queued)
        })
        .unwrap();
    testkit::eventually("the replay and the queued trigger to finish", || {
        !held_for_workflows(&k, private.seq)
            && k.db().read(|c| job::get(c, &queued)).is_ok_and(|job| job.state == JobState::Done)
    })
    .await;
    let waiting = op(&owner, "workflows.run_get", json!({"id":id(&run)})).await;
    assert_eq!(waiting["state"], "waiting");
    assert_eq!(waiting["waits"][0]["kind"], "event");
    assert!(!waiting.to_string().contains(reader_binding));
    let trigger_inputs = || {
        k.db()
            .read(|c| {
                let mut q = c.prepare("SELECT input FROM workflow_runs WHERE workflow_id=?")?;
                Ok(q.query_map([start_id], |r| r.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>()?)
            })
            .unwrap()
    };
    assert!(trigger_inputs().is_empty());
    let enqueued = k
        .db()
        .read(|c| {
            Ok(c.query_row(
                "SELECT EXISTS(SELECT 1 FROM jobs WHERE kind='workflows.fire' AND dedupe IS NOT NULL
                 AND json_extract(payload,'$.event.seq') IN (?,?))",
                [private.seq, message_state.seq],
                |r| r.get::<_, bool>(0),
            )?)
        })
        .unwrap();
    assert!(!enqueued);

    op(&owner, "conversations.remove", json!({"id":id(&chat)})).await;
    testkit::eventually("the shared deletion to wake the wait and start a run", || {
        wait_state().as_deref() == Some("done") && !trigger_inputs().is_empty()
    })
    .await;
    let finished = op(&owner, "workflows.run_get", json!({"id":id(&run)})).await;
    let step = finished["steps"].as_array().unwrap().iter().find(|s| s["node_id"] == "wait").unwrap();
    assert_eq!(step["output"]["event"]["entity_id"], id(&chat));
    assert!(!finished.to_string().contains(reader_binding));
    let inputs = trigger_inputs();
    assert_eq!(inputs.len(), 1);
    assert_eq!(serde_json::from_str::<Value>(&inputs[0]).unwrap()["entity_id"], id(&chat));
    k.shutdown().await;
}
