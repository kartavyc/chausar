//! The launcher applies the run's authority to a local process that speaks Claude's protocol.
#![cfg(unix)]

mod common;

use chausar_kernel::Code;
use chausar_providers::claude::{self, Claude};
use chausar_providers::process::Launch;
use chausar_providers::testkit::{Scripted, Step, fail};
use chausar_providers::{PrivateDir, ProviderHub};
use common::{Desk, id, text};
use serde_json::{Value, json};
use std::{fs, sync::Arc};

const SESSION: &str = "0f3c2a5e-8a51-4c8e-9d27-5d3b7c1a9e44";
const REPLY: &str = "The sample reply.";

// Save only CLI arguments and sandbox settings, never the contents of the MCP config.
const PROGRAM: &str = r#"
set -eu
place=$1
shift
if [ "$1" = --version ]; then printf '2.1.340 (Claude Code)\n'; exit; fi
n=0
while [ -d "$place/turn-$n" ]; do n=$((n + 1)); done
turn="$place/turn-$n"
/bin/mkdir "$turn"
printf '%s\n' "$@" > "$turn/args"
resume=''
while [ "$#" -gt 0 ]; do
    case "$1" in
        --settings) /bin/cat "$2" > "$turn/settings"; shift ;;
        --resume) resume=$2; shift ;;
    esac
    shift
done
IFS= read -r prompt
printf '%s\n' "$prompt" > "$turn/prompt"
if [ -n "$resume" ] && [ -f "$place/lose-session" ]; then
    /bin/rm "$place/lose-session"
    printf '%s\n' '{"type":"result","subtype":"error_during_execution","is_error":true,"result":"No conversation found"}'
    exit
fi
printf '%s\n' '{"type":"system","subtype":"init","session_id":"0f3c2a5e-8a51-4c8e-9d27-5d3b7c1a9e44","model":"fixture","mcp_servers":[{"name":"chausar","status":"connected"}]}'
printf '%s\n' '{"type":"result","subtype":"success","is_error":false,"session_id":"0f3c2a5e-8a51-4c8e-9d27-5d3b7c1a9e44","result":"The sample reply."}'
"#;

async fn desk(primary: Arc<Scripted>) -> (Desk, PrivateDir) {
    let place = PrivateDir::new().unwrap();
    let script = place.path().join("claude-fixture.sh");
    fs::write(&script, PROGRAM).unwrap();
    let launch = Launch::new("/bin/sh", &[script.to_str().unwrap(), place.path().to_str().unwrap()]);
    let hub = ProviderHub::empty();
    hub.add(claude::ID, claude::NAME, Arc::new(Claude::at(Some(launch), place.path().join("home"))));
    hub.add("primary", "Primary", primary.clone());
    (Desk::on(hub, primary).await, place)
}

struct LaunchRecord {
    args: Vec<String>,
    settings: Value,
}
impl LaunchRecord {
    fn read(place: &PrivateDir, n: u32) -> Self {
        let turn = place.path().join(format!("turn-{n}"));
        let args = fs::read_to_string(turn.join("args")).unwrap().lines().map(str::to_string).collect();
        let settings = serde_json::from_slice(&fs::read(turn.join("settings")).unwrap()).unwrap();
        Self { args, settings }
    }
    fn arg(&self, name: &str) -> Option<&str> {
        self.args.windows(2).find(|pair| pair[0] == name).map(|pair| pair[1].as_str())
    }
    fn assert_restricted(&self, resume: Option<&str>, mcp: bool) {
        assert_eq!(self.arg("--resume"), resume);
        assert_eq!(self.arg("--tools"), Some(""));
        assert_eq!(self.arg("--setting-sources"), Some(""));
        assert_eq!(self.arg("--permission-mode"), Some("default"));
        assert_eq!(self.arg("--permission-prompts"), Some("none"));
        assert!(self.args.iter().any(|arg| arg == "--strict-mcp-config"));
        assert_eq!(self.arg("--mcp-config").is_some(), mcp);
        let allowed = if mcp { json!(["mcp__chausar"]) } else { json!([]) };
        assert_eq!(self.settings["permissions"]["allow"], allowed);
        let deny = self.settings["permissions"]["deny"].as_array().unwrap();
        for tool in ["Write", "Edit", "NotebookEdit", "Bash", "WebFetch", "WebSearch"] {
            assert!(deny.contains(&json!(tool)), "{tool}");
        }
        assert_eq!(self.settings["sandbox"]["failIfUnavailable"], true);
        assert_eq!(self.settings["sandbox"]["allowUnsandboxedCommands"], false);
        assert_eq!(self.settings["sandbox"]["autoAllowBashIfSandboxed"], false);
        assert_eq!(self.settings["sandbox"]["filesystem"]["allowWrite"], json!([]));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn suggest_applies_to_a_resumed_claude_session_and_its_retry_from_history() {
    let (d, place) = desk(Scripted::echo()).await;
    let lead = id(&d.lead().await);
    d.ok("agents.update", json!({"id":lead,"provider_id":claude::ID,"autonomy":"prepare","network":true}))
        .await;
    let chat = d.chat().await;
    let first = text(&d.say(&chat, "Remember the sample orchid.").await, "run_id");
    assert_eq!(d.until(&first, "done").await["result"], REPLY);
    let prepared = LaunchRecord::read(&place, 0);
    assert_eq!(prepared.arg("--permission-mode"), Some("acceptEdits"));
    assert!(prepared.arg("--tools").unwrap().split(',').any(|tool| tool == "Write"));

    d.ok("agents.update", json!({"id":lead,"autonomy":"suggest"})).await;
    let resumed = text(&d.say(&chat, "Continue with suggestions.").await, "run_id");
    assert_eq!(d.until(&resumed, "done").await["result"], REPLY);
    LaunchRecord::read(&place, 1).assert_restricted(Some(SESSION), true);

    fs::write(place.path().join("lose-session"), "").unwrap();
    let retry = text(&d.say(&chat, "Suggest a different option.").await, "run_id");
    assert_eq!(d.until(&retry, "done").await["result"], REPLY);
    LaunchRecord::read(&place, 2).assert_restricted(Some(SESSION), true);
    LaunchRecord::read(&place, 3).assert_restricted(None, true);
    let replay = fs::read_to_string(place.path().join("turn-3/prompt")).unwrap();
    assert!(replay.contains("sample orchid") && replay.contains("Suggest a different option"));
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn claude_as_backup_observes_both_the_admitted_and_the_current_autonomy() {
    for (admitted, current) in [("suggest", "prepare"), ("prepare", "suggest")] {
        let primary = Scripted::new([Step::AwaitSteer, fail(Code::RateLimited, "Primary is busy")]);
        let (d, place) = desk(primary).await;
        let lead = id(&d.lead().await);
        d.ok(
            "agents.update",
            json!({"id":lead,"provider_id":"primary","fallbacks":[{"provider_id":claude::ID}],
                   "autonomy":admitted,"network":true,"steer":true,"wait_for_ai":false}),
        )
        .await;
        let chat = d.chat().await;
        let run = text(&d.say(&chat, "Suggest a title.").await, "run_id");
        d.turns(1).await;
        assert_eq!(d.run(&run).await["autonomy"], admitted);
        d.ok("agents.update", json!({"id":lead,"autonomy":current})).await;
        let queued =
            d.ok("messages.send", json!({"conversation_id":chat,"text":"Continue","mode":"queue"})).await;
        let steered = d.ok(
            "messages.queue_steer",
            json!({"id":queued["message_id"],"expected_text":"Continue","expected_run_id":run,"expected_turn":1}),
        )
        .await;
        assert_eq!(steered["delivery"], "steered");
        let done = d.until(&run, "done").await;
        assert_eq!(done["result"], REPLY);
        assert_eq!(done["autonomy"], admitted);
        LaunchRecord::read(&place, 0).assert_restricted(None, true);
        d.k.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_claude_turn_with_no_tools_does_not_get_the_default_tools() {
    let (d, place) = desk(Scripted::echo()).await;
    let lead = id(&d.lead().await);
    d.ok("agents.update", json!({"id":lead,"provider_id":claude::ID,"autonomy":"prepare","network":true}))
        .await;
    let reply = d.ok("agents.ask", json!({"prompt":"Suggest a title.","tools":[]})).await;
    assert_eq!(reply["text"], REPLY);
    LaunchRecord::read(&place, 0).assert_restricted(None, false);
    d.k.shutdown().await;
}
