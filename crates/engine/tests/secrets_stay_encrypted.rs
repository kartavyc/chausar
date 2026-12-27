//! Finding 66 of the safety review: a saved key, token or password never goes over plain http,
//! except to this computer itself. One rule (`chausar_net::secret`), asked by every way a saved
//! secret leaves: connectors and their sign-in, MCP servers by address, model providers and
//! `workflows.http` (how webhooks go out). Also when the address was changed after the secret was
//! saved. The addresses used here are never reached: 192.0.2.1 is kept for documentation, and the
//! one on the owner's network is refused before anything is sent.

use chausar_kernel::{Ctx, Kernel, testkit};
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const AWAY: &str = "http://192.0.2.1:9";
const SAYS: &str = "is never sent to";

/// A tiny service on this computer that answers every request with the same JSON, and counts.
async fn here(body: &'static str) -> (String, Arc<AtomicUsize>) {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    let n = Arc::new(AtomicUsize::new(0));
    let seen = n.clone();
    tokio::spawn(async move {
        while let Ok((mut s, _)) = l.accept().await {
            seen.fetch_add(1, Ordering::SeqCst);
            tokio::spawn(async move {
                let mut buf = [0u8; 8192];
                let _ = s.read(&mut buf).await;
                let r = format!(
                    "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = s.write_all(r.as_bytes()).await;
            });
        }
    });
    (url, n)
}

async fn refused(c: &Ctx, op: &str, input: Value) -> String {
    match c.call(op, input.clone()).await {
        Ok(v) => panic!("{op} went through with {input}: {v}"),
        Err(e) => {
            assert!(e.message.contains(SAYS), "{op}: {}", e.message);
            assert!(e.recovery.as_deref().is_some_and(|r| r.contains("https://")), "{op}: {e:?}");
            e.message
        }
    }
}

async fn engine() -> (Kernel, Ctx) {
    let k = testkit::kernel(chausar_engine::modules()).await;
    let c = testkit::owner(&k);
    (k, c)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_saved_secret_never_goes_over_plain_http_beyond_this_computer() {
    let (k, c) = engine().await;

    // Connectors: a key for an API on plain http elsewhere.
    let said = refused(
        &c,
        "connections.start",
        json!({"connector": "github", "method": "api_key", "config": {"base_url": AWAY}}),
    )
    .await;
    assert_eq!(
        said,
        "A saved key is never sent to 192.0.2.1 over plain http, where anyone on the way could read it."
    );
    // Their sign-in: the token address is where the client secret and codes go.
    refused(
        &c,
        "connections.start",
        json!({"connector": "github", "method": "device_code",
               "config": {"oauth": {"token_url": format!("{AWAY}/login/oauth/access_token")}}}),
    )
    .await;

    // MCP servers by address, with a saved header.
    refused(
        &c,
        "mcp.add",
        json!({"name": "far", "transport": {"kind": "http", "url": format!("{AWAY}/mcp"), "headers": {"authorization": "Bearer k"}}}),
    )
    .await;

    // workflows.http, which is also how webhooks go out.
    c.call("workflows.web_secret_save", json!({"name": "hook", "host": "192.0.2.1", "value": "Bearer k"}))
        .await
        .unwrap();
    refused(
        &c,
        "workflows.http",
        json!({"method": "POST", "url": format!("{AWAY}/hook"), "secrets": {"authorization": "hook"}, "body": {"a": 1}}),
    )
    .await;

    // A model provider on the owner's network may be used over plain http, but not with a key.
    let added = c
        .call(
            "providers.add",
            json!({"name": "Box in the hall", "base_url": "http://10.255.255.1:9/v1", "key": "sk-test"}),
        )
        .await;
    match added {
        Err(e) => assert!(e.message.contains(SAYS), "{e:?}"),
        Ok(p) => {
            let id = p["id"].as_str().or(p["provider"]["id"].as_str()).unwrap().to_string();
            let t = c.call("providers.test", json!({"id": id})).await.unwrap();
            assert_eq!(t["ok"], false, "{t}");
            assert!(t["message"].as_str().unwrap_or("").contains(SAYS), "{t}");
        }
    }

    // This computer itself is fine, over plain http, by name or address.
    let (url, hits) = here(r#"{"id": 1, "login": "octo", "name": "Octo"}"#).await;
    let local = url.replace("127.0.0.1", "localhost");
    let step = c
        .call(
            "connections.start",
            json!({"connector": "github", "method": "api_key", "config": {"base_url": local}}),
        )
        .await
        .unwrap();
    let id = step["connection_id"].as_str().unwrap().to_string();
    c.call("connections.finish", json!({"connection_id": id, "values": {"token": "github_pat_test"}}))
        .await
        .unwrap();
    let before = hits.load(Ordering::SeqCst);
    assert!(before >= 1);

    // Changed afterwards, behind the settings' back: the next use is refused, and nothing is sent.
    k.db()
        .write_as("system:test", |tx| {
            tx.execute(
                "UPDATE connections SET config=json_set(config, '$.base_url', ?) WHERE id=?",
                [AWAY, id.as_str()],
            )?;
            Ok(())
        })
        .unwrap();
    refused(&c, "connections.test", json!({"id": id})).await;
    assert_eq!(hits.load(Ordering::SeqCst), before);

    // The same for an MCP server: saved with an address here, moved to plain http elsewhere.
    let s = c
        .call(
            "mcp.add",
            json!({"name": "near", "transport": {"kind": "http", "url": format!("{url}/mcp"), "headers": {"authorization": "Bearer k"}}}),
        )
        .await
        .unwrap();
    let sid = s["id"].as_str().or(s["server"]["id"].as_str()).unwrap().to_string();
    k.db()
        .write_as("system:test", |tx| {
            tx.execute(
                "UPDATE mcp_servers SET transport=json_set(transport, '$.url', ?) WHERE id=?",
                [format!("{AWAY}/mcp"), sid.clone()],
            )?;
            Ok(())
        })
        .unwrap();
    // The owner is first asked whether the new address may have it (finding 64); even a yes does
    // not send it over plain http.
    let e = c.call("mcp.test", json!({"id": &sid})).await.unwrap_err();
    let seen = e.data.as_ref().and_then(|d| d["asking"]["seen"].as_str()).map(str::to_string);
    match seen {
        Some(seen) => {
            let given = c.call("mcp.hand_over", json!({"id": &sid, "seen": seen, "give": true})).await;
            if let Err(e) = given {
                assert!(e.message.contains(SAYS), "{e:?}");
            }
            refused(&c, "mcp.test", json!({"id": sid})).await;
        }
        None => assert!(e.message.contains(SAYS), "{e:?}"),
    }
}
