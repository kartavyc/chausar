//! Goal reviews through the ACP wire, using a local process with no model or account.

mod common;

use chausar_kernel::{Clock, Code, Home, Module, Setup, testkit};
use chausar_providers::{
    PrivateDir, ProviderHub,
    acp::{Acp, catalog::Program},
    process::Launch,
    testkit::{Scripted, fail},
};
use common::{Desk, Fixture, id, text};
use serde_json::{Value, json};
use std::fs::{self, OpenOptions};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

const ACP: &str = "goal-review-acp";
const FIXTURE: &str = "CHAUSAR_TEST_GOAL_REVIEW_ACP";
const PHASE: &str = "CHAUSAR_TEST_GOAL_REVIEW_PHASE";
const SESSION: &str = "fixture-goal-session";
const EVIDENCE: &str = "The recovered review checked the sample.";

struct Providers(Arc<ProviderHub>);

impl Module for Providers {
    fn name(&self) -> &'static str {
        "providers"
    }

    fn register(&self, s: &mut Setup) {
        s.provide(self.0.clone());
    }
}

async fn open(home: Home, place: &Path, phase: &str) -> Desk {
    let mut launch = Launch::new(
        std::env::current_exe().unwrap(),
        &["--exact", "acp_fixture", "--nocapture", "--test-threads=1"],
    );
    launch.env.push((FIXTURE.into(), place.to_str().unwrap().into()));
    launch.env.push((PHASE.into(), phase.into()));
    let program = Program { elsewhere: true, ..Program::custom(ACP, "Goal review fixture", ACP, &[]) };
    let hub = ProviderHub::empty();
    hub.add(ACP, "Goal review fixture", Arc::new(Acp::new(program, Some(launch), place.into())));
    let brain = Scripted::new([fail(Code::Unavailable, "The fixture worker cannot answer.")]);
    hub.add("unavailable", "Unavailable fixture", brain.clone());
    let (clock, world) = (Clock::manual(testkit::START), Arc::default());
    let modules: Vec<Box<dyn Module>> = vec![
        Box::new(Providers(Arc::new(hub))),
        Box::new(Fixture(world.clone())),
        Box::new(chausar_agents::Agents),
    ];
    let k = testkit::open(home.clone(), clock.clone(), modules);
    k.start().await.unwrap();
    Desk { k, home, clock, brain, world }
}

fn records(place: &Path) -> Vec<Value> {
    fs::read_to_string(place.join("reviews"))
        .unwrap_or_default()
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect()
}

fn held(phase: &str, retry: bool) -> Value {
    json!({"phase":phase,"retry":retry,"mode":"plan","mcp":true,
        "native":"reject","workspace":"allow"})
}

#[tokio::test(flavor = "multi_thread")]
async fn goal_review_holds_native_acp_tools_after_fallback_power_loss_and_schema_retry() {
    for level in ["suggest", "prepare", "within_limits", "autonomous"] {
        let place = PrivateDir::new().unwrap();
        let d = open(testkit::temp_home(), place.path(), "before").await;
        let lead = id(&d.lead().await);
        d.ok(
            "agents.update",
            json!({"id":lead,"autonomy":level,"provider_id":"unavailable",
                "fallbacks":[{"provider_id":ACP}],"tools":["fixture.find"]}),
        )
        .await;
        let task = d
            .ok(
                "tasks.create",
                json!({"title":"Check the sample","agent_id":lead,"criteria":["The sample is clear"]}),
            )
            .await;
        let run = text(&task, "run_id");
        testkit::eventually("the first ACP review is waiting to answer", || {
            !records(place.path()).is_empty()
        })
        .await;
        let first = d.run(&run).await;
        assert_eq!(first["state"], "checking", "{level}");
        assert_eq!(first["autonomy"], level);
        assert!(first["tools"].is_null(), "the run did not start with a tool restriction");
        assert_eq!(first["choice"]["provider_id"], ACP);
        assert_eq!(first["checks"], 0);
        assert!(first["report"].is_null());
        assert_eq!(d.brain.seen().len(), 1, "the worker started on the unavailable provider");
        assert_eq!(records(place.path()), [held("before", false)], "{level}");

        let home = testkit::power_cut(&d.k).home(&d.k).await;
        drop(d);
        let d = open(home, place.path(), "after").await;
        let done = d.until(&run, "done").await;
        assert_eq!(done["turn"], first["turn"], "the restart replayed only the review");
        assert_eq!(done["checks"], 1);
        assert_eq!(done["report"]["reviewer"]["provider"], ACP);
        assert_eq!(done["report"]["findings"][0]["evidence"], EVIDENCE);
        assert!(d.brain.seen().is_empty());
        assert_eq!(
            records(place.path()),
            [held("before", false), held("after", false), held("after", true)],
            "{level}"
        );
        assert_eq!(d.ok("approvals.list", json!({})).await, json!([]));
        d.k.shutdown().await;
    }
}

#[test]
fn acp_fixture() {
    let Some(place) = std::env::var_os(FIXTURE).map(PathBuf::from) else { return };
    let phase = std::env::var(PHASE).unwrap();
    let send = |frame: Value| {
        let mut out = std::io::stdout().lock();
        writeln!(out, "{frame}").unwrap();
        out.flush().unwrap();
    };
    let reply = |id: &Value, result: Value| send(json!({"jsonrpc":"2.0","id":id,"result":result}));
    let mut lines = std::io::stdin().lock().lines();
    let mut mode = "agent";
    let mut cwd = PathBuf::new();
    let mut mcp = false;
    let mut waiting = None;
    println!(); // End the partial line printed by the Rust test harness.
    while let Some(line) = lines.next() {
        let frame: Value = serde_json::from_str(&line.unwrap()).unwrap();
        let id = &frame["id"];
        let p = &frame["params"];
        match frame["method"].as_str().unwrap() {
            "initialize" => reply(
                id,
                json!({"protocolVersion":1,
                "agentCapabilities":{"loadSession":true,"mcpCapabilities":{"http":true}}}),
            ),
            "session/new" => {
                cwd = PathBuf::from(p["cwd"].as_str().unwrap());
                mcp = p["mcpServers"][0]["name"] == "chausar";
                reply(
                    id,
                    json!({"sessionId":SESSION,"modes":{"currentModeId":"agent",
                    "availableModes":[{"id":"agent","name":"Agent"},{"id":"plan","name":"Plan"}]}}),
                );
            }
            "session/set_mode" => {
                assert_eq!(p["modeId"], "plan");
                mode = "plan";
                reply(id, json!({}));
            }
            "session/prompt" => {
                let prompt = p["prompt"].to_string();
                let review = prompt.contains("You check finished work");
                let retry = prompt.contains("Your last answer did not fit");
                let answer = if review {
                    let mut permission = |request: &str, tool: Value| {
                        send(json!({"jsonrpc":"2.0","id":request,"method":"session/request_permission",
                        "params":{"sessionId":SESSION,"toolCall":tool,"options":[
                            {"optionId":"allow","kind":"allow_once","name":"Allow"},
                            {"optionId":"reject","kind":"reject_once","name":"Reject"}
                        ]}}));
                        let decision: Value = serde_json::from_str(&lines.next().unwrap().unwrap()).unwrap();
                        assert_eq!(decision["id"], request);
                        decision["result"]["outcome"]["optionId"].as_str().unwrap().to_owned()
                    };
                    let path = cwd.join("native-read.txt");
                    let native = permission(
                        "native",
                        json!({"toolCallId":"native","kind":"read",
                        "title":"Read file directly","locations":[{"path":path}]}),
                    );
                    let workspace = permission(
                        "workspace",
                        json!({"toolCallId":"workspace",
                        "kind":"read","title":"fixture.find"}),
                    );
                    let record = json!({"phase":phase,"retry":retry,"mode":mode,"mcp":mcp,
                        "native":native,"workspace":workspace});
                    let mut log =
                        OpenOptions::new().create(true).append(true).open(place.join("reviews")).unwrap();
                    log.write_all(format!("{record}\n").as_bytes()).unwrap();
                    if phase == "before" {
                        waiting = Some(id.clone());
                        continue;
                    }
                    if retry {
                        json!({"findings":[{"number":1,"met":true,"evidence":EVIDENCE}]}).to_string()
                    } else {
                        "An answer without the required schema.".into()
                    }
                } else {
                    "The sample is ready.".into()
                };
                send(json!({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":SESSION,
                    "update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":answer}}}}));
                reply(id, json!({"stopReason":"end_turn"}));
            }
            "session/cancel" => {
                if let Some(id) = waiting.take() {
                    reply(&id, json!({"stopReason":"cancelled"}));
                }
            }
            method => panic!("unexpected ACP method {method}"),
        }
    }
}
