//! Real workflow steps, separate agent conversations and durable timers. The
//! only provider is an in-process script, and time advances only in this test.
use chausar_agents::Agents;
use chausar_kernel::testkit::{self, START, eventually};
use chausar_kernel::{Actor, Code, Ctx, Error, HOUR};
use chausar_providers::testkit::{Scripted, Step, answer, call, module};
use chausar_workflows::Workflows;
use serde_json::{Value, json};
use std::sync::Arc;

async fn op(c: &Ctx, name: &str, input: Value) -> Value {
    c.call(name, input).await.unwrap_or_else(|e| panic!("{name}: {e:?}"))
}

async fn start(model: &Arc<Scripted>, paused: bool) -> (Ctx, Value, Value) {
    let k =
        testkit::kernel(vec![Box::new(module(model.clone())), Box::new(Agents), Box::new(Workflows)]).await;
    let c = testkit::owner(&k);
    let agent = op(&c, "agents.lead", json!({})).await;
    op(&c, "agents.create", json!({"name":"Nila"})).await;
    if paused {
        op(&c, "agents.pause", json!({"id":agent["id"]})).await;
    }
    let run = op(&c, "workflows.run", json!({"definition":{
        "nodes":[{"id":"begin","kind":"trigger","config":{"on":"manual"}},
                 {"id":"count","kind":"agent","config":{"agent_id":agent["id"],"prompt":"Count the seedlings."}}],
        "edges":[{"from":"begin","to":"count"}]
    }})).await;
    let id = run["id"].as_str().unwrap();
    eventually("workflow and its agent are both waiting", || {
        c.read(|db| {
            Ok(db
                .prepare(
                    "SELECT 1 FROM workflow_steps s JOIN runs r ON s.wait_key='agent_run:'||r.id
                        WHERE s.run_id=? AND s.state='waiting' AND r.state=?",
                )?
                .exists([id, if paused { "queued" } else { "waiting" }])?)
        })
        .unwrap()
    })
    .await;
    (c, agent["id"].clone(), json!({"id":id}))
}

fn limited(at: Option<i64>) -> Step {
    Step::Fail(Error::new(Code::RateLimited, "Private provider detail.").data(json!({"retry_at":at})))
}

#[tokio::test]
async fn another_turn_can_see_the_hold_without_starting_the_work_again() {
    let at = START + HOUR;
    let model = Scripted::new([limited(Some(at))]);
    let (c, agent, input) = start(&model, false).await;
    let work = model.seen()[0].run_id.clone();
    model.then([
        call("workflows.run_get", input.clone()),
        call("agents.list", json!({})),
        answer("Checked."),
    ]);
    // Roster details require an active turn in the owner's direct chat. An
    // unrestricted tool list alone does not grant a helper team access.
    let chat = op(&c, "conversations.create", json!({"agent_ids":[agent]})).await;
    let inspector =
        op(&c, "messages.send", json!({"conversation_id":chat["id"], "text":"Check progress."})).await;
    eventually("inspector read workflow and roster", || {
        model.last().is_some_and(|turn| turn.run_id == inspector["run_id"] && turn.results.len() == 2)
    })
    .await;
    let seen = model.last().unwrap();
    assert_ne!(seen.run_id, work);
    let original = op(&c, "runs.get", json!({"id":work})).await;
    let reader = op(&c, "runs.get", json!({"id":inspector["run_id"]})).await;
    assert_ne!(original["conversation_id"], reader["conversation_id"]);
    assert_eq!(seen.results.len(), 2);
    for result in &seen.results {
        let text = result.as_ref().unwrap().as_str().unwrap();
        assert!(
            text.contains("limit resets") && text.contains(&at.to_string()) && text.contains(&work),
            "{text}"
        );
        assert!(!text.contains("Private provider detail") && !text.contains("start again"));
    }

    let ctx =
        c.clone().with_actor(Actor::Agent { agent_id: agent.as_str().unwrap().into(), run_id: seen.run_id });
    let view = op(&ctx, "workflows.run_get", input.clone()).await;
    let w = &view["waits"][0];
    let step = op(&ctx, "workflows.step_get", json!({"id":w["step_id"]})).await;
    let list = op(&ctx, "workflows.runs", json!({})).await;
    let why = op(&ctx, "workflows.diagnose", input.clone()).await;
    assert_eq!(why["what"], w["because"]);
    assert_eq!(why["fixes"], json!([]));
    assert_eq!(w["kind"], "agent");
    assert!(w["asks"].is_null());
    for wait in [w, &step["wait"], &list["runs"][0]["waits"][0], &why["step"]["wait"]] {
        assert_eq!(wait["until"], at);
        assert_eq!(wait["reset_at"], at);
        assert_eq!(wait["because"], w["because"]);
    }
    assert_eq!(model.seen().len(), 2);
    assert!(
        c.read(|db| Ok(db
            .prepare(
                "SELECT 1 FROM workflow_steps WHERE id=? AND wait_until IS NULL
        AND json_extract(wait,'$.reset_at') IS NULL AND attempt=1"
            )?
            .exists([w["step_id"].as_str().unwrap()])?))
            .unwrap()
    );
    model.then([answer("Seven seedlings.")]);
    c.k.clock().advance(HOUR + 1);
    eventually("original workflow completes", || {
        c.read(|db| {
            Ok(db
                .prepare("SELECT 1 FROM workflow_runs WHERE id=? AND state='done'")?
                .exists([input["id"].as_str().unwrap()])?)
        })
        .unwrap()
    })
    .await;
    assert_eq!(model.seen().len(), 3);
    assert_eq!(model.last().unwrap().run_id, work);
    assert_eq!(op(&c, "workflows.run_get", input).await["waits"], json!([]));
    assert!(op(&c, "agents.list", json!({})).await[0].get("waiting").is_none());
    c.k.shutdown().await;
}

#[tokio::test]
async fn a_local_retry_is_not_a_reset_and_inspection_respects_the_reader() {
    let model = Scripted::new([limited(None)]);
    let (c, agent, input) = start(&model, false).await;
    let view = op(&c, "workflows.run_get", input.clone()).await;
    let wait = &view["waits"][0];
    assert!(wait["until"].as_i64().unwrap() > START);
    assert!(wait.get("reset_at").is_none());
    assert!(wait["because"].as_str().unwrap().contains("check again automatically"));
    let other = op(&c, "workspaces.create", json!({"kind":"business","name":"Fictional nursery"})).await;
    let there = c.k.ctx(Actor::Owner, other["id"].as_str());
    assert_eq!(there.call("workflows.run_get", input.clone()).await.unwrap_err().code, Code::NotFound);
    assert_eq!(
        there.call("workflows.step_get", json!({"id":wait["step_id"]})).await.unwrap_err().code,
        Code::NotFound
    );
    assert!(!op(&there, "agents.list", json!({})).await.to_string().contains(&model.seen()[0].run_id));

    for rule in ["limited tools", "ask", "deny"] {
        let tools = if rule == "limited tools" {
            json!(["agents.list", "workflows.run_get"])
        } else {
            op(
                &c,
                "permissions.save",
                json!({"policy":{"title":"Private work","rule":rule,
                "scope":{"tools":["runs.get"],"agent_ids":[agent]}}}),
            )
            .await;
            json!(["*"])
        };
        model.then([
            call("workflows.run_get", input.clone()),
            call("agents.list", json!({})),
            answer("Checked."),
        ]);
        op(&c, "agents.ask", json!({"agent_id":agent,"prompt":"Read progress.","tools":tools})).await;
        let seen = model.last().unwrap();
        assert_eq!(seen.results.len(), 2);
        for result in seen.results {
            let text = result.unwrap().to_string();
            assert!(
                !text.contains("reached its limit") && !text.contains(&wait["until"].to_string()),
                "{rule}: {text}"
            );
        }
    }
    assert_eq!(op(&c, "approvals.list", json!({"state":"pending"})).await, json!([]));
    assert_eq!(op(&c, "workflows.run_get", input).await["waits"][0], *wait);
    c.k.shutdown().await;
}

#[tokio::test]
async fn only_the_linked_delegation_can_explain_a_step() {
    let at = START + HOUR;
    let model = Scripted::new([
        call("tasks.delegate", json!({"agent":"Nila","title":"Private planting notes"})),
        answer("Waiting for the count."),
    ]);
    model.then([limited(Some(at))]);
    let (c, agent, input) = start(&model, false).await;
    eventually("delegated work reaches its provider limit", || {
        c.read(|db| {
            Ok(db
                .prepare("SELECT 1 FROM run_waits WHERE state='open' AND kind='provider' AND until=?")?
                .exists([at])?)
        })
        .unwrap()
    })
    .await;
    let parent = model.seen()[0].run_id.clone();
    let ctx = c.clone().with_actor(Actor::Agent { agent_id: agent.as_str().unwrap().into(), run_id: parent });
    let view = op(&ctx, "workflows.run_get", input.clone()).await;
    assert_eq!(view["waits"][0]["reset_at"], at, "{view}");
    assert!(!view.to_string().contains("Private planting notes"));
    // The waiting workflow can inspect its own step, but cannot browse the
    // rest of the team. The owner's roster still explains both linked waits.
    let restricted = op(&ctx, "agents.list", json!({})).await;
    assert_eq!(restricted.as_array().unwrap().len(), 1);
    assert_eq!(restricted[0]["id"], agent);
    assert!(restricted[0].get("waiting").is_none());
    let team = op(&c, "agents.list", json!({})).await;
    assert_eq!(team.as_array().unwrap().len(), 2);
    for member in team.as_array().unwrap() {
        assert_eq!(member["waiting"][0]["reset_at"], at);
    }
    op(
        &c,
        "permissions.save",
        json!({"policy":{"title":"Private tasks","rule":"deny",
        "scope":{"tools":["tasks.get"],"agent_ids":[agent]}}}),
    )
    .await;
    let hidden = op(&ctx, "workflows.run_get", input).await;
    assert!(hidden["waits"][0]["because"].as_str().unwrap().contains("another task"));
    assert!(!hidden.to_string().contains(&at.to_string()));
    assert_eq!(model.seen().len(), 2);
    c.k.shutdown().await;
}

#[tokio::test]
async fn queued_for_a_paused_agent_is_neither_a_provider_limit_nor_a_failure() {
    let model = Scripted::new([answer("Ready.")]);
    let (c, _, input) = start(&model, true).await;
    let view = op(&c, "workflows.run_get", input).await;
    let queued = &view["waits"][0];
    assert!(queued["because"].as_str().unwrap().contains("paused"));
    assert!(queued["until"].is_null() && queued["reset_at"].is_null());
    let team = op(&c, "agents.list", json!({})).await;
    assert_eq!(team[0]["activity"], "waiting");
    assert_eq!(team[0]["waiting"][0]["because"], queued["because"]);
    assert!(model.seen().is_empty());
    c.k.shutdown().await;
}

#[tokio::test]
async fn a_sign_in_has_no_deadline_and_the_owner_question_is_private() {
    let model = Scripted::new([Step::Fail(Error::new(Code::AuthRequired, "Sign in to Nursery AI."))]);
    let (c, agent, input) = start(&model, false).await;
    eventually("the step has the owner's question", || {
        c.read(|db| {
            Ok(db
                .prepare("SELECT 1 FROM workflow_steps WHERE run_id=? AND wait->>'$.asks' IS NOT NULL")?
                .exists([input["id"].as_str().unwrap()])?)
        })
        .unwrap()
    })
    .await;
    let view = op(&c, "workflows.run_get", input.clone()).await;
    assert_eq!(view["waits"][0]["asks"], "Sign in to Nursery AI.");
    assert!(view["waits"][0]["until"].is_null() && view["waits"][0]["reset_at"].is_null());
    let ctx = c.clone().with_actor(Actor::Agent {
        agent_id: agent.as_str().unwrap().into(),
        run_id: model.seen()[0].run_id.clone(),
    });
    let shown = op(&ctx, "workflows.run_get", input.clone()).await;
    assert!(shown["waits"][0]["asks"].as_str().unwrap().contains("AI access"));
    assert!(!shown.to_string().contains("Nursery AI"));
    op(
        &c,
        "permissions.save",
        json!({"policy":{"title":"Private work","rule":"deny",
        "scope":{"tools":["runs.get"],"agent_ids":[agent]}}}),
    )
    .await;
    let hidden = op(&ctx, "workflows.run_get", input).await;
    assert!(hidden["waits"][0]["asks"].is_null());
    assert!(!hidden.to_string().contains("AI access") && !hidden.to_string().contains("Nursery AI"));
    c.k.shutdown().await;
}
