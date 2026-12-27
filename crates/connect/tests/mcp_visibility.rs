//! MCP Apps visibility is independent of the owner's effect classification.
mod common;
use chausar_kernel::{Effect, testkit};
use common::*;
use serde_json::json;

#[tokio::test(flavor = "multi_thread")]
async fn only_tools_visible_to_models_can_be_classified_discovered_and_called() {
    let k = kernel(None).await;
    let ctx = testkit::owner(&k);
    let agent = testkit::agent(&k, "agent_n");
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/mcp_app.py");
    let added = ctx
        .call(
            "mcp.add",
            json!({"name":"Recruit","transport":{"kind":"stdio","command":"python3","args":[script]}}),
        )
        .await
        .unwrap();
    let id = added["id"].as_str().unwrap();
    let checked = ctx.call("mcp.test", json!({"id":id})).await.unwrap();
    let tools = checked["tools"].as_array().unwrap();
    let names: Vec<_> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["jobs", "check", "basic", "job_detail"]);
    assert_eq!(tools[3]["tool"], "mcp.recruit.job_detail_2");
    for name in ["apply", "bad", "empty", "custom", "job_detail"] {
        let tool = format!("mcp.recruit.{name}");
        assert!(agent.tool(&tool).await.is_err());
        assert!(ctx.call("mcp.classify", json!({"id":id,"tool":tool,"effect":"read"})).await.is_err());
        assert!(ctx.call(&tool, json!({})).await.is_err());
    }
    let jobs = "mcp.recruit.jobs";
    ctx.call("mcp.classify", json!({"id":id,"tool":jobs,"effect":"read"})).await.unwrap();
    let result = agent.call(jobs, json!({})).await.unwrap();
    assert_eq!(result["structured"]["jobs"][0]["Company"], "Pine Studio");
    assert!(!result.to_string().contains("UI_ONLY_FIELD"));

    // The older cache contained both public and private tools without a
    // visibility check. None should appear until the same server is verified.
    let mut old = tools.clone();
    let mut private = old[0].clone();
    private["name"] = json!("apply");
    private["tool"] = json!("mcp.recruit.apply");
    old.push(private);
    k.db()
        .write(|tx| {
            tx.execute(
                "UPDATE mcp_servers SET tools=? WHERE id=?",
                chausar_kernel::rusqlite::params![serde_json::to_string(&old)?, id],
            )?;
            Ok(())
        })
        .unwrap();
    let cached = ctx.call("mcp.list", json!({})).await.unwrap();
    assert_eq!(cached[0]["tools"], json!([]));
    assert!(agent.tool("mcp.recruit.apply").await.is_err());
    assert_eq!(agent.tool(jobs).await.unwrap().effect, Effect::Read);
    let refreshed = ctx.call("mcp.list", json!({})).await.unwrap();
    assert_eq!(refreshed[0]["tools"][0]["access_id"], tools[0]["access_id"]);

    // The live fixture changes an allowed operation to app-only without
    // restarting its process. This must retire the original allowance too.
    let check = "mcp.recruit.check";
    ctx.call("mcp.classify", json!({"id":id,"tool":check,"effect":"read"})).await.unwrap();
    ctx.call(check, json!({})).await.unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(4), async {
        loop {
            let status = ctx.call("mcp.list", json!({})).await.unwrap();
            if status[0]["tools"] == json!([]) {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    assert!(agent.tool(jobs).await.is_err());
    assert!(ctx.call(jobs, json!({})).await.is_err());
    assert!(
        ctx.call("mcp.list", json!({})).await.unwrap()[0]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["name"] == "basic")
    );
    k.shutdown().await;
}
