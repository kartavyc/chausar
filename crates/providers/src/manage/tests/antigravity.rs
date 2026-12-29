//! A local executable exercises the real launch, consent and RPC paths. It
//! has no provider dependencies and never reads credentials or uses a network.
use crate::acp::antigravity::ID;
use crate::manage::{Providers, roster::Make, store};
use chausar_kernel::testkit::{agent, eventually, kernel, owner};
use serde_json::json;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

const SCRIPT: &str = r#"#!/bin/sh
set -eu
test -z "${GEMINI_API_KEY-}${GOOGLE_API_KEY-}${AGY_ADC_AUTH-}"
test "$WSL_DISTRO_NAME" = Chausar
test "$AGY_CLI_FORCE_FILE_TOKEN_STORAGE" = 1
test "$AGY_CLI_DISABLE_AUTO_UPDATE" = true
test "$HOME" = "$GEMINI_HOME"
if [ "$1" = --version ]; then echo 1.6.4; exit; fi
test "$1" = acp
test "$2" = "--gemini-dir=$HOME"
test "$3" = --app-data-dir=antigravity-acp
if [ "${4-}" = --login ]; then
  test "$#" = 4
  test -n "$SSH_CONNECTION"
  echo login >> "$HOME/events"
  exit
fi
test "$#" = 3
test -z "${SSH_CONNECTION-}"
test -f "$HOME/events"
id=0
selected=no
while IFS= read -r line; do
  id=$((id+1))
  case "$line" in
    *'"method":"initialize"'*)
      echo initialize >> "$HOME/events"
      reply='{"protocolVersion":1,"authMethods":[{"id":"oauth-personal"}],"agentCapabilities":{"auth":{"status":{}}}}' ;;
    *'"method":"session/new"'*)
      case "$line" in *'"disabledTools":["schedule","run_workflow"]'*) ;; *) exit 2 ;; esac
      echo list >> "$HOME/events"
      if [ -f "$HOME/expired" ]; then
        echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"error\":{\"code\":-32000,\"message\":\"fixture detail\"}}"
        continue
      fi
      reply='{"sessionId":"s","models":{"currentModelId":"gemini-first","availableModels":[{"modelId":"gemini-first","name":"fixture detail"},{"modelId":"gemini-next"},{"modelId":"default"},{"modelId":"gemini-first"}]}}' ;;
    *'"method":"session/set_model"'*)
      case "$line" in *'"modelId":"gemini-next"'*) ;; *) exit 3 ;; esac
      echo select >> "$HOME/events"
      selected=yes
      if [ -f "$HOME/mismatch" ]; then
        reply='{"models":{"currentModelId":"gemini-first"}}'
      else
        reply='{}'
      fi ;;
    *'"method":"session/prompt"'*)
      test "$selected" = yes
      echo prompt >> "$HOME/events"
      echo '{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"ready"}}}}'
      reply='{"stopReason":"end_turn"}' ;;
    *) echo unexpected >> "$HOME/events"; exit 4 ;;
  esac
  printf '{"jsonrpc":"2.0","id":%s,"result":%s}\n' "$id" "$reply"
done
"#;

fn installed(path: &Path) -> Providers {
    let mut providers = Providers::known(&[ID]);
    let roster = std::sync::Arc::make_mut(&mut providers.roster);
    let Make::Acp(program) = &mut roster[0].make else { panic!("expected ACP") };
    program.binaries = vec![path.to_str().unwrap().into()];
    providers
}

#[tokio::test]
async fn private_terminal_login_then_review_and_test_only_a_listed_model() {
    let dir = tempfile::tempdir().unwrap();
    let cli = dir.path().join("fixture's CLI");
    std::fs::write(&cli, SCRIPT).unwrap();
    std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o700)).unwrap();
    let k = kernel(vec![Box::new(installed(&cli))]).await;
    let saved = || k.db().read(|db| store::get(db, ID)).unwrap();
    eventually("first presence check", || saved().glanced_at.is_some()).await;
    let user = owner(&k);
    let list = user.call("providers.list", json!({})).await.unwrap();
    assert_eq!(list[0]["state"], "off");
    let warning = &list[0]["before_connect"];
    let connect = json!({"id":ID, "agreed":true, "reviewed_access":warning});
    let login = json!({"id":ID, "reviewed_access":warning});
    assert!(agent(&k, "fixture").call("providers.connect", connect.clone()).await.is_err());
    assert!(user.call("providers.connect", json!({"id":ID,"agreed":true})).await.is_err());
    let out = user.call("providers.connect", connect.clone()).await.unwrap();
    assert_eq!(out["state"], "needs_sign_in");
    assert_eq!(out["fix"]["kind"], "sign_in");
    assert!(user.call("providers.sign_in", json!({"id":ID})).await.is_err());
    assert!(user.clone().with_remote_origin(true).call("providers.sign_in", login.clone()).await.is_err());
    assert!(saved().reach.antigravity_account.is_none());
    let next = user.call("providers.sign_in", login.clone()).await.unwrap();
    assert_eq!(next["step"], "command");
    let home = k
        .home()
        .dir("programs")
        .unwrap()
        .join(ID)
        .join(hex::encode(saved().reach.antigravity_account.unwrap()))
        .join("home");
    assert!(!home.exists());
    let command = next["command"].as_str().unwrap();
    let run = || {
        std::process::Command::new("/bin/sh")
            .env_clear()
            .env("GEMINI_API_KEY", "ignored")
            .env("AGY_ADC_AUTH", "ignored")
            .args(["-c", command])
            .output()
            .unwrap()
            .status
            .success()
    };
    assert!(run());
    assert!(!run());
    let log = || std::fs::read_to_string(home.join("events")).unwrap();
    assert_eq!(log(), "login\n");
    let listed = user.call("providers.connect", connect.clone()).await.unwrap();
    assert_eq!(listed["state"], "unhealthy");
    assert!(listed["answered_at"].is_null());
    assert_eq!(listed["models"].as_array().unwrap().len(), 2);
    assert_eq!(listed["models"][0]["id"], "gemini-first");
    assert_eq!(listed["models"][1]["id"], "gemini-next");
    assert!(!listed.to_string().contains("fixture detail"));
    for model in ["default", "removed"] {
        assert!(user.call("providers.test", json!({"id":ID,"model":model})).await.is_err());
    }
    assert_eq!(log(), "login\ninitialize\nlist\n");
    let test = json!({"id":ID,"model":"gemini-next"});
    std::fs::write(home.join("mismatch"), []).unwrap();
    let rejected = user.call("providers.test", test.clone()).await.unwrap();
    assert_eq!(rejected["ok"], false);
    assert!(!log().contains("prompt"));
    std::fs::remove_file(home.join("mismatch")).unwrap();
    let ok = user.call("providers.test", test).await.unwrap();
    assert_eq!(ok["ok"], true);
    assert_eq!(ok["provider"]["state"], "ready");
    assert_eq!(log().matches("prompt").count(), 1);
    assert!(log().ends_with("select\nprompt\n"));
    assert!(user.call("providers.sign_in", login.clone()).await.is_err());
    let shop =
        user.call("workspaces.create", json!({"name":"Fixture shop","kind":"business"})).await.unwrap();
    let business = k.ctx(chausar_kernel::Actor::Owner, Some(shop["id"].as_str().unwrap()));
    let op = "providers.allow_work";
    let grant =
        |seen: &serde_json::Value| json!({"id":ID,"allowed":true,"reviewed":seen[0]["work_revision"]});
    let listed = business.call("providers.list", json!({})).await.unwrap();
    assert!(listed[0]["work_revision"].is_string());
    assert!(business.call(op, json!({"id":ID,"allowed":true})).await.is_err());
    assert!(user.call(op, grant(&listed)).await.is_err());
    assert_eq!(business.call(op, grant(&listed)).await.unwrap()["works_here"], true);
    let revoked = business.call(op, json!({"id":ID,"allowed":false})).await.unwrap();
    assert_eq!(revoked["works_here"], false);
    let stale = business.call(op, grant(&listed)).await.unwrap_err();
    assert_eq!(stale.code, chausar_kernel::Code::Conflict);
    let current = business.call("providers.list", json!({})).await.unwrap();
    assert_eq!(current[0]["works_here"], false);
    assert_eq!(business.call(op, grant(&current)).await.unwrap()["works_here"], true);
    std::fs::write(home.join("expired"), []).unwrap();
    let expired = user.call("providers.connect", connect).await.unwrap();
    assert_eq!(expired["state"], "needs_sign_in");
    assert_eq!(expired["models"], json!([]));
    assert!(expired["answered_at"].is_null());
    assert!(!expired.to_string().contains("fixture detail"));
    let old = saved().reach.client_id;
    user.call("providers.sign_in", login).await.unwrap();
    assert_ne!(old, saved().reach.client_id);
    let renewed = business.call("providers.list", json!({})).await.unwrap();
    assert_eq!(renewed[0]["works_here"], false);
    assert!(business.call(op, grant(&current)).await.is_err());
    assert_eq!(renewed[0]["fix"]["kind"], "sign_in");
    assert!(!home.exists());
    assert!(!run());
    user.call("providers.disconnect", json!({"id":ID})).await.unwrap();
    assert!(!saved().connected);
    assert!(saved().reach.antigravity_account.is_none());
    k.shutdown().await;
}

#[tokio::test]
async fn no_fallback_to_editor_or_gemini_for_missing_or_outdated_cli() {
    let dir = tempfile::tempdir().unwrap();
    let cli = dir.path().join("absent");
    let k = kernel(vec![Box::new(installed(&cli))]).await;
    eventually("first check", || k.db().read(|db| store::get(db, ID)).unwrap().glanced_at.is_some()).await;
    let user = owner(&k);
    let list = user.call("providers.list", json!({})).await.unwrap();
    assert_eq!(list[0]["state"], "not_installed");
    assert!(list[0]["reason"].as_str().unwrap().contains("CHAUSAR_ANTIGRAVITY_PATH"));
    assert!(list[0]["fix"]["command"].is_null());
    std::fs::write(&cli, "#!/bin/sh\necho 1.5.2\n").unwrap();
    std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o700)).unwrap();
    let check = json!({"id":ID,"agreed":true,"reviewed_access":list[0]["before_connect"]});
    let old = user.call("providers.connect", check).await.unwrap();
    assert_eq!(old["fix"]["kind"], "install");
    assert_eq!(old["models"], json!([]));
    k.shutdown().await;
}
