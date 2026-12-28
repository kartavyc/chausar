//! This test binary is the ACP executable. It has no access to a Hermes installation.
mod support;

use chausar_kernel::{
    Actor,
    testkit::{agent, kernel},
};
use chausar_providers::acp::{Acp, catalog};
use chausar_providers::backend::Backend;
use chausar_providers::manage::{ProviderKind, Providers};
use serde_json::{Value, json};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use support::desk::{one, op, settled};
use support::{play, program};

const FIRST: &str = "first:shared";
const SECOND: &str = "custom:studio:shared";

#[test]
fn fixture() {
    play(|role, io| {
        let root = PathBuf::from(std::env::var_os("HERMES_HOME").unwrap());
        let mut log = std::fs::OpenOptions::new().create(true).append(true).open(root.join("log")).unwrap();
        let mut chosen = FIRST;
        while let Some(request) = io.hear() {
            let method = request["method"].as_str().unwrap();
            writeln!(log, "{method}").unwrap();
            let id = &request["id"];
            let p = &request["params"];
            let result = match method {
                "initialize" => {
                    json!({"protocolVersion":1, "agentCapabilities":{"sessionCapabilities":{"delete":{}}}})
                }
                "session/new" if root.join("signed-out").exists() => {
                    io.say(json!({"jsonrpc":"2.0","id":id,"error":{"code":-32000,"message":"private fixture detail"}}));
                    continue;
                }
                "session/new" => {
                    assert_eq!(p["mcpServers"], json!([]));
                    let cwd = Path::new(p["cwd"].as_str().unwrap());
                    assert!(cwd.is_absolute() && cwd.is_dir());
                    assert_ne!(cwd, root);
                    let mut ids = vec![
                        FIRST,
                        SECOND,
                        SECOND,
                        "default",
                        "",
                        "first:bad\nline",
                        "https://private.invalid/a",
                        "first:private@example.invalid",
                        "first:sk-fixture-123456789",
                    ];
                    if root.join("pause").exists() {
                        std::fs::write(root.join("waiting"), []).unwrap();
                        let start = std::time::Instant::now();
                        while root.join("pause").exists() {
                            assert!(start.elapsed().as_secs() < 10);
                            std::thread::sleep(std::time::Duration::from_millis(10));
                        }
                    }
                    if root.join("empty").exists() {
                        ids.clear();
                    }
                    if role == "gateway" {
                        json!({"sessionId":"fresh","configOptions":[{
                            "category":"model","id":"model","currentValue":FIRST,"type":"select",
                            "options":ids.iter().map(|id| json!({"value":id,"name":"private fixture label"})).collect::<Vec<_>>()
                        }]})
                    } else {
                        json!({"sessionId":"fresh","models":{"currentModelId":FIRST,
                            "availableModels":ids.iter().map(|id|json!({"modelId":id,"name":"private fixture label","description":"private fixture detail"})).collect::<Vec<_>>()
                        }})
                    }
                }
                "session/delete" => {
                    assert_eq!(p["sessionId"], "fresh");
                    json!({})
                }
                "session/set_model" | "session/set_config_option" => {
                    assert_eq!(p[if role == "gateway" { "value" } else { "modelId" }], SECOND);
                    chosen = SECOND;
                    json!({})
                }
                "session/prompt" => {
                    assert_eq!(chosen, SECOND);
                    io.say(json!({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"fresh",
                        "update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"ready"}}}}));
                    json!({"stopReason":"end_turn"})
                }
                _ => panic!("unexpected ACP method"),
            };
            io.say(json!({"jsonrpc":"2.0","id":id,"result":result}));
        }
    });
}

fn backend(role: &str, root: &Path) -> Arc<Acp> {
    let about = catalog::known().into_iter().find(|p| p.id == "hermes").unwrap();
    let mut launch = program(role);
    launch.only_env = true;
    for var in ["HOME", "HERMES_HOME", "CODEX_HOME", "CHAUSAR_HOME"] {
        launch.env.push((var.into(), root.to_string_lossy().into_owned()));
    }
    Arc::new(Acp::new(about, Some(launch), root.join("program")))
}

#[tokio::test]
async fn reviewed_hermes_discovery_is_prompt_free_and_preserves_provider_identity() {
    for role in ["gateway", "legacy"] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let methods = || std::fs::read_to_string(root.join("log")).unwrap_or_default();
        let acp = backend(role, root);
        let k = kernel(vec![Box::new(Providers::only(vec![(
            "hermes",
            "Hermes",
            ProviderKind::Program,
            acp.clone(),
        )]))])
        .await;
        settled(&k).await;
        let before = one(&k, "hermes").await;
        let connect = json!({"id":"hermes","agreed":true,"reviewed_access":before["before_connect"]});
        assert!(agent(&k, "a").call("providers.connect", connect.clone()).await.is_err());
        assert!(
            op(&k, "providers.connect", json!({"id":"hermes","agreed":true,"reviewed_access":"old"}))
                .await
                .is_err()
        );
        let revoked = chausar_kernel::testkit::owner(&k).with_device(Some("revoked"), true);
        assert!(revoked.call("providers.connect", connect.clone()).await.is_err());
        assert!(methods().is_empty());

        let shop = op(&k, "workspaces.create", json!({"name":"Shop","kind":"business"})).await.unwrap();
        let owner = k.ctx(Actor::Owner, Some(shop["id"].as_str().unwrap()));
        let listed = owner.call("providers.connect", connect.clone()).await.unwrap();
        assert_eq!(listed["works_here"], false);
        assert_eq!(listed["state"], "unhealthy");
        assert!(listed["answered_at"].is_null());
        assert!(!listed.to_string().contains("private"));
        let ids = listed["models"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| m["id"].as_str().unwrap())
            .collect::<Vec<_>>();
        assert_eq!(ids, [FIRST, SECOND]);
        assert_eq!(methods(), "initialize\nsession/new\nsession/delete\n");
        acp.check().await;
        assert_eq!(methods().matches("session/new").count(), 1);

        let stale =
            owner.call("providers.test", json!({"id":"hermes","model":"removed:shared"})).await.unwrap();
        assert_eq!(stale["ok"], false);
        std::fs::write(root.join("empty"), []).unwrap();
        let empty = owner.call("providers.connect", connect.clone()).await.unwrap();
        assert_eq!(empty["models"], json!([]));
        assert!(!methods().contains("session/prompt"));
        std::fs::remove_file(root.join("empty")).unwrap();
        owner.call("providers.connect", connect.clone()).await.unwrap();
        let tested = owner.call("providers.test", json!({"id":"hermes","model":SECOND})).await.unwrap();
        assert_eq!(tested["ok"], true);
        assert_eq!(tested["provider"]["works_here"], false);
        assert_eq!(methods().matches("session/prompt").count(), 1);

        std::fs::write(root.join("signed-out"), []).unwrap();
        let signed_out = owner.call("providers.connect", connect.clone()).await.unwrap();
        assert_eq!(signed_out["state"], "needs_sign_in");
        assert_eq!(signed_out["models"], json!([]));
        assert!(signed_out["answered_at"].is_null());
        assert!(!signed_out.to_string().contains("private"));
        std::fs::remove_file(root.join("signed-out")).unwrap();
        owner.call("providers.connect", connect.clone()).await.unwrap();
        std::fs::write(root.join("pause"), []).unwrap();
        let refresh = tokio::spawn({
            let owner = owner.clone();
            async move { owner.call("providers.connect", connect).await }
        });
        chausar_kernel::testkit::eventually("discovery to start", || root.join("waiting").exists()).await;
        let off = owner.call("providers.disconnect", json!({"id":"hermes"})).await.unwrap();
        assert_eq!(off["models"], json!([]));
        std::fs::remove_file(root.join("pause")).unwrap();
        assert!(refresh.await.unwrap().is_err());
        let after = one(&k, "hermes").await;
        assert_eq!(after["connected"], false);
        assert_eq!(after["models"], json!([]));
        assert_eq!(methods().matches("session/prompt").count(), 1);
        k.shutdown().await;
    }
}
