//! Real message operations and tool dispatch with fictional devices and a scripted provider.
use chausar_kernel::{Actor, Code, Ctx, Role, new_id, rusqlite::params, testkit};
use chausar_providers::testkit::{Scripted, answer, call, module};
use serde_json::{Value, json};

async fn op(c: &Ctx, name: &str, input: Value) -> Value {
    c.call(name, input).await.unwrap_or_else(|e| panic!("{name}: {e:?}"))
}

const PRIVATE: &str = "mapleledger8162";
const POST: &str = "messages.post_to_team";

fn model_json(tool: &str, value: &Value) -> Value {
    let text = value.as_str().unwrap();
    let json = text.strip_prefix(&format!("<outside source=\"{tool}\">\n")).unwrap();
    serde_json::from_str(json.strip_suffix("\n</outside>").unwrap()).unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn shared_team_posts_stay_visible_to_people_and_out_of_model_reads() {
    let brain = Scripted::echo();
    let mut modules = chausar_engine::modules();
    modules.retain(|m| m.name() != "providers");
    modules.push(Box::new(module(brain.clone())));
    let k = testkit::kernel(modules).await;
    let local = testkit::owner(&k);
    let personal = local.workspace().unwrap();
    let room = op(&local, "workspaces.create", json!({"name":"Fixture team","kind":"business"})).await;
    let ws = room["id"].as_str().unwrap();
    let owner = k.ctx(Actor::Owner, Some(ws));
    let reader = |workspace: &str, grant: &str| {
        let device_id = new_id("dev");
        owner
            .write(|tx| {
                tx.execute(
                    "INSERT INTO devices(id,name,role,token_hash,created_at,workspaces)
                     VALUES(?1,'Fixture device','member',?1,0,?2)",
                    params![device_id, json!([grant]).to_string()],
                )?;
                Ok(())
            })
            .unwrap();
        k.ctx(Actor::Person { device_id, role: Role::Member }, Some(workspace))
    };
    let member = reader(ws, ws);
    let outsider = reader(personal, personal);
    let bot = op(&owner, "agents.create", json!({"name":"Fern"})).await;
    let team = json!([bot["id"]]);
    let chat = op(
        &owner,
        "conversations.create",
        json!({"title":"Fixture channel","agent_ids":team,"kind":"group"}),
    )
    .await;
    let chat_id = &chat["id"];
    let room_input = json!({"conversation_id":chat_id});
    let query = json!({"query":PRIVATE});
    let revision =
        op(&owner, "people.audiences", json!({"for_post":true})).await[0]["review"]["revision"].clone();
    let post = |request_id: &str, text: String| {
        json!({
            "conversation_id":chat_id, "text":text, "request_id":request_id,
            "expected_agents":team, "expected_access":revision
        })
    };
    let draft = post("1aa3542a-18cb-48bb-ac74-fb0633fdbf1a", format!("@Fern {PRIVATE}"));
    assert!(outsider.call(POST, draft.clone()).await.is_err());
    let first = op(&member, POST, draft).await;
    let get = json!({"id":first["id"]});
    let mut reply = post("55ad81d0-8b13-47d8-8d5f-c2ad97b96bbf", "Fictional human follow-up".into());
    reply["reply_to"] = first["id"].clone();
    reply["expected_reply_updated_at"] = first["updated_at"].clone();
    let second = op(&owner, POST, reply).await;
    assert_eq!(first["sender"]["kind"], "person");
    assert_eq!(second["sender"]["kind"], "owner");
    assert!(first["run_id"].is_null() && second["run_id"].is_null());
    for human in [&owner, &member] {
        assert_eq!(op(human, "messages.get", get.clone()).await["parts"], first["parts"]);
        let hits = op(human, "messages.search", query.clone()).await;
        assert_eq!(hits[0]["message_id"], first["id"]);
        assert!(hits[0]["snippet"].as_str().unwrap().contains(PRIVATE));
        let rows = op(human, "messages.list", room_input.clone()).await;
        assert_eq!(rows[0]["id"], second["id"]);
        assert_eq!(rows[0]["reply_to"], first["id"]);
    }
    assert_eq!(outsider.call("messages.get", get.clone()).await.unwrap_err().code, Code::NotFound);
    assert_eq!(op(&outsider, "messages.search", query.clone()).await, json!([]));
    let outside_view = k.ctx(outsider.actor.clone(), Some(ws));
    assert_eq!(
        outside_view.call("messages.list", room_input.clone()).await.unwrap_err().code,
        Code::NotFound
    );
    let catch = op(&member, "conversations.catch_up", json!({"id":chat_id})).await;
    assert_eq!(catch["total"], 1);
    assert_eq!(catch["points"][0]["id"], second["id"]);
    assert_eq!(catch["points"][0]["team_post"], true);
    assert_eq!(op(&owner, "runs.list", json!({})).await, json!([]));
    assert!(brain.seen().is_empty());

    // Even a workflow with the owner's full reach keeps workflow authority.
    let flow = k.ctx(
        Actor::Workflow {
            workflow_id: new_id("wf"),
            run_id: new_id("wr"),
            step: Some("read".into()),
            reach: None,
        },
        Some(ws),
    );
    assert_eq!(op(&flow, "messages.search", query.clone()).await, json!([]));
    assert_eq!(op(&flow, "messages.list", room_input.clone()).await, json!([]));
    assert_eq!(op(&flow, "conversations.get", json!({"id":chat_id})).await["preview"], "");
    let channels = op(&flow, "conversations.list", json!({})).await;
    let listed = channels.as_array().unwrap().iter().find(|row| &row["id"] == chat_id).unwrap();
    assert_eq!(listed["preview"], "");
    assert_eq!(flow.call("messages.get", get.clone()).await.unwrap_err().code, Code::NotFound);
    assert_eq!(flow.call("messages.sources", get.clone()).await.unwrap_err().code, Code::NotFound);
    let workflow = op(
        &owner,
        "workflows.run",
        json!({"definition":{
            "nodes":[
                {"id":"start","kind":"trigger","config":{"on":"manual"}},
                {"id":"find","kind":"tool","config":{"tool":"messages.search","input":query}},
                {"id":"finish","kind":"end","config":{"result":"{{ nodes.find.output }}"}}
            ],
            "edges":[{"from":"start","to":"find"},{"from":"find","to":"finish"}]
        }}),
    )
    .await;
    let workflow_id = workflow["id"].as_str().unwrap();
    testkit::eventually("the workflow's message search", || {
        owner
            .read(|db| {
                Ok(db
                    .prepare_cached("SELECT 1 FROM workflow_runs WHERE id=? AND state IN ('done','failed')")?
                    .exists([workflow_id])?)
            })
            .unwrap()
    })
    .await;
    let workflow = op(&owner, "workflows.run_get", json!({"id":workflow_id})).await;
    assert_eq!(workflow["state"], "done", "{workflow}");
    assert_eq!(workflow["output"], json!([]));
    assert!(brain.seen().is_empty());

    let request = "Read the ordinary juniperwindow286 message";
    brain.then([
        call("messages.search", query),
        call("tools.call", json!({"name":"messages.get","input":get})),
        call("tools.call", json!({"name":"messages.list","input":room_input})),
        call("messages.search", json!({"query":"juniperwindow286"})),
        answer("Fixture answer"),
    ]);
    let sent = op(
        &owner,
        "messages.send",
        json!({"conversation_id":chat_id,"to":team,"text":request,"reply_to":first["id"]}),
    )
    .await;
    let run = sent["run_id"].as_str().unwrap();
    testkit::eventually("the requested model turn and its tool results", || {
        owner
            .read(|db| {
                Ok(db.prepare_cached("SELECT 1 FROM runs WHERE id=? AND state='done'")?.exists([run])?)
            })
            .unwrap()
    })
    .await;
    let seen = brain.seen();
    assert_eq!(seen.len(), 1, "{seen:?}");
    let turn = &seen[0];
    let packet = format!("{:?} {:?}", turn.input, turn.history);
    assert!(packet.contains(request));
    assert!(!packet.contains(PRIVATE) && !packet.contains("Fictional human follow-up"), "{packet}");
    assert!(!packet.contains(first["id"].as_str().unwrap()), "{packet}");
    assert!(!packet.contains("The next message replies to this one"), "{packet}");
    let results = &turn.results;
    assert_eq!(results.len(), 4, "{results:?}");
    assert_eq!(model_json("messages.search", results[0].as_ref().unwrap()), json!([]));
    assert_eq!(results[1].as_ref().unwrap_err().code, Code::NotFound);
    let list = model_json("messages.list", results[2].as_ref().unwrap());
    let rows = list.as_array().unwrap();
    let ordinary = rows.iter().find(|row| row["id"] == sent["message_id"]).unwrap();
    assert!(ordinary["reply_to"].is_null());
    for row in rows {
        assert_ne!(row["id"], first["id"]);
        assert_ne!(row["id"], second["id"]);
    }
    let hits = model_json("messages.search", results[3].as_ref().unwrap());
    assert_eq!(hits[0]["message_id"], sent["message_id"]);
    let ordinary_id = json!({"id":sent["message_id"]});
    let agent =
        k.ctx(Actor::Agent { agent_id: bot["id"].as_str().unwrap().into(), run_id: run.into() }, Some(ws));
    assert!(op(&agent, "messages.get", ordinary_id.clone()).await["reply_to"].is_null());
    let original = op(&owner, "messages.get", ordinary_id).await;
    assert_eq!(original["reply_to"], first["id"]);
    k.shutdown().await;
}
