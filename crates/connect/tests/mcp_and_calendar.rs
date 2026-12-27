//! An MCP server over stdio (a small Python fixture), with cautious effects until the owner
//! classifies tools, and the built-in calendar with no account at all.

mod common;

use chausar_kernel::{Code, Effect, testkit};
use common::*;
use serde_json::json;

#[tokio::test(flavor = "multi_thread")]
async fn mcp_tools_are_discovered_and_unknown_ones_count_as_sending() {
    let k = kernel(None).await;
    let ctx = testkit::owner(&k);
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/mcp_server.py");
    let s = ctx.call("mcp.add", json!({ "name": "notes", "transport": { "kind": "stdio", "command": "python3", "args": [script], "env": { "NOTES_TOKEN": "t0ken" } } })).await.unwrap();
    let id = s["id"].as_str().unwrap().to_string();
    assert!(!s.to_string().contains("t0ken"), "env values stay in the vault: {s}");
    let t = ctx.call("mcp.test", json!({ "id": id })).await.unwrap();
    assert_eq!(t["state"], "ready", "{t}");
    let agent = testkit::agent(&k, "agent_n");
    // A server's own read-only hint is a claim, not proof: still cautious until the owner says.
    assert_eq!(agent.tool("mcp.notes.lookup").await.unwrap().effect, Effect::Send);
    ctx.call("mcp.classify", json!({ "id": id, "tool": "mcp.notes.lookup", "effect": "fetch" }))
        .await
        .unwrap();
    assert_eq!(agent.tool("mcp.notes.lookup").await.unwrap().effect, Effect::Fetch);
    assert_eq!(
        agent.tool("mcp.notes.post_note").await.unwrap().effect,
        Effect::Send,
        "unknown counts as sending"
    );
    let r = agent.call("mcp.notes.lookup", json!({ "word": "dosa" })).await.unwrap();
    assert!(r.to_string().contains("lookup:{\\\"word\\\": \\\"dosa\\\"}"), "{r}");
    let e = agent.call("mcp.notes.post_note", json!({ "text": "hi" })).await.unwrap_err();
    assert_eq!(e.code, Code::ApprovalRequired, "{e:?}");
    ctx.call("mcp.classify", json!({ "id": id, "tool": "mcp.notes.post_note", "effect": "write" }))
        .await
        .unwrap();
    assert_eq!(agent.tool("mcp.notes.post_note").await.unwrap().effect, Effect::Write);
    let res = ctx.call("mcp.read_resource", json!({ "id": id, "uri": "memo://one" })).await.unwrap();
    assert!(res.to_string().contains("first memo"), "{res}");
    let p = ctx
        .call("mcp.get_prompt", json!({ "id": id, "name": "greet", "arguments": { "who": "Asha" } }))
        .await
        .unwrap();
    assert!(p.to_string().contains("Hello Asha"), "{p}");
    ctx.call("mcp.remove", json!({ "id": id })).await.unwrap();
    assert!(agent.tool("mcp.notes.lookup").await.is_err());
    for op in ["mcp.test", "mcp.resources", "mcp.sign_in", "mcp.output"] {
        assert_eq!(ctx.call(op, json!({"id": id})).await.unwrap_err().code, Code::NotFound, "{op}");
    }
    assert_eq!(
        ctx.call("mcp.set_enabled", json!({"id": id, "enabled": true})).await.unwrap_err().code,
        Code::NotFound
    );
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_local_calendar_books_finds_free_time_moves_and_cancels() {
    let k = kernel(None).await;
    let ctx = testkit::owner(&k);
    let h = 3_600_000;
    let s = testkit::START; // Monday 10:00 in Kolkata.
    let a = ctx
        .call(
            "calendar.book",
            json!({ "title": "Fitting", "start_at": s + h, "duration_minutes": 60, "key": "f1" }),
        )
        .await
        .unwrap();
    let e = ctx
        .call(
            "calendar.book",
            json!({ "title": "Clash", "start_at": s + h + 30 * 60_000, "duration_minutes": 30, "key": "f2" }),
        )
        .await
        .unwrap_err();
    assert_eq!(e.code, Code::Conflict);
    let free = ctx
        .call(
            "calendar.free",
            json!({ "from": s, "to": s + 8 * h, "duration_minutes": 60, "buffer_minutes": 15 }),
        )
        .await
        .unwrap();
    let starts: Vec<i64> = free.as_array().unwrap().iter().map(|x| x["start_at"].as_i64().unwrap()).collect();
    assert_eq!(starts[0], s + 2 * h + 15 * 60_000, "10:00 to 10:45 is too short; next is 12:15");
    assert!(
        !starts.iter().any(|t| *t > s && *t < s + 2 * h + 15 * 60_000),
        "busy 11:00-12:00 with a buffer: {starts:?}"
    );
    assert!(starts.iter().all(|t| *t + h <= s + 8 * h), "within 18:00");
    let m = ctx.call("calendar.move", json!({ "id": a["id"], "start_at": s + 5 * h })).await.unwrap();
    assert_eq!(m["end_at"], s + 6 * h);
    let c = ctx.call("calendar.cancel", json!({ "id": a["id"] })).await.unwrap();
    assert_eq!(c["state"], "cancelled");
    let evs = ctx.call("calendar.events", json!({ "from": s, "to": s + 10 * h })).await.unwrap();
    assert!(evs.as_array().unwrap().is_empty());
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn directory_search_cannot_be_triggered_by_an_agent_or_workflow() {
    use chausar_kernel::{Actor, Autonomy, Reach};
    let k = kernel(None).await;
    let ws = testkit::first_workspace(&k);
    for level in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        let by = Actor::Workflow {
            workflow_id: "wfl_1".into(),
            run_id: "run_1".into(),
            step: None,
            reach: Some(Reach { autonomy: level, agents: vec!["agent_n".into()], tools: None, author: None }),
        };
        for actor in [k.ctx(by, Some(&ws)), testkit::agent(&k, "agent_n")] {
            let err = actor.call("mcp.directory", json!({"query":""})).await.unwrap_err();
            assert!(matches!(err.code, Code::NotFound | Code::Denied), "{err:?}");
        }
    }
    assert_eq!(
        testkit::owner(&k).call("mcp.directory", json!({"query":""})).await.unwrap_err().code,
        Code::InvalidInput
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_tool_allowance_covers_only_the_reviewed_installation_and_agent() {
    let k = kernel(None).await;
    let ctx = testkit::owner(&k);
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/mcp_server.py");
    let config = json!({"name":"desk","transport":{"kind":"stdio","command":"python3","args":[script]}});
    let name = "mcp.desk.post_note";
    let first = ctx.call("mcp.add", config.clone()).await.unwrap();
    let id = &first["id"];
    let tool_id = |listing: &serde_json::Value| {
        listing["tools"].as_array().unwrap().iter().find(|t| t["tool"] == name).unwrap()["access_id"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let first_scope = tool_id(&ctx.call("mcp.test", json!({"id":id})).await.unwrap());
    let agent = testkit::agent(&k, "a");
    let other = testkit::agent(&k, "b");
    let input = json!({"text":"sample"});
    ctx.call("permissions.save",json!({"policy":{"title":"One tool","rule":"allow","scope":{"tools":[name],"effects":["send"],"agent_ids":["a"],"object_ids":[first_scope]}}})).await.unwrap();
    assert_eq!(tool_id(&ctx.call("mcp.test", json!({"id":id})).await.unwrap()), first_scope);
    agent.call(name, input.clone()).await.unwrap();
    assert_eq!(other.call(name, input.clone()).await.unwrap_err().code, Code::ApprovalRequired);
    ctx.call("mcp.remove", json!({"id":id})).await.unwrap();
    let new = ctx.call("mcp.add", config).await.unwrap();
    assert_ne!(tool_id(&ctx.call("mcp.test", json!({"id":new["id"]})).await.unwrap()), first_scope);
    assert_eq!(agent.call(name, json!({"text":"second"})).await.unwrap_err().code, Code::ApprovalRequired);
    k.shutdown().await;
}
