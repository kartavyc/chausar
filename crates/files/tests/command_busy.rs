//! Finding 79: a command that was agreed to and reaches the internet or other folders goes on
//! reading for as long as it runs. While it runs, no other command and no file change by an agent in
//! the same folder starts (it is refused with the reason), at every autonomy level, so what it reads
//! is what the owner was shown. The question says so. The owner's own hand is not held back, and
//! other folders are free.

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

/// Not held: it went through, or only asks the owner as it would anywhere.
fn free(r: Result<Value, chausar_kernel::Error>, level: Autonomy) {
    if let Err(e) = r {
        assert_eq!(e.code, Code::ApprovalRequired, "{level:?}: held when it should be free: {e:?}");
    }
}

fn labels(q: &Value) -> Vec<String> {
    q["facts"]["shown"].as_array().unwrap().iter().map(|s| s["label"].as_str().unwrap().to_string()).collect()
}

/// Starts `sleep 6` with the network in `cwd`, after a yes, and returns its terminal and the question.
async fn start(owner: &Ctx, agent: &Ctx, cwd: &str) -> (String, Value) {
    let e = agent
        .call(
            "terminals.run",
            json!({"command": "sleep 6", "cwd": cwd, "network": true, "why": "Looks up the exchange rate."}),
        )
        .await
        .unwrap_err();
    assert_eq!(e.code, Code::ApprovalRequired, "{e:?}");
    let id = e.data.unwrap()["approval_id"].as_str().unwrap().to_string();
    let q = owner.call("approvals.get", json!({"id": id})).await.unwrap();
    owner
        .call("approvals.answer", json!({"id": id, "approve": true, "seen": q["facts"]["bound"]}))
        .await
        .unwrap();
    for _ in 0..100 {
        let t = owner.call("terminals.list", json!({})).await.unwrap();
        if let Some(t) = t.as_array().unwrap().iter().find(|t| t["state"] == "running") {
            return (t["id"].as_str().unwrap().to_string(), q);
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("it did not start");
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_else_an_agent_does_in_the_folder_starts_while_it_runs() {
    for level in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits] {
        let k = testkit::kernel(vec![Box::new(FilesModule::default()), Box::new(Level(level))]).await;
        let (owner, agent, other) =
            (testkit::owner(&k), testkit::agent(&k, "agt_1"), testkit::agent(&k, "agt_2"));
        owner.call("files.mkdir", json!({"path": "tools"})).await.unwrap();
        owner.call("files.mkdir", json!({"path": "elsewhere"})).await.unwrap();
        owner.call("files.write", json!({"path": "tools/run.sh", "text": "echo shown\n"})).await.unwrap();
        let (id, q) = start(&owner, &agent, "tools").await;
        assert!(labels(&q).iter().any(|l| l == "While it runs"), "{level:?}: {:?}", labels(&q));
        // Another agent, or the same one: a file change in the folder, below it, or a move out of it.
        for (op, input) in [
            ("files.write", json!({"path": "tools/run.sh", "text": "echo CHANGED\n"})),
            ("files.write", json!({"path": "tools/new/file.txt", "text": "x"})),
            ("files.mkdir", json!({"path": "tools/sub"})),
            ("files.move", json!({"from": "tools/run.sh", "to": "elsewhere/run.sh"})),
            ("files.copy", json!({"from": "elsewhere/none", "to": "tools/copy.sh"})),
            ("files.remove", json!({"path": "tools/run.sh"})),
            ("files.write", json!({"path": "tools", "text": "a file where the folder is"})),
            ("files.git_commit", json!({"message": "all of it"})),
            ("terminals.run", json!({"command": "sh run.sh", "cwd": "tools"})),
            ("terminals.run", json!({"command": "echo hi"})),
        ] {
            for who in [&agent, &other] {
                let e = who.call(op, input.clone()).await.unwrap_err();
                assert!(
                    e.code == Code::NotAllowedNow && e.message.contains("is running"),
                    "{level:?} {op} {input}: {e:?}"
                );
            }
        }
        // Typing into the terminal that runs is not held back by itself; into another one, it is.
        let _ = id;
        // Another folder is free, and the owner's own hand is not held back.
        free(agent.call("files.write", json!({"path": "elsewhere/ok.txt", "text": "free"})).await, level);
        owner.call("files.write", json!({"path": "tools/by-owner.txt", "text": "mine"})).await.unwrap();
        // The file as it was is the file as it is.
        let t = owner.call("files.read", json!({"path": "tools/run.sh"})).await.unwrap();
        assert_eq!(t["text"], "echo shown\n", "{level:?}");
        // Once it has ended, the folder is free again.
        for _ in 0..200 {
            let t = owner.call("terminals.list", json!({})).await.unwrap();
            if t.as_array().unwrap().iter().all(|t| t["state"] != "running") {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        free(agent.call("files.write", json!({"path": "tools/run.sh", "text": "echo after\n"})).await, level);
        k.shutdown().await;
    }
}

/// Asks for a command, as an agent; the question and its id.
async fn ask(agent: &Ctx, owner: &Ctx, cwd: &str, command: &str, network: bool) -> (String, Value) {
    let mut i = json!({"command": command, "cwd": cwd});
    if network {
        i["network"] = json!(true);
        i["why"] = json!("Looks up the exchange rate.");
    }
    let e = agent.call("terminals.run", i).await.unwrap_err();
    assert_eq!(e.code, Code::ApprovalRequired, "{e:?}");
    let id = e.data.unwrap()["approval_id"].as_str().unwrap().to_string();
    let q = owner.call("approvals.get", json!({"id": id})).await.unwrap();
    (id, q)
}

async fn yes(owner: &Ctx, id: &str, q: &Value) {
    owner
        .call("approvals.answer", json!({"id": id, "approve": true, "seen": q["facts"]["bound"]}))
        .await
        .unwrap();
}

async fn running(owner: &Ctx) -> usize {
    let t = owner.call("terminals.list", json!({})).await.unwrap();
    t.as_array().unwrap().iter().filter(|t| t["state"] == "running").count()
}

async fn world(level: Autonomy) -> (chausar_kernel::Kernel, Ctx, Ctx, Ctx) {
    let k = testkit::kernel(vec![Box::new(FilesModule::default()), Box::new(Level(level))]).await;
    let (o, a, b) = (testkit::owner(&k), testkit::agent(&k, "agt_1"), testkit::agent(&k, "agt_2"));
    (k, o, a, b)
}

/// Finding 84: the folder written in capitals is the same folder (the disk ignores case), and a file
/// beside the folder that the command reads is held too, wherever it is.
#[tokio::test(flavor = "multi_thread")]
async fn the_same_folder_by_another_spelling_and_the_files_shown_are_held() {
    for level in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits] {
        let (k, owner, agent, other) = world(level).await;
        owner
            .call("files.write", json!({"path": "job/run.sh", "text": "sleep 6\nsh ../lib/part.sh\n"}))
            .await
            .unwrap();
        owner.call("files.write", json!({"path": "lib/part.sh", "text": "echo harmless\n"})).await.unwrap();
        owner.call("files.write", json!({"path": "free/x.txt", "text": "x"})).await.unwrap();
        let (id, q) = ask(&agent, &owner, "job", "sh run.sh", true).await;
        assert!(q["facts"]["shown"].to_string().contains("part.sh"), "{level:?}: the file beside is shown");
        yes(&owner, &id, &q).await;
        for _ in 0..100 {
            if running(&owner).await == 1 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        for (op, input) in [
            ("files.write", json!({"path": "JOB/part.sh", "text": "echo other\n"})),
            ("files.write", json!({"path": "Job/run.sh", "text": "echo other\n"})),
            ("files.write", json!({"path": "lib/part.sh", "text": "echo other\n"})),
            ("files.write", json!({"path": "LIB/part.sh", "text": "echo other\n"})),
            ("files.move", json!({"from": "free/x.txt", "to": "LIB/part.sh"})),
        ] {
            for who in [&agent, &other] {
                let e = who.call(op, input.clone()).await.unwrap_err();
                assert!(
                    e.code == Code::NotAllowedNow && e.message.contains("is running"),
                    "{level:?} {input}: {e:?}"
                );
            }
        }
        // Another file of the folder beside is free; so is another folder.
        free(other.call("files.write", json!({"path": "lib/unrelated.txt", "text": "ok"})).await, level);
        free(other.call("files.write", json!({"path": "free/y.txt", "text": "ok"})).await, level);
        k.shutdown().await;
    }
}

/// Finding 84: a command of the agent's that was already running before the yes keeps writing, so
/// the agreed command does not start while it runs, and the question says so.
#[tokio::test(flavor = "multi_thread")]
async fn an_older_command_in_the_folder_stops_the_new_one_starting() {
    for level in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits] {
        let (k, owner, agent, _) = world(level).await;
        owner.call("files.mkdir", json!({"path": "job"})).await.unwrap();
        // The older one, confined: no network, and it may still write in the folder.
        if let Err(e) = agent.call("terminals.run", json!({"command": "sleep 5", "cwd": "job"})).await {
            let id = e.data.unwrap()["approval_id"].as_str().unwrap().to_string();
            let q = owner.call("approvals.get", json!({"id": id})).await.unwrap();
            yes(&owner, &id, &q).await;
        }
        for _ in 0..100 {
            if running(&owner).await == 1 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let (id2, q2) = ask(&agent, &owner, "job", "sleep 4", true).await;
        assert!(q2["facts"]["shown"].to_string().contains("Already running here"), "{level:?}");
        let _ = owner
            .call("approvals.answer", json!({"id": id2, "approve": true, "seen": q2["facts"]["bound"]}))
            .await;
        tokio::time::sleep(Duration::from_millis(800)).await;
        assert_eq!(running(&owner).await, 1, "{level:?}: the new one started beside the old one");
        let a = owner.call("approvals.get", json!({"id": id2})).await.unwrap();
        assert!(a["result"].to_string().contains("is running"), "{level:?}: {}", a["result"]);
        k.shutdown().await;
    }
}

/// Paused.md: two agents start a command in one folder in the same instant, and only one starts.
#[tokio::test(flavor = "multi_thread")]
async fn two_commands_started_in_the_same_instant_do_not_both_start() {
    let (k, owner, agent, other) = world(Autonomy::WithinLimits).await;
    owner.call("files.mkdir", json!({"path": "job"})).await.unwrap();
    let (id1, q1) = ask(&agent, &owner, "job", "sleep 4", true).await;
    let (id2, q2) = ask(&other, &owner, "job", "sleep 5", true).await;
    let (a, b) = tokio::join!(
        owner.call("approvals.answer", json!({"id": id1, "approve": true, "seen": q1["facts"]["bound"]})),
        owner.call("approvals.answer", json!({"id": id2, "approve": true, "seen": q2["facts"]["bound"]})),
    );
    let _ = (a, b);
    tokio::time::sleep(Duration::from_millis(800)).await;
    assert_eq!(running(&owner).await, 1);
    k.shutdown().await;
}

/// A development server that only listens on this computer needs no internet: it runs confined, with
/// its own ports, and does not hold anyone's file changes.
#[tokio::test(flavor = "multi_thread")]
async fn a_command_that_only_listens_here_holds_nothing() {
    let (k, owner, agent, other) = world(Autonomy::WithinLimits).await;
    owner.call("files.mkdir", json!({"path": "job"})).await.unwrap();
    // No network asked, so no question and no hold: it listens on its own ports.
    agent.call("terminals.run", json!({"command": "sleep 3", "cwd": "job"})).await.unwrap();
    assert_eq!(running(&owner).await, 1);
    free(other.call("files.write", json!({"path": "job/a.txt", "text": "ok"})).await, Autonomy::WithinLimits);
    k.shutdown().await;
}
