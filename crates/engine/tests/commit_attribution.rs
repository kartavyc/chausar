//! Real operation, queue, tool scope and provider-session boundaries. The model never runs Git.
use chausar_agents::Agents;
use chausar_files::FilesModule;
use chausar_kernel::{Actor, Clock, Code, Ctx, Home, Role, testkit};
use chausar_providers::testkit::{Scripted, Seen, Step, answer, module};
use serde_json::{Value, json};
use std::sync::Arc;

const GET: &str = "agents.commit_attribution";
const SET: &str = "agents.set_commit_attribution";
const CREDIT: &str = "Co-authored-by: Chausar <noreply@chausar.invalid>";

async fn open(home: Home, model: &Arc<Scripted>) -> Ctx {
    let k = testkit::open(
        home,
        Clock::manual(testkit::START),
        vec![Box::new(module(model.clone())), Box::new(Agents), Box::new(FilesModule::default())],
    );
    k.start().await.unwrap();
    testkit::owner(&k)
}

async fn call(c: &Ctx, op: &str, input: Value) -> Value {
    c.call(op, input).await.unwrap_or_else(|e| panic!("{op}: {e:?}"))
}

async fn change(c: &Ctx, target: Value, choice: &str) -> Value {
    let previous = call(c, GET, target).await;
    call(c, SET, json!({"previous":previous,"choice":choice})).await
}

async fn wait(c: &Ctx, sent: &Value) {
    let id = sent["run_id"].as_str().unwrap();
    testkit::eventually("agent finished", || {
        c.read(|db| Ok(db.prepare("SELECT 1 FROM runs WHERE id=? AND state='done'")?.exists([id])?)).unwrap()
    })
    .await;
}

async fn turn(c: &Ctx, model: &Scripted, chat: &Value) -> Seen {
    let sent = call(c, "messages.send", json!({"conversation_id":chat,"text":"Check the draft."})).await;
    wait(c, &sent).await;
    model.last().unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn changes_restart_only_sessions_that_would_retain_different_instructions() {
    let model = Scripted::replying(|_| vec![answer("Checked.")]);
    let c = open(testkit::temp_home(), &model).await;
    let agent = call(&c, "agents.create", json!({"name":"Editor"})).await;
    let target = json!({"agent_id":agent["id"]});
    let chat = call(&c, "conversations.create", json!({"agent_ids":[agent["id"]]})).await;
    let chat = &chat["id"];
    let plain = turn(&c, &model, chat).await;
    assert!(!plain.system.contains("Co-authored-by:"));
    change(&c, json!({}), "on").await;
    let credited = turn(&c, &model, chat).await;
    assert!(credited.session.is_none());
    assert_eq!(credited.system.matches(CREDIT).count(), 1);
    assert!(!credited.text().contains(CREDIT));
    assert_eq!(credited.tools, plain.tools);
    change(&c, target.clone(), "on").await;
    change(&c, json!({}), "off").await;
    let retained = turn(&c, &model, chat).await;
    assert!(retained.session.is_some());
    assert_eq!(retained.system, credited.system);

    // Changing the preference while a turn is in flight must not stamp the old prompt as current.
    model.then([Step::AwaitSteer, answer("Checked.")]);
    let sent = call(&c, "messages.send", json!({"conversation_id":chat,"text":"Review again."})).await;
    testkit::eventually("turn in progress", || model.seen().len() == 4).await;
    change(&c, target.clone(), "default").await;
    call(&c, "messages.send", json!({"conversation_id":chat,"text":"Only the title.","mode":"steer"})).await;
    wait(&c, &sent).await;
    let cleared = turn(&c, &model, chat).await;
    assert!(cleared.session.is_none());
    assert_eq!(cleared.system, plain.system);

    change(&c, json!({}), "on").await;
    change(&c, target.clone(), "off").await;
    let excluded = turn(&c, &model, chat).await;
    assert!(excluded.session.is_some());
    assert!(!excluded.system.contains(CREDIT));
    let peer = call(&c, "conversations.create", json!({})).await;
    assert!(turn(&c, &model, &peer["id"]).await.system.contains(CREDIT));
    change(&c, target, "default").await;
    for tools in [json!([]), json!(["files.read"]), json!(["files.git_commit"]), json!(["terminals.*"])] {
        call(&c, "agents.ask", json!({"agent_id":agent["id"],"prompt":"Check.","tools":tools})).await;
        let shown = model.last().unwrap().system.contains(CREDIT);
        assert_eq!(shown, tools == json!(["files.git_commit"]) || tools == json!(["terminals.*"]));
    }
    call(&c, "agents.update", json!({"id":agent["id"],"tools":["files.read"]})).await;
    assert!(!turn(&c, &model, chat).await.system.contains(CREDIT));
    call(&c, "agents.update", json!({"id":agent["id"],"tools":[],"autonomy":"suggest"})).await;
    assert!(!turn(&c, &model, chat).await.system.contains(CREDIT));
    c.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn private_server_preference_survives_restart_and_rejects_stale_or_foreign_edits() {
    let home = testkit::temp_home();
    let model = Scripted::new([]);
    let c = open(home.clone(), &model).await;
    let agent = call(&c, "agents.create", json!({"name":"Editor"})).await;
    let target = json!({"agent_id":agent["id"]});
    let server = call(&c, GET, json!({})).await;
    assert_eq!(server["choice"], "off");
    let previous = call(&c, GET, target.clone()).await;
    assert_eq!(previous["choice"], "default");
    let edit = json!({"previous":previous,"choice":"off"});
    for actor in [
        Actor::Person { device_id: "member".into(), role: Role::Member },
        Actor::Person { device_id: "reader".into(), role: Role::Viewer },
        Actor::Agent { agent_id: agent["id"].as_str().unwrap().into(), run_id: "test".into() },
        Actor::System { name: "fixture".into() },
    ] {
        let other = c.clone().with_actor(actor);
        assert!(other.call(GET, target.clone()).await.is_err());
        assert!(other.call(SET, edit.clone()).await.is_err());
    }
    assert!(c.call("settings.get", json!({"key":GET})).await.is_err());
    assert!(c.call("settings.set", json!({"key":GET,"value":true})).await.is_err());
    assert!(c.call(SET, json!({"previous":server,"choice":"default"})).await.is_err());
    assert!(c.call(SET, json!({"previous":server,"choice":"on","email":"x@example.invalid"})).await.is_err());
    assert!(
        c.call(SET, json!({"previous":{"choice":"off","default_on":false},"choice":"on"})).await.is_err()
    );
    let on = change(&c, json!({}), "on").await;
    assert_eq!(c.call(SET, edit).await.unwrap_err().code, Code::Conflict);
    assert_eq!(
        c.call(SET, json!({"previous":server,"choice":"off"})).await.unwrap_err().code,
        Code::Conflict
    );
    let exception = change(&c, target.clone(), "off").await;
    c.k.clock().advance(1);
    let other = call(&c, "workspaces.create", json!({"kind":"business","name":"Another shop"})).await;
    let there = c.k.ctx(Actor::Owner, other["id"].as_str());
    assert_eq!(call(&there, GET, json!({})).await, on);
    assert_eq!(there.call(GET, target.clone()).await.unwrap_err().code, Code::NotFound);
    let reset = json!({"previous":exception,"choice":"default"});
    assert!(there.call(SET, reset.clone()).await.is_err());
    drop(there);
    c.k.shutdown().await;
    drop(c);

    let c = open(home, &model).await;
    assert_eq!(call(&c, GET, target.clone()).await, exception);
    assert_eq!(call(&c, GET, json!({})).await, on);
    let lead = call(&c, "agents.lead", json!({})).await;
    let inherited = call(&c, GET, json!({"agent_id":lead["id"]})).await;
    assert_eq!(inherited["default_on"], true);
    assert_eq!(inherited["choice"], "default");
    call(&c, "agents.archive", json!({"id":agent["id"]})).await;
    assert!(c.call(SET, reset).await.is_err());
    assert!(model.seen().is_empty());
    c.k.shutdown().await;
}
