//! Call records from older builds can already contain a private notebook result.

mod common;

use chausar_agents::run::{self, RunEvent, RunKind, RunMachine, flow};
use chausar_kernel::{Actor, Code, Ctx, Role, new_id};
use chausar_providers::testkit::Scripted;
use common::{Desk, id, inside};
use rusqlite::params;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

const QUERY: &str = "fictional notebook lookup";
const NOTE: &str = "fictional notebook excerpt";

fn as_agent(agent: &str, run: &str) -> Actor {
    Actor::Agent { agent_id: agent.into(), run_id: run.into() }
}

fn new_run(owner: &Ctx, chat: &str, agent: &str, actor: &Actor, detach: bool) -> String {
    owner
        .write(|tx| {
            let mut run = flow::NewRun::new(chat, agent, RunKind::Chat, "Check the filing index", actor);
            if detach {
                run.parent_run_id = None;
            }
            flow::start(tx, owner.workspace()?, run)
        })
        .unwrap()
}

fn saved(owner: &Ctx, run: &str, name: &str, effect: &str, input: Value, output: Value) -> String {
    owner
        .write(|tx| {
            let id = new_id("call");
            let digest = hex::encode(Sha256::digest(format!("{name}\n{input}")));
            tx.execute(
                "INSERT INTO run_calls(id,workspace_id,run_id,turn,name,title,effect,idempotent,digest,input,output,replay,state,created_at,updated_at)
                 VALUES(?1,?2,?3,1,?4,?4,?5,0,?6,?7,?8,1,'done',?9,?9)",
                params![id, owner.workspace()?, run, name, effect, digest, input.to_string(), output.to_string(), tx.now],
            )?;
            Ok(id)
        })
        .unwrap()
}

fn recorded(history: &Value, id: &str) -> Value {
    history.as_array().unwrap().iter().find(|call| call["id"] == id).unwrap().clone()
}

fn assert_diagnostic(history: &Value, id: &str, tool: &str) {
    let call = recorded(history, id);
    assert_eq!(call["name"], tool);
    assert_eq!(call["state"], "done");
    assert_eq!(call["input"], json!({}));
    assert_eq!(call["output"], Value::Null);
    assert_eq!(call["approval_id"], Value::Null);
}

async fn history(reader: &Ctx, run: &str) -> Value {
    reader.call("runs.calls", json!({"id":run})).await.unwrap()
}

async fn page(reader: &Ctx, call: &str) -> chausar_kernel::Result<Value> {
    reader.call("runs.output", json!({"call_id":call,"offset":3})).await
}

#[tokio::test]
async fn saved_calls_keep_their_receipts_and_respect_the_notebook_audience() {
    let d = Desk::new(Scripted::echo()).await;
    let owner = d.owner();
    let agent = id(&d.lead().await);
    let other = d.agent("Editor").await;
    let direct = d.chat().await;
    let other_chat = id(&d.ok("conversations.create", json!({"agent_ids":[other]})).await);
    let group = id(&d.ok("conversations.create", json!({"kind":"group","agent_ids":[agent]})).await);
    let discussion = id(&d.ok("conversations.discuss", json!({"channel_id":group,"title":"Filing"})).await);

    let old = new_run(&owner, &direct, &agent, &Actor::Owner, false);
    let followup = new_run(&owner, &direct, &agent, &Actor::Owner, false);
    let member = Actor::Person { device_id: "peer".into(), role: Role::Member };
    let member_run = new_run(&owner, &direct, &agent, &member, false);
    let group_run = new_run(&owner, &group, &agent, &Actor::Owner, false);
    let discussion_run = new_run(&owner, &discussion, &agent, &Actor::Owner, false);
    let other_run = new_run(&owner, &other_chat, &other, &Actor::Owner, false);
    let starter = as_agent(&agent, &group_run);
    let delegated = new_run(&owner, &direct, &agent, &starter, false);
    let detached = new_run(&owner, &direct, &agent, &starter, true);

    let input = json!({"query":QUERY});
    let output = json!([{"agent_id":agent,"text":NOTE}]);
    let mem = saved(&owner, &old, "memory.search", "read", input.clone(), output.clone());
    let wrapper =
        saved(&owner, &old, "runs.calls", "read", json!({"id":other_run}), json!([{"output":output}]));
    let remainder = saved(&owner, &old, "runs.output", "read", json!({"call_id":mem}), json!({"text":NOTE}));
    let ordinary = saved(&owner, &old, "fixture.find", "read", json!({}), json!("Fictional index"));

    let owner_history = history(&owner, &old).await;
    let private = owner.clone().with_actor(as_agent(&agent, &followup));
    let private_history = history(&private, &old).await;
    for history in [&owner_history, &private_history] {
        assert_eq!(recorded(history, &mem)["input"], input);
        assert_eq!(recorded(history, &mem)["output"], output);
    }
    assert!(recorded(&owner_history, &wrapper)["output"].to_string().contains(NOTE));
    assert_diagnostic(&private_history, &wrapper, "runs.calls");
    assert_diagnostic(&private_history, &remainder, "runs.output");
    assert!(page(&private, &mem).await.unwrap()["text"].as_str().unwrap().contains(NOTE));
    assert_eq!(page(&private, &wrapper).await.unwrap_err().code, Code::NotFound);

    for actor in [
        member,
        Actor::Person { device_id: "viewer".into(), role: Role::Viewer },
        as_agent(&agent, &member_run),
        as_agent(&agent, &group_run),
        as_agent(&agent, &discussion_run),
        as_agent(&other, &other_run),
        as_agent(&agent, &delegated),
        as_agent(&agent, &detached),
    ] {
        let reader = owner.clone().with_actor(actor);
        let read = history(&reader, &old).await;
        assert_diagnostic(&read, &mem, "memory.search");
        assert_diagnostic(&read, &wrapper, "runs.calls");
        assert_diagnostic(&read, &remainder, "runs.output");
        assert_eq!(recorded(&read, &ordinary)["output"], "Fictional index");
    }
    for run in [&member_run, &delegated, &detached] {
        let reader = owner.clone().with_actor(as_agent(&agent, run));
        assert_eq!(page(&reader, &mem).await.unwrap_err().code, Code::NotFound);
        assert!(page(&reader, &ordinary).await.unwrap()["text"].as_str().unwrap().contains("tional index"));
    }
    for run in [&group_run, &discussion_run] {
        let call = saved(&owner, run, "memory.why", "read", json!({}), output.clone());
        let reader = owner.clone().with_actor(as_agent(&agent, run));
        assert_eq!(page(&reader, &call).await.unwrap_err().code, Code::NotFound);
        assert_diagnostic(&history(&reader, run).await, &call, "memory.why");
        assert_diagnostic(&history(&private, run).await, &call, "memory.why");
    }

    owner
        .write(|tx| {
            tx.execute(
                "UPDATE runs SET tools=? WHERE id=?",
                params![json!(["runs.calls", "runs.output"]).to_string(), followup],
            )?;
            Ok(())
        })
        .unwrap();
    assert_diagnostic(&history(&private, &old).await, &mem, "memory.search");
    assert_eq!(page(&private, &mem).await.unwrap_err().code, Code::NotFound);
}

#[tokio::test]
async fn replay_keeps_a_completed_memory_write_without_returning_its_payload() {
    use chausar_agents::run::{live::Live, write::Writer};
    use chausar_agents::toolbox::Toolbox;
    use chausar_providers::runtime::ToolHost;
    use std::sync::Arc;

    let d = Desk::new(Scripted::echo()).await;
    let owner = d.owner();
    let agent = id(&d.lead().await);
    let group = id(&d.ok("conversations.create", json!({"kind":"group","agent_ids":[agent]})).await);
    let run_id = new_run(&owner, &group, &agent, &Actor::Owner, false);
    let input = json!({"text":NOTE,"private":true});
    let original = saved(&owner, &run_id, "memory.save", "write", input.clone(), json!({"text":NOTE}));
    let ordinary_input = json!({"text":"Index entry"});
    let ordinary_output = json!({"noted":"Index entry"});
    saved(&owner, &run_id, "fixture.note", "write", ordinary_input.clone(), ordinary_output.clone());
    let (run, profile) = owner
        .write(|tx| {
            tx.advance::<RunMachine>(&run_id, RunEvent::Start, None)?;
            tx.execute("UPDATE runs SET turn=2,turn_open=1 WHERE id=?", [&run_id])?;
            Ok((run::get(tx, &run_id)?, chausar_agents::agent::get(tx, &agent)?))
        })
        .unwrap();
    let ctx = owner.clone().with_actor(as_agent(&agent, &run_id));
    let writer = Arc::new(Writer::new(&d.k, Arc::new(Live::default()), &run, Default::default()));
    let tools = Toolbox::new(ctx, profile, &run, Some(writer)).unwrap();

    assert_eq!(inside(&tools.call("memory.save", input).await.unwrap()), Value::Null);
    assert_eq!(inside(&tools.call("fixture.note", ordinary_input).await.unwrap()), ordinary_output);
    let records = history(&owner, &run_id).await;
    assert_eq!(records.as_array().unwrap().len(), 2, "{records}");
    assert_eq!(recorded(&records, &original)["output"], json!({"text":NOTE}));
}
