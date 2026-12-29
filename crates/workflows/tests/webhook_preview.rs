mod common;

use chausar_kernel::{Actor, Autonomy, Code, Role, testkit};
use common::Bench;
use serde_json::json;

const PREVIEW: &str = "routines.webhook_preview";

#[tokio::test]
async fn checking_examples_is_for_the_owner_only_and_needs_no_listener() {
    let b = Bench::new().await;
    let request = json!({"example":r#"{"sample":"fictional"}"#,"only":[]});
    assert_eq!(b.op(PREVIEW, request.clone()).await, json!({"status":"match"}));
    for role in [Role::Viewer, Role::Member] {
        let person = b.owner().with_actor(Actor::Person { role, device_id: "phone".into() });
        assert_eq!(person.call(PREVIEW, request.clone()).await.unwrap_err().code, Code::Denied);
    }
    let agent = testkit::agent(&b.k, "agt_x");
    let workflow = b.owner().with_actor(Actor::Workflow {
        workflow_id: "wfl_demo".into(),
        run_id: "run_demo".into(),
        step: None,
        reach: None,
    });
    for level in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        b.w.levels.lock().unwrap().insert("agt_x".into(), level);
        for ctx in [&agent, &workflow] {
            assert_eq!(ctx.call(PREVIEW, request.clone()).await.unwrap_err().code, Code::Denied);
            assert_eq!(
                ctx.call("tools.call", json!({"name":PREVIEW,"input":request})).await.unwrap_err().code,
                Code::Denied
            );
        }
    }
    assert!(b.sql("SELECT id FROM workflow_runs").is_empty());
    assert!(b.sql("SELECT key FROM workflow_fires").is_empty());
    assert!(b.sql("SELECT id FROM approvals").is_empty());
    assert!(b.w.asked.lock().unwrap().is_empty());
}

#[tokio::test]
async fn invalid_filters_and_broken_json_never_match_or_echo_the_example() {
    let b = Bench::new().await;
    for only in [
        json!([{"path":"/lead/~","equals":1}]),
        json!([{"path":"/lead/~2","equals":1}]),
        json!([{"path":"lead..age","equals":"3"}]),
        json!([{"path":"lead.age","equals":"3"},{"path":"/lead/age","equals":3}]),
        json!([{"path":"/lead","equals":true},{"path":"lead.age","equals":"3"}]),
        json!([{"path":"/lead/age","equals":null},{"path":"lead","equals":"x"}]),
        json!([{"path":"/lead","equals":{}}]),
        json!([{"path":"lead","equals":9007199254740992_u64}]),
        json!([{"path":"lead","equals":" "}]),
        json!([{"path":"lead","equals":"x".repeat(513)}]),
        json!([{"path":"x".repeat(257),"equals":"x"}]),
        json!((0..17).map(|i| json!({"path":i.to_string(),"equals":i})).collect::<Vec<_>>()),
    ] {
        assert_eq!(
            b.op(PREVIEW, json!({"only":only,"example":"{}"})).await,
            json!({"status":"invalid_filters"})
        );
    }
    for rule in [json!({"path":"lead"}), json!({"path":"lead","equals":[]})] {
        assert!(b.owner().call(PREVIEW, json!({"only":[rule],"example":r#"{"lead":null}"#})).await.is_err());
    }
    assert_eq!(
        b.op(PREVIEW, json!({"only":[],"example":"fictional invalid JSON"})).await,
        json!({"status":"invalid_json"})
    );
    assert!(b.owner().call(PREVIEW, json!({"only":[],"example":" ".repeat(1024*1024+1)})).await.is_err());
    for (field, status) in [("items.0", "missing"), ("/items/0", "match"), ("/items/00", "missing")] {
        let input = json!({"only":[{"path":field,"equals":true}],"example":r#"{"items":[true]}"#});
        assert_eq!(b.op(PREVIEW, input).await["status"], status);
    }
    let example = r#"{"pull_request":{"number":42},"branch":true}"#;
    for (field, value, status) in [
        ("pull_request", json!("42"), "match"),
        ("/pull_request/number", json!(42), "match"),
        ("branch", json!(true), "different"),
        ("/branch", json!(true), "match"),
    ] {
        let input =
            json!({"check":"body_signature","only":[{"path":field,"equals":value}],"example":example});
        assert_eq!(b.op(PREVIEW, input).await["status"], status);
    }
}

#[tokio::test]
async fn drafts_keep_typed_rules_and_reject_stale_or_overlapping_edits() {
    use chausar_kernel::{Ctx, Empty, Module, Op, Setup};
    struct Team;
    impl Module for Team {
        fn name(&self) -> &'static str {
            "sample_team"
        }
        fn register(&self, s: &mut Setup) {
            s.ops.add(Op::read("agents.list", "List agents"), |_: Ctx, _: Empty| async {
                Ok(json!([{"id":"agt_demo"}]))
            });
        }
    }
    let world = std::sync::Arc::new(common::World::default());
    let mut modules = common::modules(&world, 0);
    modules.push(Box::new(Team));
    let k = testkit::kernel(modules).await;
    let owner = testkit::owner(&k);
    let save = "routines.webhook_draft";
    let only = json!([{"path":"type","equals":"enquiry.new"},{"path":"/units~1box","equals":2},
        {"path":"paid","equals":false},{"path":"data.previous","equals":null}]);
    let first = owner.call(save, json!({"agent_id":"agt_demo","title":"New enquiries","prompt":"Summarise the enquiry.","only":only})).await.unwrap();
    assert_eq!(first["draft"]["check"], "secret");
    assert_eq!(first["enabled"], false);
    assert_eq!(first["configured"], false);
    let mut edit = first["draft"].clone();
    edit["only"][3]["path"] = json!("/paid");
    assert_eq!(owner.call(save, edit.clone()).await.unwrap_err().code, Code::InvalidInput);
    edit["only"] = only.clone();
    edit["check"] = json!("signature");
    let saved = owner.call(save, edit.clone()).await.unwrap();
    assert_eq!(owner.call(save, edit).await.unwrap_err().code, Code::Conflict);
    let list = owner.call("routines.webhooks", json!({})).await.unwrap();
    assert_eq!(list[0], saved);
    assert_eq!(list[0]["draft"]["only"], only);
    assert_eq!(list[0]["path"], first["path"]);
    assert_eq!(list[0]["enabled"], false);
    assert_eq!(list[0]["configured"], false);
}
