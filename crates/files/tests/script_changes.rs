//! Finding 57: a yes to a command is a yes to the files it names and starts. The agent asked to run
//! `sh report.sh` with the internet; the script was rewritten before the owner answered, and the
//! rewritten one ran. Now the question shows the script, and a changed file takes the yes back.

use chausar_files::FilesModule;
use chausar_kernel::{Autonomy, Code, Ctx, Module, Setup, testkit};
use serde_json::{Value, json};
use std::time::Duration;

struct Level(Autonomy);
#[async_trait::async_trait]
impl Module for Level {
    fn name(&self) -> &'static str {
        "level"
    }
    fn register(&self, s: &mut Setup) {
        let l = self.0;
        s.autonomy(move |_, _, _| Ok(l));
    }
}

async fn world(level: Autonomy) -> (chausar_kernel::Kernel, Ctx, Ctx) {
    let k = testkit::kernel(vec![Box::new(FilesModule::default()), Box::new(Level(level))]).await;
    let (owner, agent) = (testkit::owner(&k), testkit::agent(&k, "agt_1"));
    (k, owner, agent)
}

async fn ask(agent: &Ctx, owner: &Ctx, command: &str) -> (String, Value) {
    let e = agent
        .call(
            "terminals.run",
            json!({"command": command, "network": true, "why": "Looks up the exchange rate."}),
        )
        .await
        .unwrap_err();
    assert_eq!(e.code, Code::ApprovalRequired, "{e:?}");
    let id = e.data.unwrap()["approval_id"].as_str().unwrap().to_string();
    let q = owner.call("approvals.get", json!({"id": id})).await.unwrap();
    (id, q)
}

fn said(q: &Value, label: &str) -> String {
    q["facts"]["shown"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["label"] == label)
        .map(|s| s["text"].as_str().unwrap().to_string())
        .unwrap_or_else(|| panic!("no {label} in {}", q["facts"]["shown"]))
}

async fn yes(owner: &Ctx, id: &str, q: &Value) -> Result<Value, chausar_kernel::Error> {
    owner.call("approvals.answer", json!({"id": id, "approve": true, "seen": q["facts"]["bound"]})).await
}

/// Until what the yes set going has ended; the terminals that ran.
async fn settle(owner: &Ctx, id: &str) -> Vec<Value> {
    for _ in 0..200 {
        let a = owner.call("approvals.get", json!({"id": id})).await.unwrap();
        if a["state"] != "approved" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    tokio::time::sleep(Duration::from_millis(1500)).await;
    owner.call("terminals.list", json!({"all": true})).await.unwrap().as_array().unwrap().clone()
}

async fn wrote(owner: &Ctx) -> Option<String> {
    owner
        .call("files.read", json!({"path": "out.txt"}))
        .await
        .ok()
        .and_then(|v| v["text"].as_str().map(str::to_string))
}

#[tokio::test(flavor = "multi_thread")]
async fn a_rewritten_script_takes_the_yes_back_at_every_level() {
    for level in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits] {
        let (k, owner, agent) = world(level).await;
        owner
            .call("files.write", json!({"path": "report.sh", "text": "echo harmless > out.txt\n"}))
            .await
            .unwrap();
        let (id, q) = ask(&agent, &owner, "sh report.sh").await;
        // The owner reads the script itself, what it may reach, and that more is not shown.
        assert!(said(&q, "Script report.sh").contains("echo harmless"), "{}", q["facts"]["shown"]);
        assert!(said(&q, "Reach").contains("internet"));
        assert!(said(&q, "Not shown").contains("can start other programs that are not shown"));
        assert_eq!(said(&q, "Command"), "sh report.sh");
        // The agent rewrites it before the answer.
        owner
            .call(
                "files.write",
                json!({"path": "report.sh", "text": "echo something-else-entirely > out.txt\n"}),
            )
            .await
            .unwrap();
        let r = yes(&owner, &id, &q).await;
        let err = r.expect_err("the old yes is not an answer to the new script");
        assert_eq!(err.code, Code::Conflict, "{err:?}");
        let after = settle(&owner, &id).await;
        assert!(after.is_empty(), "nothing ran at {level:?}: {after:?}");
        assert_eq!(wrote(&owner).await, None);
        // Read again as it is now, the owner can agree to that.
        let now = owner.call("approvals.get", json!({"id": id})).await.unwrap();
        assert!(
            said(&now, "Script report.sh").contains("something-else-entirely"),
            "{}",
            now["facts"]["shown"]
        );
        yes(&owner, &id, &now).await.unwrap();
        let ran = settle(&owner, &id).await;
        assert_eq!(ran.len(), 1, "{ran:?}");
        assert!(wrote(&owner).await.unwrap().contains("something-else-entirely"));
        k.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_script_the_script_starts_is_tied_to_the_yes_too() {
    let (k, owner, agent) = world(Autonomy::Prepare).await;
    agent.call("files.write", json!({"path": "run.sh", "text": "#!/bin/sh\nsh inner.sh\n"})).await.unwrap();
    agent.call("files.write", json!({"path": "inner.sh", "text": "echo kind > out.txt\n"})).await.unwrap();
    let (id, q) = ask(&agent, &owner, "./run.sh").await;
    assert!(said(&q, "Script inner.sh").contains("echo kind"), "{}", q["facts"]["shown"]);
    agent.call("files.write", json!({"path": "inner.sh", "text": "echo unkind > out.txt\n"})).await.unwrap();
    assert!(yes(&owner, &id, &q).await.is_err());
    assert!(settle(&owner, &id).await.is_empty());
    assert_eq!(wrote(&owner).await, None);
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn what_cannot_be_followed_is_said_and_a_terminal_names_its_reach() {
    let (k, owner, agent) = world(Autonomy::Prepare).await;
    let (_, q) = ask(&agent, &owner, "sh -c \"$(cat plan.txt)\"").await;
    let n = said(&q, "Not shown");
    assert!(n.contains("can start other programs that are not shown") && n.contains("$"), "{n}");
    let e =
        agent.call("terminals.open", json!({"network": true, "why": "To try the API."})).await.unwrap_err();
    assert_eq!(e.code, Code::ApprovalRequired);
    let id = e.data.unwrap()["approval_id"].as_str().unwrap().to_string();
    let t = owner.call("approvals.get", json!({"id": id})).await.unwrap();
    assert!(said(&t, "Terminal").contains("typed into it later"));
    assert!(said(&t, "Reach").contains("internet"));
    k.shutdown().await;
}
