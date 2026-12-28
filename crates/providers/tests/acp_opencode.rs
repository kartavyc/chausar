//! OpenCode setup with a synthetic ACP program. No installation, account or service is used.
mod support;

use chausar_kernel::{Actor, testkit::kernel};
use chausar_providers::acp::{Acp, catalog};
use chausar_providers::backend::Backend;
use chausar_providers::manage::{ProviderKind, Providers};
use serde_json::{Value, json};
use std::io::Write;
use std::path::Path;
use std::sync::Arc;
use support::desk::{one, op, settled};
use support::{play, program};

const PAID: &str = "opencode-go/fixture";
const FIRST_FREE: &str = "opencode/big-pickle";
const CHOSEN_FREE: &str = "opencode/beam-free";

#[test]
fn fixture() {
    play(|role, io| {
        let mut log = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(std::env::var_os("FIXTURE_LOG").unwrap())
            .unwrap();
        let mut model = PAID;
        while let Some(m) = io.hear() {
            writeln!(log, "{m}").unwrap();
            let id = &m["id"];
            let p = &m["params"];
            let reply = match m["method"].as_str().unwrap() {
                "initialize" => json!({ "protocolVersion": 1, "authMethods": [], "agentCapabilities": {
                    "auth": { "status": {} }, "sessionCapabilities": { "delete": {} }
                } }),
                "auth/status" => json!({ "state": "unauthenticated" }),
                "session/new" if role == "needs_sign_in" => {
                    io.say(json!({ "jsonrpc": "2.0", "id": id, "error": {
                        "code": -32000, "message": "Authentication required"
                    } }));
                    continue;
                }
                "session/new" => {
                    assert_eq!(p["mcpServers"], json!([]));
                    let ids = [PAID, FIRST_FREE, CHOSEN_FREE];
                    if role != "legacy" {
                        json!({ "sessionId": "fixture", "configOptions": [{
                            "category": "model", "id": "model", "type": "select", "currentValue": PAID,
                            "options": [{ "group": "fixture", "name": "Fixture", "options": ids.map(|id| json!({ "value": id, "name": id })) }]
                        }] })
                    } else {
                        json!({ "sessionId": "fixture", "models": { "currentModelId": PAID,
                            "availableModels": ids.map(|id| json!({ "modelId": id, "name": id }))
                        } })
                    }
                }
                "session/delete" => json!({}),
                "session/set_model" | "session/set_config_option" => {
                    let selected = if role != "legacy" { &p["value"] } else { &p["modelId"] };
                    assert_eq!(selected, CHOSEN_FREE);
                    if role == "unchanged" {
                        json!({ "configOptions": [{ "category": "model", "currentValue": PAID }] })
                    } else {
                        model = CHOSEN_FREE;
                        json!({})
                    }
                }
                "session/prompt" => {
                    assert_eq!(model, CHOSEN_FREE);
                    io.say(json!({ "jsonrpc": "2.0", "method": "session/update", "params": {
                        "sessionId": "fixture", "update": { "sessionUpdate": "agent_message_chunk",
                            "content": { "type": "text", "text": "ready" }
                        }
                    } }));
                    json!({ "stopReason": "end_turn" })
                }
                method => panic!("unexpected ACP method {method}"),
            };
            io.say(json!({ "jsonrpc": "2.0", "id": id, "result": reply }));
        }
    });
}

fn backend(role: &str, path: &Path) -> Arc<Acp> {
    let about = catalog::known().into_iter().find(|p| p.id == "opencode").unwrap();
    let mut launch = program(role);
    launch.env.push(("FIXTURE_LOG".into(), path.join("methods").to_string_lossy().into_owned()));
    Arc::new(Acp::new(about, Some(launch), path.join("opencode")))
}

fn methods(path: &Path) -> Vec<String> {
    std::fs::read_to_string(path.join("methods"))
        .unwrap_or_default()
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap()["method"].as_str().unwrap().to_owned())
        .collect()
}

#[tokio::test]
async fn opencode_discovers_and_tests_the_selected_model_only_after_consent() {
    for role in ["legacy", "grouped", "unchanged"] {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path();
        let acp = backend(role, path);
        let k = kernel(vec![Box::new(Providers::only(vec![(
            "opencode",
            "OpenCode",
            ProviderKind::Program,
            acp,
        )]))])
        .await;
        settled(&k).await;
        let before = one(&k, "opencode").await;
        assert_eq!(before["state"], "off");
        assert_eq!(before["models"], json!([]));
        assert!(op(&k, "providers.connect", json!({ "id": "opencode" })).await.is_err());
        assert!(methods(path).is_empty());

        let shop = op(&k, "workspaces.create", json!({"name": "Shop", "kind": "business"})).await.unwrap();
        let owner = k.ctx(Actor::Owner, Some(shop["id"].as_str().unwrap()));
        let connected = owner
            .call(
                "providers.connect",
                json!({
                    "id": "opencode", "agreed": true, "reviewed_access": before["before_connect"]
                }),
            )
            .await
            .unwrap();
        assert_eq!(connected["connected"], true);
        assert_eq!(connected["works_here"], false);
        assert_eq!(connected["state"], "unhealthy");
        assert!(connected["answered_at"].is_null());
        let ids = connected["models"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| m["id"].as_str().unwrap())
            .collect::<Vec<_>>();
        assert_eq!(ids, [PAID, FIRST_FREE, CHOSEN_FREE]);
        assert_eq!(methods(path), ["initialize", "session/new", "session/delete"]);

        let stale = owner
            .call("providers.test", json!({ "id": "opencode", "model": "opencode/retired-free" }))
            .await
            .unwrap();
        assert_eq!(stale["ok"], false);
        assert!(!methods(path).iter().any(|m| m == "session/prompt"));

        let tested =
            owner.call("providers.test", json!({ "id": "opencode", "model": CHOSEN_FREE })).await.unwrap();
        if role == "unchanged" {
            assert_eq!(tested["ok"], false);
            assert!(methods(path).iter().any(|m| m == "session/set_config_option"));
            assert!(!methods(path).iter().any(|m| m == "session/prompt"));
            k.shutdown().await;
            continue;
        }
        assert_eq!(tested["ok"], true);
        assert_eq!(tested["provider"]["works_here"], false);
        assert_eq!(methods(path).iter().filter(|m| *m == "session/prompt").count(), 1);
        let choice = owner
            .call("providers.set_default", json!({ "id": "opencode", "model": CHOSEN_FREE }))
            .await
            .unwrap();
        assert_eq!(choice["default"]["model"], CHOSEN_FREE);
        k.shutdown().await;
    }
}

#[tokio::test]
async fn opencode_reports_real_authentication_requirements_without_prompting() {
    let tmp = tempfile::tempdir().unwrap();
    let acp = backend("needs_sign_in", tmp.path());
    // This is the hook called after customer approval of the connection warning.
    acp.signed_in().await.unwrap();
    let health = acp.check().await;
    assert_eq!(health.found, chausar_providers::backend::Found::NeedsSignIn);
    assert!(health.models.is_empty());
    assert_eq!(methods(tmp.path()), ["initialize", "session/new"]);
}
