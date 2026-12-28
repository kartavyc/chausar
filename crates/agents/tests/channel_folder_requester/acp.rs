use super::*;
use chausar_kernel::Result;
use chausar_providers::{
    acp::{Acp, catalog::Program},
    backend::{SignIn, SignInWay},
    process::Launch,
    runtime::{Capabilities, Ended, ModelInfo, TurnEvent, TurnRequest},
    testkit::MODEL,
};
use std::io::BufRead;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

const FIXTURE_DIR: &str = "CHAUSAR_TEST_APPROVAL_ACP_DIR";

#[test]
fn approval_acp_program() {
    let Some(dir) = std::env::var_os(FIXTURE_DIR).map(PathBuf::from) else { return };
    // Start on a fresh line after the test runner's progress output.
    println!();
    for line in std::io::stdin().lock().lines() {
        let request: Value = serde_json::from_str(&line.unwrap()).unwrap();
        let reply = |result| println!("{}", json!({"jsonrpc":"2.0","id":request["id"],"result":result}));
        match request["method"].as_str().unwrap() {
            "initialize" => reply(json!({"protocolVersion":1,"agentCapabilities":{
                "sessionCapabilities":{"resume":{}},"mcpCapabilities":{"http":true}
            }})),
            "session/resume" | "session/new" => {
                fs::write(dir.join("setting-up"), "").unwrap();
                let deadline = Instant::now() + Duration::from_secs(25);
                while !dir.join("release").exists() {
                    assert!(Instant::now() < deadline, "session setup was never released");
                    std::thread::sleep(Duration::from_millis(10));
                }
                reply(json!({
                    "sessionId":"approval-session",
                    "models":{"currentModelId":MODEL,"availableModels":[{"modelId":MODEL,"name":"Fixture"}]},
                    "modes":{"availableModes":[{"id":"plan","name":"Plan"}]}
                }));
            }
            "session/set_mode" => reply(json!({})),
            "session/prompt" => {
                fs::write(dir.join("prompt"), request["params"]["prompt"].to_string()).unwrap();
                println!(
                    "{}",
                    json!({"jsonrpc":"2.0","method":"session/update","params":{
                        "sessionId":request["params"]["sessionId"],"update":{
                            "sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"Continued."}
                        }
                    }})
                );
                reply(json!({"stopReason":"end_turn"}));
            }
            method => panic!("unexpected fixture request {method}"),
        }
    }
    std::process::exit(0);
}

/// Let the scripted runtime request a real Chausar approval. The next turn goes through ACP.
struct ApprovalAcp {
    brain: Arc<Scripted>,
    resumed: Acp,
    resume_approval: AtomicBool,
}

#[async_trait::async_trait]
impl Runtime for ApprovalAcp {
    fn capabilities(&self) -> Capabilities {
        Capabilities { compact: false, ..self.brain.capabilities() }
    }

    async fn models(&self) -> Result<Vec<ModelInfo>> {
        self.brain.models().await
    }

    async fn turn(&self, req: TurnRequest, events: mpsc::Sender<TurnEvent>) -> Result<Ended> {
        if !self.resume_approval.load(Ordering::SeqCst) {
            self.brain.turn(req, events).await
        } else {
            self.resumed.turn(req, events).await
        }
    }
}

#[async_trait::async_trait]
impl Backend for ApprovalAcp {
    async fn check(&self) -> Health {
        Health { models: self.models().await.unwrap(), ..Health::new(Found::Proven) }
    }

    async fn sign_in(&self, _: SignInWay) -> Result<SignIn> {
        Ok(SignIn::Done)
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn approval_note_requires_current_authorship_when_acp_sends_the_prompt() {
    for (paired_owner, revoke) in [(true, true), (true, false), (false, true)] {
        let fixture = testkit::temp_home();
        fs::create_dir(fixture.root()).unwrap();
        let fixture = Project(fixture.root().canonicalize().unwrap());
        let mut launch = Launch::new(
            std::env::current_exe().unwrap(),
            &["--exact", "acp::approval_acp_program", "--nocapture", "--test-threads=1"],
        );
        launch.env.push((FIXTURE_DIR.into(), fixture.0.to_str().unwrap().into()));
        let about =
            Program { elsewhere: true, ..Program::custom("fixture-acp", "Fixture ACP", "fixture-acp", &[]) };
        let home = testkit::temp_home();
        let brain = Scripted::echo();
        let account = Arc::new(ApprovalAcp {
            brain: brain.clone(),
            resume_approval: AtomicBool::new(false),
            resumed: Acp::new(about, Some(launch), home.root().join("fixture-acp")),
        });
        let d = open_with(
            home,
            Clock::manual(testkit::START),
            brain,
            Arc::new(World::default()),
            account.clone(),
        )
        .await;
        prepare(&d).await;
        let agent = d.agent("Asha").await;
        let (chat, _, _project) = share(&d, &[&agent]).await;
        let (run, approval) = waiting_for_approval(&d, &chat).await;
        // Provider probes and other scripted turns are unrelated to the approval.
        // Switch to the real local ACP transport only when this run is ready to resume.
        account.resume_approval.store(true, Ordering::SeqCst);
        let answerer = if paired_owner { paired(&d) } else { d.owner() };
        answerer
            .call("approvals.answer", json!({"id":approval["id"],"approve":false,"note":ANSWER_NOTE}))
            .await
            .unwrap();
        testkit::eventually("ACP is waiting for session setup", || fixture.0.join("setting-up").exists())
            .await;
        assert_eq!(d.run(&run).await["state"], "working");
        if revoke {
            authority(&d, "owner", true);
        }
        fs::write(fixture.0.join("release"), "").unwrap();

        if paired_owner && revoke {
            let failed = d.until(&run, "failed").await;
            assert_eq!(failed["error"]["code"], "not_allowed_now");
            assert!(!fixture.0.join("prompt").exists(), "a revoked response was sent to ACP");
        } else {
            d.until(&run, "done").await;
            let prompt = fs::read_to_string(fixture.0.join("prompt")).unwrap();
            assert!(prompt.contains(ANSWER_NOTE), "the current approval note was lost");
        }
        assert_eq!(d.world.sent.load(Ordering::SeqCst), 0);
        d.k.shutdown().await;
    }
}
