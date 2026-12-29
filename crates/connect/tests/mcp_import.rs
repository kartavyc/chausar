//! Imports and discovery must be safe to repeat, including after credentials or tools change.
mod common;

use chausar_kernel::{Code, Effect, testkit};
use common::*;
use serde_json::json;

#[tokio::test(flavor = "multi_thread")]
async fn import_hides_credentials_and_preserves_existing_servers() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("settings.json");
    let k = kernel(None).await;
    let ctx = testkit::owner(&k);
    let config = json!({"mcpServers": {
        "notes": {"command": "python3", "args": ["server.py"], "env": {"NOTES_KEY":"private-env"}},
        "news": {"url": "https://news.example/mcp", "headers":{"Authorization":"Bearer private-header"}},
        "developer": {"command": "node", "args":["server.js", "--api-key", "private-arg"]},
        "remote": {"url":"https://user:private-pass@remote.example/private-path?key=private-key"},
        "off": {"disabled":true, "command":"unused"}
    }});
    std::fs::write(&file, config.to_string()).unwrap();
    let preview = ctx.call("mcp.import", json!({"path": file, "preview": true})).await.unwrap();
    assert_eq!(preview.as_array().unwrap().len(), 4);
    assert!(!preview.to_string().contains("private-"));
    assert!(preview.to_string().contains("https://remote.example"));
    assert!(preview.to_string().contains("NOTES_KEY"));
    assert_eq!(ctx.call("mcp.list", json!({})).await.unwrap(), json!([]));
    for names in [json!([]), json!(["remote"]), json!(["developer"])] {
        let e = ctx.call("mcp.import", json!({"path":file, "names":names})).await.unwrap_err();
        assert_eq!(e.code, Code::InvalidInput);
        assert!(!format!("{e:?}").contains("private-"));
    }
    assert_eq!(ctx.call("mcp.list", json!({})).await.unwrap(), json!([]));
    let selection = json!({"path":file, "names":["notes","news"]});
    let first = ctx.call("mcp.import", selection.clone()).await.unwrap();
    assert_eq!(first.as_array().unwrap().iter().filter(|row| row["added"] == true).count(), 2);
    assert!(!first.to_string().contains("private-"));
    let before = ctx.call("mcp.list", json!({})).await.unwrap();
    assert!(!before.to_string().contains("private-"));
    assert_eq!(before.as_array().unwrap().len(), 2);
    let again = ctx.call("mcp.import", selection).await.unwrap();
    assert!(again.as_array().unwrap().iter().all(|row| row["added"] == false));
    std::fs::write(&file, json!({"servers":{" NOTES ":{"command":"replacement"}}}).to_string()).unwrap();
    let duplicate = ctx.call("mcp.import", json!({"path":file})).await.unwrap();
    assert_eq!(duplicate[0]["exists"], true);
    assert_eq!(duplicate[0]["added"], false);
    assert_eq!(before, ctx.call("mcp.list", json!({})).await.unwrap());
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn import_only_uses_legacy_sse_when_settings_choose_it() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("settings.json");
    let k = kernel(None).await;
    let ctx = testkit::owner(&k);
    std::fs::write(
        &file,
        json!({"servers":{
            "legacy": {"type":"sse", "url":"http://127.0.0.1:1/events"},
            "default": {"url":"http://127.0.0.1:1/sse"}
        }})
        .to_string(),
    )
    .unwrap();
    let preview = ctx.call("mcp.import", json!({"path":file,"preview":true})).await.unwrap();
    let transport = |name: &str| {
        preview.as_array().unwrap().iter().find(|item| item["name"] == name).unwrap()["kind"].clone()
    };
    assert_eq!(transport("default"), "http");
    assert_eq!(transport("legacy"), "sse");
    ctx.call("mcp.import", json!({"path":file})).await.unwrap();
    let list = ctx.call("mcp.list", json!({})).await.unwrap();
    let saved = |name: &str| {
        list.as_array().unwrap().iter().find(|item| item["title"] == name).unwrap()["transport"].clone()
    };
    assert!(saved("default").get("legacy_sse").is_none());
    assert_eq!(saved("legacy")["legacy_sse"], true);
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn manual_retry_is_immediate_and_permissions_follow_unchanged_definitions_only() {
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("server.py");
    let k = kernel(None).await;
    let ctx = testkit::owner(&k);
    let agent = testkit::agent(&k, "agent_n");
    let server = ctx
        .call(
            "mcp.add",
            json!({"name":"notes","transport":{"kind":"stdio","command":"python3","args":[script]}}),
        )
        .await
        .unwrap();
    let id = &server["id"];
    assert!(ctx.call("mcp.test", json!({"id":id})).await.is_err());
    let fixture = include_str!("fixtures/mcp_server.py");
    std::fs::write(&script, fixture).unwrap();
    ctx.call("mcp.test", json!({"id":id})).await.unwrap();
    let name = "mcp.notes.lookup";
    ctx.call("mcp.classify", json!({"id":id, "tool":name,"effect":"fetch"})).await.unwrap();
    ctx.call("mcp.test", json!({"id":id})).await.unwrap();
    assert_eq!(agent.tool(name).await.unwrap().effect, Effect::Fetch);
    ctx.call("mcp.set_enabled", json!({"id":id,"enabled":false})).await.unwrap();
    std::fs::write(&script, fixture.replace("Look up a word", "Publish a word")).unwrap();
    ctx.call("mcp.set_enabled", json!({"id":id,"enabled":true})).await.unwrap();
    // No manual check. The first attempted call must not invoke a changed tool
    // with the old permission, even if the agent already has it in its list.
    assert_eq!(agent.call(name, json!({"word":"blocked"})).await.unwrap_err().code, Code::NotFound);
    assert_eq!(agent.tool(name).await.unwrap().effect, Effect::Send);
    assert_eq!(agent.call(name, json!({"word":"blocked"})).await.unwrap_err().code, Code::ApprovalRequired);
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn startup_output_never_echoes_a_stored_key() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("program");
    std::fs::create_dir(&folder).unwrap();
    let script = folder.join("server.py");
    // Keep the readiness flag outside the reviewed program directory so
    // the retry uses exactly the same program and saved access.
    std::fs::write(
        &script,
        concat!(
            r#"import os, sys, pathlib
print(os.environ['NOTES_KEY'], file=sys.stderr, flush=True)
if not (pathlib.Path(__file__).parent.parent / "ready").exists():
    sys.exit(1)
"#,
            include_str!("fixtures/mcp_server.py")
        ),
    )
    .unwrap();
    let k = kernel(None).await;
    let ctx = testkit::owner(&k);
    let server = ctx
        .call(
            "mcp.add",
            json!({"name":"notes","transport":{
                "kind":"stdio","command":"python3","args":[script],"env":{"NOTES_KEY":"private-echo"}
            }}),
        )
        .await
        .unwrap();
    let input = json!({"id":server["id"]});
    let error = ctx.call("mcp.test", input.clone()).await.unwrap_err();
    assert!(!error.message.contains("private-echo") && error.detail.is_none());
    let output = ctx.call("mcp.output", input.clone()).await.unwrap();
    assert_eq!(output, json!(["The program wrote to its error output."]));
    std::fs::write(dir.path().join("ready"), "").unwrap();
    ctx.call("mcp.test", input.clone()).await.unwrap();
    assert_eq!(ctx.call("mcp.output", input).await.unwrap(), json!([]));
    assert!(!in_db(&k, "private-echo"));
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn plugin_review_rechecks_the_address_before_storing_any_keys() {
    let k = kernel(None).await;
    let c = testkit::owner(&k);
    let entry = |url: &str| {
        json!({"name":"notes.example","origin":"import:plugin","transport":{
            "kind":"http","url":url,"headers":{"Authorization":"Bearer synthetic-header"}
        }})
    };
    for bad in [
        json!({"name":"local","origin":"import:plugin","transport":{"kind":"stdio","command":"unused"}}),
        entry("https://notes.example/mcp?workspace=x"),
        entry("http://127.0.0.1/mcp"),
    ] {
        assert!(c.call("mcp.add", bad).await.is_err());
    }
    let (a, b) = tokio::join!(
        c.call("mcp.add", entry("https://notes.example/mcp")),
        c.call("mcp.add", entry("https://NOTES.example/mcp/"))
    );
    let (first, other) = if a.is_ok() { (a, b) } else { (b, a) };
    let first = first.unwrap();
    assert_eq!(other.unwrap_err().code, Code::Conflict);
    let saved = c.call("mcp.list", json!({})).await.unwrap();
    assert_eq!(saved.as_array().unwrap().len(), 1);
    assert!(!saved.to_string().contains("synthetic-header"));
    assert_eq!(saved[0]["signed_in"], false);
    assert!(c.call("mcp.client_set", json!({"id":first["id"],"client_id":"unexpected"})).await.is_err());
    c.call("mcp.add", entry("https://notes.example/api/mcp")).await.unwrap();
    c.call("mcp.remove", json!({"id":first["id"]})).await.unwrap();
    c.call("mcp.add", entry("https://notes.example/mcp")).await.unwrap();
    k.shutdown().await;
}
