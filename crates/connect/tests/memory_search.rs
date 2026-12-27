mod common;
use chausar_kernel::{Actor, Autonomy, Reach, Role, testkit};
use common::*;
use serde_json::json;

#[tokio::test(flavor = "multi_thread")]
async fn search_requires_a_reviewed_read_and_the_exact_memory_account() {
    let k = kernel(None).await;
    let ctx = testkit::owner(&k);
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/notes_search.py");
    let s = ctx
        .call(
            "mcp.add",
            json!({"name":"notes","transport":{"kind":"stdio","command":"python3","args":[path]}}),
        )
        .await
        .unwrap();
    let id = &s["id"];
    let server = ctx.call("mcp.test", json!({"id":id})).await.unwrap();
    for tool in server["tools"].as_array().unwrap() {
        let key = if tool["name"] == "recall" { "bank_id" } else { "user_id" };
        let mut args = json!({"server_id":id,"tool":tool["tool"],"access_id":tool["access_id"],"query":"Class timing",(key):"teaching"});
        let op = "mcp.memory_search";
        assert!(ctx.call(op, args.clone()).await.is_err());
        ctx.call("mcp.classify", json!({"id":id,"tool":tool["tool"],"effect":"fetch"})).await.unwrap();
        if tool["name"] == "delete_memory" {
            assert!(ctx.call(op, args.clone()).await.is_err());
            continue;
        }
        let data = ctx.call(op, args.clone()).await.unwrap();
        assert_eq!(data["untrusted"], true);
        assert!(data["text"].as_str().unwrap().contains("Evening lessons"));
        for field in ["access_id", "server_id", key, "query"] {
            let mut bad = args.clone();
            bad[field] = json!("");
            assert!(ctx.call(op, bad).await.is_err(), "{field}");
        }
        let member =
            k.ctx(Actor::Person { device_id: "team".into(), role: Role::Member }, ctx.workspace().ok());
        assert!(member.call(op, args.clone()).await.is_err());
        for level in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
            let by = Actor::Workflow {
                workflow_id: "wfl_1".into(),
                run_id: "run_1".into(),
                step: None,
                reach: Some(Reach {
                    autonomy: level,
                    agents: vec!["agent_n".into()],
                    tools: None,
                    author: None,
                }),
            };
            for actor in [k.ctx(by, ctx.workspace().ok()), testkit::agent(&k, "agent_n")] {
                assert!(actor.call(op, args.clone()).await.is_err());
            }
        }
        ctx.call("mcp.classify", json!({"id":id,"tool":tool["tool"],"effect":"send"})).await.unwrap();
        assert!(ctx.call(op, args.clone()).await.is_err());
        args["history"] = json!("unreviewed");
        assert!(ctx.call(op, args).await.is_err());
    }
    k.shutdown().await;
}
