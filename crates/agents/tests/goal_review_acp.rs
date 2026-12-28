//! Goal reviews through the ACP wire, using a local process with no model or account.

mod common;

use axum::body::{Body, to_bytes};
use axum::http::Request;
use axum::response::Response;
use chausar_agents::Mcp;
use chausar_kernel::{Clock, Code, Ctx, Home, Module, Op, Result, Setup, testkit};
use chausar_providers::{
    PrivateDir, ProviderHub,
    acp::{Acp, catalog::Program},
    process::Launch,
    runtime::{Capabilities, Ended, McpAddress, ModelInfo, Runtime, TurnEvent, TurnRequest},
    testkit::{Scripted, fail},
};
use chausar_server::Routes;
use common::{Desk, Fixture, World, id, text};
use serde_json::{Value, json};
use std::convert::Infallible;
use std::fs::{self, OpenOptions};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;
use tokio::sync::{Semaphore, mpsc};

const ACP: &str = "goal-review-acp";
const FIXTURE: &str = "CHAUSAR_TEST_GOAL_REVIEW_ACP";
const PHASE: &str = "CHAUSAR_TEST_GOAL_REVIEW_PHASE";
const SESSION: &str = "fixture-goal-session";
const EVIDENCE: &str = "The recovered review checked the sample.";
const SAMPLE: &str = "The synthetic read result.";

struct Providers(Arc<ProviderHub>);

impl Module for Providers {
    fn name(&self) -> &'static str {
        "providers"
    }

    fn register(&self, s: &mut Setup) {
        s.provide(self.0.clone());
    }
}

struct WatchedAcp {
    acp: Acp,
    endpoints: mpsc::UnboundedSender<McpAddress>,
}

#[async_trait::async_trait]
impl Runtime for WatchedAcp {
    fn capabilities(&self) -> Capabilities {
        self.acp.capabilities()
    }

    fn unattributed_tool_steps(&self) -> bool {
        self.acp.unattributed_tool_steps()
    }

    async fn models(&self) -> Result<Vec<ModelInfo>> {
        self.acp.models().await
    }

    async fn turn(&self, req: TurnRequest, events: mpsc::Sender<TurnEvent>) -> Result<Ended> {
        if req.system.contains("You check finished work") {
            self.endpoints.send(req.mcp.clone().expect("review tool address")).expect("watching");
        }
        self.acp.turn(req, events).await
    }
}

#[derive(Clone)]
struct HeldRead {
    calls: Arc<AtomicUsize>,
    release: Arc<Semaphore>,
}

impl Module for HeldRead {
    fn name(&self) -> &'static str {
        "held_read"
    }

    fn register(&self, s: &mut Setup) {
        let read = self.clone();
        s.ops.add(Op::read("fixture.held_read", "Read the sample"), move |_: Ctx, input: Value| {
            let read = read.clone();
            async move {
                read.calls.fetch_add(1, Ordering::SeqCst);
                if input["hold"] == true {
                    read.release.acquire().await.expect("release the read").forget();
                }
                Ok(json!(SAMPLE))
            }
        });
    }
}

async fn open(
    home: Home,
    place: &Path,
    phase: &str,
    watch: Option<(mpsc::UnboundedSender<McpAddress>, HeldRead)>,
) -> Desk {
    let mut launch = Launch::new(
        std::env::current_exe().unwrap(),
        &["--exact", "acp_fixture", "--nocapture", "--test-threads=1"],
    );
    launch.env.push((FIXTURE.into(), place.to_str().unwrap().into()));
    launch.env.push((PHASE.into(), phase.into()));
    let program = Program { elsewhere: true, ..Program::custom(ACP, "Goal review fixture", ACP, &[]) };
    let hub = ProviderHub::empty();
    let acp = Acp::new(program, Some(launch), place.into());
    let brain = Scripted::new([fail(Code::Unavailable, "The fixture worker cannot answer.")]);
    hub.add("unavailable", "Unavailable fixture", brain.clone());
    let (clock, world) = (Clock::manual(testkit::START), Arc::<World>::default());
    let (runtime, read): (Arc<dyn Runtime>, _) = if let Some((endpoints, read)) = watch {
        (Arc::new(WatchedAcp { acp, endpoints }), Some(read))
    } else {
        (Arc::new(acp), None)
    };
    hub.add(ACP, "Goal review fixture", runtime);
    let mut modules: Vec<Box<dyn Module>> = vec![
        Box::new(Providers(Arc::new(hub))),
        Box::new(Fixture(world.clone())),
        Box::new(chausar_agents::Agents),
    ];
    if let Some(read) = read {
        modules.push(Box::new(read));
    }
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
        let d = open(testkit::temp_home(), place.path(), "before", None).await;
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
        let d = open(home, place.path(), "after", None).await;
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

// Use the registered MCP route and live lease without making a network request.
async fn mcp(
    mut service: impl axum::ServiceExt<Request<Body>, Response = Response, Error = Infallible>,
    token: &str,
    method: &str,
    params: Value,
) -> Value {
    let body = json!({"jsonrpc":"2.0","id":1,"method":method,"params":params});
    let request = Request::post("/mcp")
        .header("authorization", format!("Bearer {token}"))
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap();
    let response = service.call(request).await.unwrap();
    assert_eq!(response.status(), axum::http::StatusCode::OK);
    serde_json::from_slice(&to_bytes(response.into_body(), 32_768).await.unwrap()).unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_restarted_reviewers_endpoint_expires_when_its_worker_turn_changes() {
    let place = PrivateDir::new().unwrap();
    let d = open(testkit::temp_home(), place.path(), "before", None).await;
    let lead = id(&d.lead().await);
    // The ACP fixture asks for fixture.find before it holds the review open.
    d.ok(
        "agents.update",
        json!({"id":lead,"provider_id":ACP,"tools":["fixture.find","fixture.held_read"]}),
    )
    .await;
    let task = d
        .ok(
            "tasks.create",
            json!({"title":"Check the sample","agent_id":lead,"criteria":["The sample is clear"]}),
        )
        .await;
    let run = text(&task, "run_id");
    testkit::eventually("the first ACP review is waiting to answer", || !records(place.path()).is_empty())
        .await;
    assert_eq!(records(place.path()), [held("before", false)]);
    let worker_turn = d.run(&run).await["turn"].as_i64().unwrap();

    let home = testkit::power_cut(&d.k).home(&d.k).await;
    drop(d);
    let (endpoint_tx, mut endpoint_rx) = mpsc::unbounded_channel();
    let read = HeldRead { calls: Arc::default(), release: Arc::new(Semaphore::new(0)) };
    let d = open(home, place.path(), "held", Some((endpoint_tx, read.clone()))).await;
    testkit::eventually("the restarted ACP review recorded its permission decisions", || {
        records(place.path()).len() >= 2
    })
    .await;
    assert_eq!(records(place.path()), [held("before", false), held("held", false)]);
    let endpoint = endpoint_rx.try_recv().expect("the restarted review has an endpoint");
    let router = Mcp.routes(&d.k);
    let list = mcp(router.clone(), &endpoint.token, "tools/list", json!({})).await;
    assert!(list["result"]["tools"].as_array().unwrap().iter().any(|t| t["name"] == "fixture_held_read"));

    let inflight = tokio::spawn({
        let (router, token) = (router.clone(), endpoint.token.clone());
        async move {
            mcp(router, &token, "tools/call", json!({"name":"fixture_held_read","arguments":{"hold":true}}))
                .await
        }
    });
    testkit::eventually("the original read reached the fixture", || read.calls.load(Ordering::SeqCst) == 1)
        .await;

    // Change only the turn, as forgetting someone does to a run still checking.
    let changed = d.k.db().write(|tx| {
        Ok(tx.execute(
            "UPDATE runs SET turn=turn+1 WHERE id=? AND turn=? AND state='checking'",
            rusqlite::params![run, worker_turn],
        )?)
    });
    assert_eq!(changed.unwrap(), 1);

    let stopped = "This work was stopped.";
    let list = mcp(router.clone(), &endpoint.token, "tools/list", json!({})).await;
    assert_eq!(list["error"]["message"], stopped);
    for name in ["tools_search", "fixture.held_read"] {
        let call =
            mcp(router.clone(), &endpoint.token, "tools/call", json!({"name":name,"arguments":{}})).await;
        assert_eq!(call["result"]["isError"], true, "{call:#}");
        assert_eq!(call["result"]["content"][0]["text"], stopped);
    }
    assert_eq!(read.calls.load(Ordering::SeqCst), 1, "the stale call never reached the fixture");

    read.release.add_permits(1);
    let result = tokio::time::timeout(Duration::from_secs(5), inflight).await.unwrap().unwrap();
    assert_eq!(result["result"]["isError"], true, "{result:#}");
    assert_eq!(result["result"]["content"][0]["text"], stopped);
    let current = d.run(&run).await;
    assert_eq!(current["state"], "checking");
    assert_eq!(current["turn"], worker_turn + 1);
    assert_eq!(current["checks"], 0);
    assert!(current["report"].is_null());
    d.k.shutdown().await;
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
                    if matches!(phase.as_str(), "before" | "held") {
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
