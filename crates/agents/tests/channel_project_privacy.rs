//! The current model gets scoped file data, while the engine keeps only a call receipt.
#![cfg(any(target_os = "linux", target_os = "macos"))]

mod common;

use chausar_kernel::testkit::{eventually, temp_home};
use chausar_kernel::{Code, Home};
use chausar_providers::testkit::{Scripted, Step, answer, call, fail};
use common::{Desk, id, inside, text};
use serde_json::{Value, json};
use std::{fs, sync::Arc};

async fn project_desk(brain: Arc<Scripted>, prior: Option<Desk>) -> Desk {
    use chausar_kernel::{Clock, testkit};
    let (home, clock, world) = if let Some(d) = prior {
        (testkit::power_cut(&d.k).home(&d.k).await, d.clock, d.world)
    } else {
        (temp_home(), Clock::manual(testkit::START), Arc::new(common::World::default()))
    };
    let mut all = common::modules(&brain, &world);
    all.push(Box::new(chausar_files::FilesModule::default()));
    let k = testkit::open(home.clone(), clock.clone(), all);
    k.start().await.unwrap();
    Desk { k, home, clock, brain, world }
}

const DISCOVER: &str = "conversations.project_folders";
const LIST: &str = "conversations.list_project_folder";
const READ: &str = "conversations.read_project_file";
const FILE: &str = "sample-argument-canary.txt";
const CONTENT: &str = "sample-result-canary";

struct Project {
    channel: String,
    disk: Home,
    folder: Value,
}

impl Project {
    async fn new(d: &Desk) -> Self {
        let agent = id(&d.lead().await);
        let channel = id(&d
            .ok("conversations.create", json!({"kind":"group","title":"Workshop","agent_ids":[agent]}))
            .await);
        let disk = temp_home();
        let folder = disk.dir("sample-root-canary").unwrap().canonicalize().unwrap();
        fs::write(folder.join(FILE), CONTENT).unwrap();
        let before = d.ok("conversations.channel_folders", json!({"id":channel})).await;
        let mut input = json!({"id":channel, "revision":before["revision"], "paths":[folder]});
        let reviewed = d.ok("conversations.review_channel_folders", input.clone()).await;
        input["review"] = reviewed["review"].clone();
        let folder = d.ok("conversations.set_channel_folders", input).await;
        Self { channel, disk, folder }
    }

    fn input(&self) -> Value {
        json!({"folder_id":self.folder["folders"][0]["id"], "path":FILE})
    }

    async fn revoke(&self, d: &Desk) {
        d.ok(
            "conversations.set_channel_folders",
            json!({
                "id":self.channel, "revision":self.folder["revision"], "paths":[]
            }),
        )
        .await;
    }

    fn assert_private(&self, value: &str) {
        for canary in [FILE, CONTENT, "sample-root-canary", self.folder["folders"][0]["id"].as_str().unwrap()]
        {
            assert!(!value.contains(canary), "private fixture data reached the saved view: {value}");
        }
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        fs::remove_dir_all(self.disk.root()).ok();
    }
}

async fn assert_receipts(d: &Desk, run: &str, expected: usize) -> Vec<Value> {
    let calls = d.ok("runs.calls", json!({"id":run})).await;
    let private: Vec<_> = calls
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| matches!(c["name"].as_str(), Some(DISCOVER | LIST | READ)))
        .cloned()
        .collect();
    assert_eq!(private.len(), expected, "{calls}");
    for call in &private {
        assert_eq!(call["input"], json!({}));
        assert!(call["output"].is_null());
        assert!(call["approval_id"].is_null());
        let raw: (String, String, Option<String>, bool) =
            d.k.db()
                .read(|db| {
                    Ok(db.query_row(
                        "SELECT digest,input,output,replay FROM run_calls WHERE id=?",
                        [id(call)],
                        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
                    )?)
                })
                .unwrap();
        assert_eq!(raw, (String::new(), "{}".into(), None, false));
    }
    private
}

fn assert_no_bound_session(d: &Desk, channel: &str) {
    let count: i64 =
        d.k.db()
            .read(|db| {
                Ok(db.query_row(
                    "SELECT count(*) FROM agent_sessions WHERE conversation_id=? AND session IS NOT NULL",
                    [channel],
                    |r| r.get(0),
                )?)
            })
            .unwrap();
    assert_eq!(count, 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn project_results_and_paths_stay_in_the_current_model_turn() {
    let brain = Scripted::replying(|_| vec![answer("Acknowledged.")]);
    let d = project_desk(brain.clone(), None).await;
    let p = Project::new(&d).await;
    brain.then([
        call(DISCOVER, json!({})),
        call("tools.call", json!({"name": LIST, "input": {"folder_id":p.input()["folder_id"]}})),
        call(
            "mcp__chausar__tools_call",
            json!(
                json!({
                    "name":"mcp__chausar__conversations_read_project_file", "input":p.input()
                })
                .to_string()
            ),
        ),
        call(READ, json!({"folder_id":p.input()["folder_id"], "path":"missing-sample-canary.txt"})),
        answer("I checked the project."),
    ]);
    let run = text(&d.say(&p.channel, "Look in the project.").await, "run_id");
    d.until(&run, "done").await;
    let seen = brain.last().unwrap();
    assert_eq!(inside(seen.results[0].as_ref().unwrap())["folders"][0]["id"], p.input()["folder_id"]);
    assert_eq!(inside(seen.results[1].as_ref().unwrap())["entries"][0]["name"], FILE);
    let read = seen.results[2].as_ref().unwrap();
    assert!(read.as_str().unwrap().starts_with("<outside source=\"conversations.read_project_file\">"));
    assert_eq!(inside(read)["text"], CONTENT);
    let failure = seen.results[3].as_ref().unwrap_err();
    assert!(!format!("{failure:?}").contains("missing-sample-canary.txt"));

    let receipts = assert_receipts(&d, &run, 4).await;
    assert_eq!(receipts.iter().filter(|r| r["state"] == "done").count(), 3);
    assert_eq!(receipts.iter().filter(|r| r["state"] == "failed").count(), 1);
    assert_no_bound_session(&d, &p.channel);
    let messages = d.ok("messages.list", json!({"conversation_id":p.channel})).await.to_string();
    p.assert_private(&messages);
    assert!(!messages.contains(READ));
    assert!(!messages.contains("missing-sample-canary.txt"));

    p.revoke(&d).await;
    let old = receipts.iter().find(|r| r["name"] == READ && r["state"] == "done").unwrap();
    brain.then([
        call("runs.output", json!({"call_id":old["id"], "offset":0})),
        call("tools.call", json!({"name":READ, "input":p.input()})),
        answer("I checked what is available."),
    ]);
    let next = text(&d.say(&p.channel, "Is the project still available?").await, "run_id");
    d.until(&next, "done").await;
    let seen = brain.last().unwrap();
    assert!(seen.session.is_none());
    p.assert_private(&format!("{} {:?}", seen.text(), seen.history));
    assert_eq!(seen.results[0].as_ref().unwrap_err().code, Code::NotFound);
    assert!(seen.results[1].is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn project_read_ask_and_deny_never_save_an_approval_or_its_arguments() {
    let brain = Scripted::replying(|_| vec![answer("Acknowledged.")]);
    let d = project_desk(brain.clone(), None).await;
    let p = Project::new(&d).await;
    for (rule, expected) in [("ask", Code::NotAllowedNow), ("deny", Code::Denied)] {
        let policy = d
            .ok(
                "permissions.save",
                json!({"policy":{
                    "title":"Restrict these reads", "rule":rule, "scope":{"tools":[READ]}
                }}),
            )
            .await;
        brain.then([
            call(READ, p.input()),
            call("tools.call", json!({"name":READ,"input":p.input()})),
            answer("The read was refused."),
        ]);
        let run = text(&d.say(&p.channel, "Read the sample.").await, "run_id");
        d.until(&run, "done").await;
        let seen = brain.last().unwrap();
        assert_eq!(seen.results.len(), 2);
        for result in &seen.results {
            let error = result.as_ref().unwrap_err();
            assert_eq!(error.code, expected);
            p.assert_private(&format!("{error:?}"));
        }
        let receipts = assert_receipts(&d, &run, 2).await;
        assert!(receipts.iter().all(|r| r["state"] == "failed"));
        d.ok("permissions.remove", json!({"id":policy["id"]})).await;
    }
    let approvals: i64 =
        d.k.db()
            .read(|db| Ok(db.query_row("SELECT count(*) FROM approvals WHERE tool=?", [READ], |r| r.get(0))?))
            .unwrap();
    assert_eq!(approvals, 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn restarting_after_a_project_read_uses_current_data_without_resuming_private_session() {
    let brain = Scripted::replying(|_| vec![answer("Acknowledged.")]);
    let d = project_desk(brain.clone(), None).await;
    let p = Project::new(&d).await;
    brain.then([call(READ, p.input()), Step::Hang]);
    let run = text(&d.say(&p.channel, "Read the current project sample.").await, "run_id");
    eventually("the scripted model to get the file", || {
        brain.last().is_some_and(|seen| seen.results.first().is_some_and(|r| r.is_ok()))
    })
    .await;
    assert_no_bound_session(&d, &p.channel);
    assert_receipts(&d, &run, 1).await;

    let current = "sample after restart";
    fs::write(p.disk.root().join("sample-root-canary").join(FILE), current).unwrap();
    brain.then([call(READ, p.input()), answer("I checked the current sample.")]);
    let d = project_desk(brain.clone(), Some(d)).await;
    d.until(&run, "done").await;
    let seen = brain.last().unwrap();
    assert!(seen.session.is_none());
    assert!(!seen.text().contains(READ));
    p.assert_private(&format!("{} {:?}", seen.text(), seen.history));
    assert_eq!(inside(seen.results[0].as_ref().unwrap())["text"], current);
    assert_receipts(&d, &run, 2).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn errors_from_a_provider_after_project_access_do_not_keep_its_tool_exchange() {
    let brain = Scripted::replying(|_| vec![answer("Acknowledged.")]);
    let d = project_desk(brain.clone(), None).await;
    let p = Project::new(&d).await;
    brain.then([call(READ, p.input()), fail(Code::InvalidInput, CONTENT)]);
    let run = text(&d.say(&p.channel, "Read the project.").await, "run_id");
    let failed = d.until(&run, "failed").await;
    assert_eq!(inside(brain.last().unwrap().results[0].as_ref().unwrap())["text"], CONTENT);
    p.assert_private(&failed.to_string());
    p.assert_private(&d.ok("messages.list", json!({"conversation_id":p.channel})).await.to_string());
    assert_no_bound_session(&d, &p.channel);
    assert_receipts(&d, &run, 1).await;
}
