//! Only the provider is scripted. Both the running workflow and agents.ask use
//! the real kernel, including policy, the turn journal and the workflow queue.
use chausar_agents::Agents;
use chausar_kernel::Ctx;
use chausar_kernel::testkit::{self, eventually};
use chausar_providers::testkit::{Scripted, Step, answer, data, module};
use chausar_workflows::Workflows;
use serde_json::{Value, json};

async fn op(c: &Ctx, name: &str, input: Value) -> Value {
    c.call(name, input).await.unwrap_or_else(|e| panic!("{name}: {e:?}"))
}

async fn count(kind: &str, first: Step, second: Step, approval: bool, problem: &str) -> Value {
    let model = Scripted::new([first]);
    // A third call would turn a failure into an apparent success.
    model.then([second]).then([data(json!({"seedlings": 99}))]);
    let k =
        testkit::kernel(vec![Box::new(module(model.clone())), Box::new(Agents), Box::new(Workflows)]).await;
    let c = testkit::owner(&k);
    if approval {
        op(
            &c,
            "permissions.save",
            json!({"policy":{
                "title":"Review each question","rule":"ask","scope":{"tools":["agents.ask"]}
            }}),
        )
        .await;
    }
    let run = op(
        &c,
        "workflows.run",
        json!({"definition":{
            "nodes":[
                {"id":"start","kind":"trigger","config":{"on":"manual"}},
                {"id":"count","kind":kind,"retry":{"attempts":4,"delay_secs":1},"config":{
                    "prompt":"Count the seedlings.",
                    "answer":[{"id":"seedlings","kind":"integer","required":true}]
                }},
                {"id":"end","kind":"end","config":{"result":"{{ nodes.count.output.data.seedlings }}"}}
            ],
            "edges":[{"from":"start","to":"count"},{"from":"count","to":"end"}]
        }}),
    )
    .await;
    let id = run["id"].as_str().unwrap();
    if approval {
        eventually("approval before any provider turn", || {
            c.read(|db| {
                Ok(db
                    .prepare("SELECT 1 FROM workflow_steps WHERE run_id=? AND wait_kind='approval'")?
                    .exists([id])?)
            })
            .unwrap()
        })
        .await;
        assert!(model.seen().is_empty());
        let pending = op(&c, "approvals.list", json!({"state":"pending"})).await;
        assert_eq!(pending[0]["tool"], "agents.ask");
        let request = &pending[0]["id"];
        op(&c, "approvals.answer", json!({"id":request,"seen":testkit::seen(request),"approve":true})).await;
    }
    // A retry timer is a failure too. Do not leave a test hanging on the manual clock.
    eventually("workflow finishes or incorrectly schedules another attempt", || {
        c.read(|db| {
            Ok(db
                .prepare(
                    "SELECT 1 FROM workflow_runs WHERE id=?1 AND (state IN ('done','failed')
                OR EXISTS (SELECT 1 FROM workflow_steps WHERE run_id=?1 AND wait_kind='retry'))",
                )?
                .exists([id])?)
        })
        .unwrap()
    })
    .await;
    let result = op(&c, "workflows.run_get", json!({"id":id})).await;
    assert_eq!(result["waits"], json!([]), "{result}");
    let seen = model.seen();
    assert_eq!(seen.len(), 2, "{kind}: {result}");
    assert_eq!(result["cost_micros"], 100, "{result}");
    assert_eq!(seen[0].run_id, seen[1].run_id);
    assert!(seen[1].text().contains(problem), "{}", seen[1].text());
    for turn in &seen {
        assert_eq!(
            turn.output_schema,
            Some(json!({
                "type":"object","properties":{"seedlings":{"type":"integer"}},
                "required":["seedlings"],"additionalProperties":false
            }))
        );
        if kind == "model" {
            assert!(turn.tools.is_empty() && !turn.own_tools && !turn.had_mcp);
        }
    }
    let work = op(&c, "runs.get", json!({"id":seen[0].run_id})).await;
    assert_eq!(work["state"], result["state"]);
    assert_eq!(work["used"]["turns"], 2);
    assert_eq!(work["actor"]["run_id"], id);
    if approval {
        let requests = op(&c, "approvals.list", json!({})).await;
        assert_eq!(requests.as_array().unwrap().len(), 1);
        assert_eq!(requests[0]["state"], "done");
    }
    k.shutdown().await;
    result
}

#[tokio::test]
async fn two_invalid_integers_stop_before_a_valid_third_reply() {
    for kind in ["agent", "model"] {
        let result = count(
            kind,
            data(json!({"seedlings":"many"})),
            data(json!({"seedlings":"private words"})),
            kind == "model",
            "seedlings must be integer",
        )
        .await;
        assert_eq!(result["state"], "failed", "{result}");
        assert_eq!(result["error"]["node_id"], "count");
        assert_eq!(result["error"]["code"], "invalid_input");
        assert!(result["error"]["recovery"].is_string());
        assert!(result["output"].is_null());
        assert!(!result.to_string().contains("private words"));
    }
}

#[tokio::test]
async fn one_correction_supplies_a_typed_value_to_the_next_step() {
    for kind in ["agent", "model"] {
        let result = count(
            kind,
            data(json!({"seedlings":1.25})),
            data(json!({"seedlings":7})),
            kind == "agent",
            "seedlings must be integer",
        )
        .await;
        assert_eq!(result["state"], "done", "{result}");
        assert_eq!(result["output"], 7);
    }
}

#[tokio::test]
async fn schema_form_and_empty_answer_errors_share_one_correction() {
    // JSON Schema accepts this integer but a workflow integer must fit in i64.
    let large = || data(json!({"seedlings":u64::MAX}));
    let wrong = || data(json!({"seedlings":false}));
    let corrected =
        count("model", large(), data(json!({"seedlings":4})), false, "needs a whole number").await;
    assert_eq!(corrected["output"], 4);
    for (first, second, why) in [
        (wrong(), large(), "seedlings must be integer"),
        (large(), wrong(), "needs a whole number"),
        (answer(""), wrong(), "no JSON"),
        (wrong(), answer(""), "seedlings must be integer"),
    ] {
        let result = count("model", first, second, false, why).await;
        assert_eq!(result["state"], "failed", "{result}");
        assert_eq!(result["error"]["code"], "invalid_input");
    }
}

#[tokio::test]
async fn a_direct_question_keeps_its_own_correction_limit() {
    let model = Scripted::new([answer("wrong")]);
    model.then([answer("still wrong")]).then([data(json!({"seedlings":7}))]);
    let k =
        testkit::kernel(vec![Box::new(module(model.clone())), Box::new(Agents), Box::new(Workflows)]).await;
    let c = testkit::owner(&k);
    let result = op(&c, "agents.ask", json!({
        "prompt":"Count the seedlings.",
        "output_schema":{"type":"object","properties":{"seedlings":{"type":"integer"}},"required":["seedlings"]}
    })).await;
    assert_eq!(result["data"]["seedlings"], 7);
    assert_eq!(model.seen().len(), 3);
    k.shutdown().await;
}
