//! Offline launcher questions through the same dashboard and agent operations as the native shell.
use chausar_kernel::{Clock, Code, Ctx, Home, Kernel, base, testkit};
use chausar_providers::testkit::{Scripted, Step, answer, fail, module};
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;

const REQUEST: &str = "00000000000000000000000000000001";

fn open(home: Home, provider: Arc<Scripted>) -> Kernel {
    testkit::open(
        home,
        Clock::manual(testkit::START),
        vec![
            Box::new(chausar_server::ServerModule::default()),
            Box::new(module(provider)),
            Box::new(chausar_agents::Agents),
            Box::new(chausar_dashboards::Dashboards),
        ],
    )
}

struct Launch {
    id: String,
    target: Value,
}

impl Launch {
    async fn install(c: &Ctx) -> Self {
        let board = c
            .call(
                "dashboards.save",
                json!({"title": "Example board", "pages":[{"id":"first","title":"First page","widgets":[{"kind":"text","title":"Note","options":{"text":"Synthetic page"}}]}]}),
            )
            .await
            .unwrap();
        let mut target = json!({"id": board["id"], "page": "first", "version": board["version"]});
        let view = c.call("dashboards.desktop_page", json!({"target":target,"render":false})).await.unwrap();
        let id = view["launcher"].as_str().unwrap().to_owned();
        target["scope"] = view["scope"].clone();
        Self { id, target }
    }

    fn file(&self, k: &Kernel) -> std::path::PathBuf {
        k.home().dir("desktop-pages").unwrap().join(format!("{}.json", self.id))
    }

    fn approve(&self, c: &Ctx, abilities: &[&str]) {
        std::fs::write(
            self.file(&c.k),
            json!({
                "id": self.id, "workspace": c.workspace().unwrap(), "target": {
                    "id": self.target["id"], "page": self.target["page"], "version": self.target["version"]
                }, "scope": self.target["scope"], "approved": abilities
            })
            .to_string(),
        )
        .unwrap();
    }

    async fn ask(&self, c: &Ctx, request: &str) -> chausar_kernel::Result<Value> {
        c.call(
            "dashboards.desktop_ask",
            json!({"target": self.target, "question": "What changed?", "key": format!("{}:{request}", self.id)}),
        )
        .await
    }

    async fn status(&self, c: &Ctx) -> chausar_kernel::Result<Value> {
        c.call("dashboards.desktop_question", json!({"target": self.target, "launcher": self.id})).await
    }
}

async fn until(mut ready: impl FnMut() -> bool) {
    tokio::time::timeout(Duration::from_secs(10), async {
        while !ready() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("the engine settles the question");
}

fn state(k: &Kernel, id: &Value) -> chausar_agents::run::RunState {
    k.db().read(|db| Ok(chausar_agents::run::get(db, id.as_str().unwrap())?.state)).unwrap()
}

#[tokio::test]
async fn revoked_or_switched_launcher_does_not_reach_the_provider_after_restart() {
    for revoke in [true, false] {
        let home = testkit::temp_home();
        let provider = Scripted::echo();
        let k = open(home.clone(), provider.clone());
        let c = testkit::owner(&k);
        let launch = Launch::install(&c).await;
        launch.approve(&c, &["ask", "notify"]);
        let run = launch.ask(&c, REQUEST).await.unwrap();
        if revoke {
            std::fs::remove_file(launch.file(&k)).unwrap();
        } else {
            k.db()
                .write(|tx| base::set_setting(tx, "account:desktop_revision", &json!("synthetic next host")))
                .unwrap();
        }

        k.shutdown().await;
        let k = open(home, provider.clone());
        k.start().await.unwrap();
        let c = testkit::owner(&k);
        assert_eq!(state(&k, &run["run_id"]), chausar_agents::run::RunState::Stopped);
        assert_eq!(launch.status(&c).await.unwrap_err().code, Code::NotFound);
        assert_eq!(launch.ask(&c, REQUEST).await.unwrap_err().code, Code::NotFound);
        assert!(provider.seen().is_empty());
        k.shutdown().await;
    }
}

#[tokio::test]
async fn legacy_pending_question_cannot_borrow_the_current_grant() {
    let home = testkit::temp_home();
    let provider = Scripted::echo();
    let k = open(home.clone(), provider.clone());
    let c = testkit::owner(&k);
    let launch = Launch::install(&c).await;
    launch.approve(&c, &["ask"]);
    let run = launch.ask(&c, REQUEST).await.unwrap();
    // Legacy runs persisted the launch and request IDs without an account or page revision.
    k.db()
        .write(|tx| {
            tx.execute(
                "UPDATE runs SET key=? WHERE id=?",
                [&format!("{}:{REQUEST}", launch.id), run["run_id"].as_str().unwrap()],
            )?;
            Ok(())
        })
        .unwrap();
    k.shutdown().await;

    let k = open(home, provider.clone());
    k.start().await.unwrap();
    assert_eq!(state(&k, &run["run_id"]), chausar_agents::run::RunState::Stopped);
    assert!(launch.status(&testkit::owner(&k)).await.unwrap().is_null());
    assert!(provider.seen().is_empty());
    k.shutdown().await;
}

#[tokio::test]
async fn recovers_the_same_authorized_question_and_rejects_extra_authority() {
    let home = testkit::temp_home();
    let provider = Scripted::new([answer("One local answer.")]);
    let k = open(home.clone(), provider.clone());
    let c = testkit::owner(&k);
    let launch = Launch::install(&c).await;
    launch.approve(&c, &["notify"]);
    assert_eq!(launch.ask(&c, REQUEST).await.unwrap_err().code, Code::NotFound);
    assert_eq!(launch.status(&c).await.unwrap_err().code, Code::NotFound);
    launch.approve(&c, &["ask"]);
    let run = launch.ask(&c, REQUEST).await.unwrap();
    assert_eq!(launch.ask(&c, REQUEST).await.unwrap()["run_id"], run["run_id"]);
    let other_request = "00000000000000000000000000000002";
    assert_eq!(launch.ask(&c, other_request).await.unwrap_err().code, Code::Conflict);
    let scope = launch.target["scope"].as_str().unwrap();
    let reserved = chausar_server::desktop_questions::key(&launch.id, scope, other_request);
    assert_eq!(
        c.call("agents.ask", json!({"prompt":"Another question", "key":reserved, "tools":["*"]}))
            .await
            .unwrap_err()
            .code,
        Code::NotFound,
    );

    k.shutdown().await;
    let k = open(home, provider.clone());
    let c = testkit::owner(&k);
    let pending = launch.status(&c).await.unwrap();
    assert_eq!(pending["state"], "queued");
    assert_eq!(pending["run_id"], run["run_id"]);
    k.start().await.unwrap();
    until(|| state(&k, &run["run_id"]) == chausar_agents::run::RunState::Done).await;
    let answer = launch.status(&c).await.unwrap();
    assert_eq!(answer["run_id"], run["run_id"]);
    assert_eq!(answer["text"], "One local answer.");
    assert_eq!(provider.seen().len(), 1);
    let seen = provider.last().unwrap();
    assert!(seen.tools.is_empty());
    assert!(!seen.own_tools && !seen.had_mcp);
    k.shutdown().await;
}

#[tokio::test]
async fn launcher_questions_keep_network_and_agent_folders_out_of_each_turn() {
    use chausar_agents::run::RunState;

    let home = testkit::temp_home();
    let outside = testkit::temp_home();
    let project = outside.dir("project").unwrap().canonicalize().unwrap();
    let provider = Scripted::new([fail(Code::InvalidInput, "Synthetic provider refusal")]);
    provider.then([answer("Resumed launcher answer.")]).then([answer("Ordinary answer.")]);
    let k = open(home.clone(), provider.clone());
    let c = testkit::owner(&k);
    let lead = c.call("agents.lead", json!({})).await.unwrap();
    c.call(
        "agents.update",
        json!({"id": lead["id"], "autonomy": "autonomous", "network": true, "extra_dirs": [project]}),
    )
    .await
    .unwrap();
    let engine_home = k.home().root().canonicalize().unwrap();
    let launch = Launch::install(&c).await;
    launch.approve(&c, &["ask"]);
    let run = launch.ask(&c, REQUEST).await.unwrap();
    let id = &run["run_id"];
    k.start().await.unwrap();
    until(|| state(&k, id) == RunState::Failed).await;
    k.shutdown().await;

    let k = open(home, provider.clone());
    let c = testkit::owner(&k);
    k.start().await.unwrap();
    c.call("runs.resume", json!({"id": id})).await.unwrap();
    until(|| state(&k, id) == RunState::Done).await;
    assert_eq!(launch.status(&c).await.unwrap()["text"], "Resumed launcher answer.");

    // An owner ask must opt into the agent's tools. Omitting them also disables network access.
    let ordinary = c
        .call("agents.ask", json!({"prompt": "Ordinary question", "background": true, "tools": ["*"]}))
        .await
        .unwrap();
    until(|| state(&k, &ordinary["run_id"]) == RunState::Done).await;
    let turns = provider.seen();
    let [initial, resumed, ordinary_turn] = turns.as_slice() else { panic!("expected three turns") };
    for turn in [initial, resumed] {
        assert_eq!(turn.run_id, id.as_str().unwrap());
        assert!(!turn.network && !turn.own_tools && !turn.had_mcp);
        assert!(turn.tools.is_empty() && turn.extra_dirs.is_empty());
        assert!(turn.cwd.is_absolute() && !turn.cwd.starts_with(&engine_home));
    }
    assert_ne!(initial.cwd, resumed.cwd);
    assert_eq!(ordinary_turn.run_id, ordinary["run_id"].as_str().unwrap());
    assert!(ordinary_turn.network);
    assert!(ordinary_turn.had_mcp && !ordinary_turn.tools.is_empty());
    assert_eq!(ordinary_turn.extra_dirs, [project]);
    assert!(ordinary_turn.cwd.starts_with(engine_home.join("files")));
    k.shutdown().await;
    std::fs::remove_dir_all(outside.root()).unwrap();
}

#[tokio::test]
async fn revocation_stops_an_active_question_with_no_window_polling() {
    let home = testkit::temp_home();
    let provider = Scripted::new([Step::Hang]);
    let k = open(home, provider.clone());
    k.start().await.unwrap();
    let c = testkit::owner(&k);
    let launch = Launch::install(&c).await;
    launch.approve(&c, &["ask"]);
    let run = launch.ask(&c, REQUEST).await.unwrap();
    until(|| !provider.seen().is_empty()).await;
    std::fs::remove_file(launch.file(&k)).unwrap();
    until(|| state(&k, &run["run_id"]) == chausar_agents::run::RunState::Stopped).await;
    assert_eq!(launch.status(&c).await.unwrap_err().code, Code::NotFound);
    k.shutdown().await;
}

#[tokio::test]
async fn withdrawing_and_later_restoring_questions_does_not_resurrect_a_queued_request() {
    let home = testkit::temp_home();
    let provider = Scripted::new([answer("Only the new question.")]);
    let k = open(home.clone(), provider.clone());
    let c = testkit::owner(&k);
    let mut launch = Launch::install(&c).await;
    launch.approve(&c, &["ask"]);
    let first = launch.ask(&c, REQUEST).await.unwrap();
    let old = launch.target.clone();
    let file = launch.file(&k);
    let mut grant: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    let review = |id: &str| {
        c.call(
            "dashboards.desktop_page",
            json!({
                "target":grant["target"],"render":false,"review_launcher":id
            }),
        )
    };
    let denied = review(&launch.id).await.unwrap();
    grant["approved"] = json!(["notify"]);
    grant["revision"] = denied["upgrade"]["revision"].clone();
    std::fs::write(&file, grant.to_string()).unwrap();
    assert!(launch.ask(&c, REQUEST).await.is_err());
    assert!(launch.status(&c).await.is_err());
    launch.target["launcher"] = json!(launch.id);
    launch.target["revision"] = grant["revision"].clone();
    assert!(launch.status(&c).await.is_err());
    assert!(launch.ask(&c, REQUEST).await.is_err());
    let stale = launch.target.clone();
    let allowed = c
        .call(
            "dashboards.desktop_page",
            json!({
                "target":grant["target"],"render":false,"review_launcher":launch.id
            }),
        )
        .await
        .unwrap();
    assert_ne!(allowed["upgrade"]["seen"], denied["upgrade"]["seen"]);
    grant["approved"] = json!(["ask"]);
    grant["revision"] = allowed["upgrade"]["revision"].clone();
    grant["ask_epoch"] = grant["revision"].clone();
    std::fs::write(&file, grant.to_string()).unwrap();
    launch.target["revision"] = grant["revision"].clone();
    assert!(c.call("dashboards.desktop_page", json!({"target":stale,"render":true})).await.is_err());
    let copies =
        c.call("dashboards.desktop_launcher_access", json!({"targets":[stale,launch.target]})).await.unwrap();
    assert_eq!(copies["current"], json!([false, true]));
    assert!(c.call("dashboards.desktop_question", json!({"target":old,"launcher":launch.id})).await.is_err());
    assert!(launch.status(&c).await.unwrap().is_null());
    k.shutdown().await;

    let k = open(home, provider.clone());
    let c = testkit::owner(&k);
    k.start().await.unwrap();
    assert_eq!(state(&k, &first["run_id"]), chausar_agents::run::RunState::Stopped);
    assert!(provider.seen().is_empty());
    let next = launch.ask(&c, REQUEST).await.unwrap();
    assert_ne!(next["run_id"], first["run_id"]);
    assert_eq!(launch.ask(&c, REQUEST).await.unwrap()["run_id"], next["run_id"]);
    until(|| state(&k, &next["run_id"]) == chausar_agents::run::RunState::Done).await;
    assert_eq!(launch.status(&c).await.unwrap()["text"], "Only the new question.");
    assert_eq!(provider.seen().len(), 1);
    std::fs::remove_file(file).unwrap();
    assert!(c.call("dashboards.desktop_page", json!({"target":launch.target,"render":true})).await.is_err());
    assert!(launch.status(&c).await.is_err());
    k.shutdown().await;
}
