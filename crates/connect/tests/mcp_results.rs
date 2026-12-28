//! The normal MCP operation with a synthetic child and an unused loopback listener.

use chausar_files::{FilesModule, store::Store};
use chausar_kernel::{Code, Ctx, Kernel, testkit};
use serde_json::json;
use std::time::Duration;
use tokio::net::TcpListener;

async fn setup() -> (Kernel, Ctx, String, TcpListener) {
    let k = testkit::kernel(vec![
        Box::new(FilesModule::default()),
        Box::new(chausar_connect::Connect::default()),
    ])
    .await;
    let owner = testkit::owner(&k);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let uri = format!("http://{}/result.json", listener.local_addr().unwrap());
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/mcp_results.py");
    let server = owner
        .call(
            "mcp.add",
            json!({
                "name":"result", "transport":{"kind":"stdio","command":"python3","args":[script,uri]}
            }),
        )
        .await
        .unwrap();
    let id = server["id"].as_str().unwrap().to_string();
    owner.call("mcp.test", json!({"id":id})).await.unwrap();
    for tool in ["record", "change", "unchecked", "observed", "external", "cyclic", "unsupported"] {
        owner
            .call("mcp.classify", json!({"id":id,"tool":format!("mcp.result.{tool}"),"effect":"read"}))
            .await
            .unwrap();
    }
    (k, owner, id, listener)
}

async fn no_request(listener: TcpListener) {
    assert!(tokio::time::timeout(Duration::from_millis(50), listener.accept()).await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn only_matching_structured_results_are_read_and_schema_changes_take_effect() {
    let (k, owner, id, listener) = setup().await;
    let agent = testkit::agent(&k, "agent_results");
    let tool = "mcp.result.record";
    let valid = agent.call(tool, json!({})).await.unwrap();
    assert_eq!(valid["untrusted"], true);
    assert_eq!(valid["structured"], json!({"data":[7]}));
    for case in ["bad", "missing", "null", "large"] {
        let err = agent.call(tool, json!({"case":case})).await.unwrap_err();
        assert_eq!(err.code, Code::Unavailable);
        assert!(!serde_json::to_string(&err).unwrap().contains("OUTSIDE_BAD"));
    }
    let err = agent.call(tool, json!({"case":"error"})).await.unwrap_err();
    let data = err.data.unwrap();
    assert_eq!(data["output"], "Fixture refused");
    assert_eq!(data["untrusted"], true);
    assert!(!data.to_string().contains("iVBORw"));
    for name in ["external", "unsupported", "cyclic"] {
        let err = agent.call(&format!("mcp.result.{name}"), json!({})).await.unwrap_err();
        assert_eq!(err.code, Code::Unavailable);
    }
    let seen = agent.call("mcp.result.observed", json!({})).await.unwrap();
    assert!(!seen["structured"]["calls"].as_array().unwrap().contains(&json!("external")));
    assert!(!seen["structured"]["calls"].as_array().unwrap().contains(&json!("unsupported")));
    agent.call("mcp.result.change", json!({})).await.unwrap();
    tokio::time::timeout(Duration::from_secs(4), async {
        while owner.call("mcp.list", json!({})).await.unwrap()[0]["tools"] != json!([]) {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    let new = agent.call(tool, json!({"case":"new"})).await.unwrap();
    assert_eq!(new["structured"], json!({"data":["accepted"]}));
    assert_eq!(agent.call(tool, json!({})).await.unwrap_err().code, Code::Unavailable);

    let seen = agent.call("mcp.result.observed", json!({})).await.unwrap();
    let calls = seen["structured"]["calls"].as_array().unwrap();
    assert_eq!(calls.iter().filter(|name| **name == "record").count(), 8);

    // A malformed answer after dispatch cannot make a side effect eligible for retry.
    owner.call("mcp.classify", json!({"id":id,"tool":tool,"effect":"send"})).await.unwrap();
    // The owner has a separate process. Change its answer schema too.
    owner.call("mcp.result.change", json!({})).await.unwrap();
    testkit::eventually("the owner session to invalidate its list", || {
        owner.read(|db| Ok(chausar_connect::mcp::get(db, owner.workspace()?, &id)?.tools.is_empty())).unwrap()
    })
    .await;
    let first = owner.call(tool, json!({"case":"bad"})).await.unwrap();
    assert_eq!(first["structured"], json!({"data":["OUTSIDE_BAD"]}));
    let old = json!({"untrusted":true,"server":"result","structured":{"data":["accepted"]},
        "content":[{"type":"image","mimeType":"image/png","data":"LEGACY_IMAGE_BYTES"},
                   {"type":"text","text":"Legacy result"}],"text":"Legacy result"});
    k.db()
        .write(|tx| {
            tx.execute(
                "UPDATE receipts SET response=?1 WHERE tool=?2 AND state='confirmed'",
                chausar_kernel::rusqlite::params![old.to_string(), tool],
            )?;
            Ok(())
        })
        .unwrap();
    let replay = owner.call(tool, json!({"case":"bad"})).await.unwrap();
    assert_eq!(replay["omitted_images"], 1);
    assert_eq!(replay["text"], "Legacy result");
    assert!(!replay.to_string().contains("LEGACY_IMAGE_BYTES"));
    for _ in 0..2 {
        assert_eq!(owner.call(tool, json!({})).await.unwrap_err().code, Code::Uncertain);
    }
    let seen = owner.call("mcp.result.observed", json!({})).await.unwrap();
    let calls = seen["structured"]["calls"].as_array().unwrap();
    assert_eq!(calls.iter().filter(|name| **name == "record").count(), 2);
    no_request(listener).await;
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn mixed_results_keep_bounded_text_and_one_local_still_without_inline_bytes() {
    let (k, owner, _, listener) = setup().await;
    let agent = testkit::agent(&k, "agent_results");
    let tool = "mcp.result.unchecked";
    let answer = agent.call(tool, json!({"case":"mixed"})).await.unwrap();
    assert_eq!(answer["untrusted"], true);
    assert_eq!(answer["truncated"], true);
    assert!(answer["structured"].is_null());
    assert_eq!(answer["text"].as_str().unwrap(), "न".repeat(4096));
    assert_eq!(answer["omitted_images"], 3);
    let pictures = answer["attachments"].as_array().unwrap();
    assert_eq!(pictures.len(), 1);
    let picture = &pictures[0];
    assert_eq!(picture["mime"], "image/png");
    let store = Store::new(k.clone());
    let ws = owner.workspace().unwrap();
    let file = store.get(ws, picture["file_id"].as_str().unwrap()).unwrap();
    let bytes = store.read_bytes(ws, &file, Some(1), 8192).unwrap();
    assert_eq!(image::load_from_memory(&bytes).unwrap().width(), 1);
    let raw = answer.to_string();
    for discarded in ["iVBORw", "PHN2Zz4", "BLOB_MUST_NOT_APPEAR", "PART_META", "RESULT_META", "/icon.png"] {
        assert!(!raw.contains(discarded), "{discarded}");
    }
    let formats = agent.call(tool, json!({"case":"formats"})).await.unwrap();
    assert_eq!(formats["omitted_images"], 3);
    assert_eq!(formats["attachments"], json!([]));
    let large = agent.call(tool, json!({"case":"large"})).await.unwrap();
    assert!(large["structured"].is_null());
    assert_eq!(large["truncated"], true);
    assert_eq!(large["content"].as_array().unwrap().len(), 64);
    let wire = agent.call(tool, json!({"case":"wire"})).await.unwrap_err();
    assert_eq!(wire.code, Code::Unavailable);
    assert!(serde_json::to_string(&wire).unwrap().len() < 512);
    no_request(listener).await;
    k.shutdown().await;
}
