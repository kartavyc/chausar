//! Run real local MCP children that exit or stay silent during initialization.
mod common;

use chausar_kernel::{Actor, Autonomy, Code, Reach, Role, testkit};
use common::*;
use serde_json::json;
use std::time::Duration;

#[tokio::test(flavor = "multi_thread")]
async fn a_failed_child_leaves_only_bounded_owner_diagnostics() {
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("early_exit.py");
    std::fs::write(
        &script,
        r#"import os, sys
sys.stdin.readline()
sys.stderr.buffer.write(b"\xff" + b"x" * 4086 + b"ModuleNotFoundError: fictitious_package\n")
sys.stderr.buffer.write(b"Check https://example.invalid/login?code=synthetic-login-code\n")
sys.stderr.buffer.write(os.environ["MCP_SAMPLE_KEY"].encode().hex().encode() + b"\n")
sys.stderr.buffer.write(b"\x1b[31mEACCES: --flag sample-command-argument\x1b[0m\n")
sys.stderr.buffer.write(b"z" * (128 * 1024))
sys.stderr.buffer.flush()
"#,
    )
    .unwrap();
    let k = kernel(None).await;
    let ctx = testkit::owner(&k);
    let ws = ctx.workspace().unwrap();
    let s = ctx
        .call(
            "mcp.add",
            json!({
                "name": "Fixture",
                "transport": {
                    "kind": "stdio", "command": "python3", "args": [script, "sample-command-argument"],
                    "env": {"MCP_SAMPLE_KEY": "fictional-probe-value"},
                },
            }),
        )
        .await
        .unwrap();
    let input = json!({"id":s["id"]});
    let since = k.db().last_seq().unwrap();
    assert_eq!(ctx.call("mcp.output", input.clone()).await.unwrap(), json!([]));
    let untouched = ctx.call("mcp.list", json!({})).await.unwrap();
    assert_eq!(untouched[0]["state"], "added", "reading diagnostics must not start the child");
    let error = ctx.call("mcp.test", input.clone()).await.unwrap_err();
    assert_eq!(error.code, Code::Unavailable);
    assert!(error.data.is_none() && error.detail.is_none());
    let list = ctx.call("mcp.list", json!({})).await.unwrap();
    assert_eq!(list[0]["state"], "failed");
    assert_eq!(list[0]["last_error"], error.message);
    let output = ctx.call("mcp.output", input.clone()).await.unwrap();
    assert_eq!(
        output,
        json!(["The program reported a missing dependency.", "The program reported a permission problem.",])
    );
    let events = k.db().events_after(since, 100).unwrap();
    assert!(events.iter().any(|event| event.kind == "startup_failed"
        && json!(event.entity_id) == s["id"]
        && event.data == json!({})));
    for needle in ["synthetic-login-code", "fictitious_package", "66696374696f6e616c2d70726f62652d76616c7565"]
    {
        assert!(!in_db(&k, needle), "persisted {needle}");
    }

    for role in [Role::Member, Role::Viewer] {
        let member = k.ctx(Actor::Person { device_id: "fixture-device".into(), role }, Some(ws));
        assert_eq!(member.call("mcp.output", input.clone()).await.unwrap_err().code, Code::Denied);
        let list = member.call("mcp.list", json!({})).await.unwrap();
        assert_eq!(list[0]["state"], "failed");
        assert_eq!(list[0]["last_error"], json!(null));
    }
    for autonomy in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        let workflow = Actor::Workflow {
            workflow_id: "wfl_fixture".into(),
            run_id: "run_fixture".into(),
            step: None,
            reach: Some(Reach { autonomy, agents: vec!["fixture".into()], tools: None, author: None }),
        };
        for actor in [
            k.ctx(workflow, Some(ws)),
            testkit::agent(&k, "fixture"),
            k.ctx(Actor::system("fixture"), Some(ws)),
        ] {
            let e = actor.call("mcp.output", input.clone()).await.unwrap_err();
            assert!(matches!(e.code, Code::Denied | Code::NotFound), "{e:?}");
        }
    }
    let other = k.ctx(Actor::Owner, Some("another-fixture-workspace"));
    assert_eq!(other.call("mcp.output", input.clone()).await.unwrap_err().code, Code::NotFound);
    ctx.call("mcp.set_enabled", json!({"id":s["id"],"enabled":false})).await.unwrap();
    assert_eq!(ctx.call("mcp.output", input.clone()).await.unwrap_err().code, Code::NotAllowedNow);
    ctx.call("mcp.set_enabled", json!({"id":s["id"],"enabled":true})).await.unwrap();
    assert_eq!(ctx.call("mcp.output", input.clone()).await.unwrap(), json!([]));
    ctx.call("mcp.remove", input.clone()).await.unwrap();
    assert_eq!(ctx.call("mcp.output", input).await.unwrap_err().code, Code::NotFound);
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_silent_child_times_out_and_an_explicit_retry_recovers() {
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("silent.py");
    std::fs::write(
        &script,
        r#"import sys
for message in sys.stdin:
    print("PermissionError: /private/fixture-memo", file=sys.stderr, flush=True)
"#,
    )
    .unwrap();
    let k = kernel(None).await;
    let ctx = testkit::owner(&k);
    let s = ctx
        .call(
            "mcp.add",
            json!({
                "name":"Silent fixture","transport":{"kind":"stdio","command":"python3","args":[script]}
            }),
        )
        .await
        .unwrap();
    let input = json!({"id":s["id"]});
    let error = tokio::time::timeout(Duration::from_secs(40), ctx.call("mcp.test", input.clone()))
        .await
        .expect("a silent process must not hold the check open")
        .unwrap_err();
    assert_eq!(error.code, Code::Timeout);
    assert!(error.message.contains("MCP startup request"));
    assert_eq!(
        ctx.call("mcp.output", input.clone()).await.unwrap(),
        json!(["The program reported a permission problem."])
    );
    std::fs::write(&script, include_str!("fixtures/mcp_server.py")).unwrap();
    let recovered = ctx.call("mcp.test", input.clone()).await.unwrap();
    assert_eq!(recovered["state"], "ready");
    assert_eq!(recovered["last_error"], json!(null));
    assert_eq!(recovered["tools"].as_array().unwrap().len(), 2);
    assert_eq!(ctx.call("mcp.output", input).await.unwrap(), json!([]));
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn startup_hints_do_not_include_output_from_a_process_that_became_ready() {
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("late_failure.py");
    let fixture = include_str!("fixtures/mcp_server.py")
        .replace("for line in sys.stdin:", "checks = 0\nfor line in sys.stdin:")
        .replace(
            "    elif m == \"tools/list\":\n",
            r#"    elif m == "tools/list":
        checks += 1
        print("EACCES: unrelated fixture output", file=sys.stderr, flush=True)
        if checks > 1:
            sys.stdout.write(json.dumps({"jsonrpc": "2.0", "id": id, "error": {"code": -32603, "message": "fixture detail"}}) + "\n")
            sys.stdout.flush()
            continue
"#,
        );
    std::fs::write(&script, fixture).unwrap();
    let k = kernel(None).await;
    let ctx = testkit::owner(&k);
    let added = ctx
        .call(
            "mcp.add",
            json!({"name":"Late failure fixture","transport":{"kind":"stdio","command":"python3","args":[script]}}),
        )
        .await
        .unwrap();
    let input = json!({"id":added["id"]});
    assert_eq!(ctx.call("mcp.test", input.clone()).await.unwrap()["state"], "ready");
    assert_eq!(ctx.call("mcp.output", input.clone()).await.unwrap(), json!([]));
    let error = ctx.call("mcp.test", input.clone()).await.unwrap_err();
    assert_eq!(error.message, "The tool server connected but could not list its tools.");
    assert_eq!(ctx.call("mcp.output", input.clone()).await.unwrap(), json!([]));
    assert_eq!(ctx.call("mcp.test", input).await.unwrap()["state"], "ready");
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_older_failure_record_does_not_resurface_raw_output() {
    let k = kernel(None).await;
    let ctx = testkit::owner(&k);
    let added = ctx
        .call(
            "mcp.add",
            json!({
                "name":"Legacy fixture","transport":{"kind":"stdio","command":"fixture-missing-program"}
            }),
        )
        .await
        .unwrap();
    let id = added["id"].as_str().unwrap();
    let input = json!({"id":id});
    let error = ctx.call("mcp.test", input.clone()).await.unwrap_err();
    assert_eq!(error.code, Code::Missing);
    assert_eq!(error.data, Some(json!({"need":"program"})));
    assert!(!error.message.contains("fixture-missing-program"));
    k.db()
        .write(|tx| {
            tx.execute(
                "UPDATE mcp_servers SET last_error=? WHERE id=?",
                ["Could not start \"fixture-missing-program\".\nsecret-output", id],
            )?;
            Ok(())
        })
        .unwrap();
    let list = ctx.call("mcp.list", json!({})).await.unwrap();
    assert_eq!(list[0]["last_error"], "The tool server failed its last check.");
    assert_eq!(ctx.call("mcp.output", input).await.unwrap(), json!([]));
    k.shutdown().await;
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_non_executable_program_is_not_missing_and_never_runs_until_fixed() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let program = dir.path().join("fixture");
    std::fs::write(&program, concat!("#!/usr/bin/env python3\n", include_str!("fixtures/mcp_server.py")))
        .unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o600)).unwrap();
    let k = kernel(None).await;
    let ctx = testkit::owner(&k);
    let server = ctx
        .call(
            "mcp.add",
            json!({
                "name":"Local fixture","transport":{"kind":"stdio","command":program}
            }),
        )
        .await
        .unwrap();
    let input = json!({"id":server["id"]});
    let e = ctx.call("mcp.test", input.clone()).await.unwrap_err();
    assert_eq!(e.message, "This computer denied permission to start the tool server.");
    assert!(e.detail.is_none() && e.data.is_none());
    assert_eq!(ctx.call("mcp.list", json!({})).await.unwrap()[0]["last_error"], e.message);
    assert_eq!(ctx.call("mcp.output", input.clone()).await.unwrap(), json!([]));
    assert_eq!(std::fs::metadata(&program).unwrap().permissions().mode() & 0o111, 0);
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(ctx.call("mcp.test", input).await.unwrap()["state"], "ready");
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_silent_listing_is_distinct_from_an_empty_listing_and_preserves_the_selection() {
    let dir = tempfile::tempdir().unwrap();
    let program = dir.path().join("listing.py");
    let fixture = include_str!("fixtures/mcp_server.py")
        .replace("    elif m == \"tools/list\":\n", "    elif m == \"tools/list\":\n        continue\n");
    std::fs::write(&program, fixture).unwrap();
    let k = kernel(None).await;
    let ctx = testkit::owner(&k);
    let s = ctx
        .call(
            "mcp.add",
            json!({
                "name":"Quiet tools","transport":{"kind":"stdio","command":"python3","args":[program]}
            }),
        )
        .await
        .unwrap();
    let input = json!({"id":s["id"]});
    let selected = ctx.call("mcp.select_tools", json!({"id":s["id"],"tools":[]})).await.unwrap();
    let error = tokio::time::timeout(Duration::from_secs(45), ctx.call("mcp.test", input.clone()))
        .await
        .unwrap()
        .unwrap_err();
    assert_eq!(error.code, Code::Timeout);
    assert_eq!(error.message, "The tool server connected but did not list its tools in time.");
    assert_eq!(
        ctx.call("mcp.output", input.clone()).await.unwrap(),
        json!(["The program produced no error output during startup."])
    );
    let fixture = include_str!("fixtures/mcp_server.py")
        .replace("for line in sys.stdin:", "checks = 0\nfor line in sys.stdin:")
        .replace(
            "    elif m == \"tools/list\":\n",
            r#"    elif m == "tools/list":
        checks += 1
        if checks == 1:
            reply(id, {"tools": []})
            continue
"#,
        );
    std::fs::write(&program, fixture).unwrap();
    let empty = ctx.call("mcp.test", input.clone()).await.unwrap();
    assert_eq!(empty["state"], "ready");
    assert!(empty["last_error"].is_null());
    assert_eq!(empty["tools"], json!([]));
    assert!(empty.get("withheld").is_none());
    assert_eq!(ctx.call("mcp.output", input.clone()).await.unwrap(), json!([]));
    let listed = ctx.call("mcp.test", input).await.unwrap();
    assert_eq!(listed["tools"], json!([]));
    assert_eq!(listed["withheld"].as_array().unwrap().len(), 2);
    assert_eq!(listed["selection"], selected["selection"]);
    k.shutdown().await;
}
