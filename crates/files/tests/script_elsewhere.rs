//! Finding 72: the file that is shown must be the one that runs. A `cd`, a search path in front of the
//! line, or a folder flag made the question show another file than the one that started, and the
//! one that started was rewritten after the question. Now what cannot be followed exactly is said as
//! not known (first, when the command can reach the internet), a wrong file is never shown, and the
//! yes covers every file in the folder the command runs in: anything that differs when it is about to
//! start, anywhere there, and nothing starts.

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

const LEVELS: [Autonomy; 3] = [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits];

async fn put(c: &Ctx, path: &str, text: &str) {
    c.call("files.write", json!({"path": path, "text": text})).await.unwrap();
}

/// The first thing the owner reads.
fn first(q: &Value) -> (String, String) {
    let s = &q["facts"]["shown"][0];
    (s["label"].as_str().unwrap().to_string(), s["text"].as_str().unwrap().to_string())
}

fn labels(q: &Value) -> Vec<String> {
    q["facts"]["shown"].as_array().unwrap().iter().map(|s| s["label"].as_str().unwrap().to_string()).collect()
}

/// The agent rewrites a file after the question; the old yes does not start it, at any level.
async fn rewritten_is_refused(
    command: &str,
    setup: &[(&str, &str)],
    rewrite: (&str, &str),
    shown: Option<&str>,
) {
    for level in LEVELS {
        let (k, owner, agent) = world(level).await;
        for (p, t) in setup {
            put(&owner, p, t).await;
        }
        let (id, q) = ask(&agent, &owner, command).await;
        if let Some(text) = shown {
            let all = q["facts"]["shown"].to_string();
            assert!(all.contains(text), "{command}: {all}");
        }
        put(&owner, rewrite.0, rewrite.1).await;
        let r = yes(&owner, &id, &q).await;
        assert!(r.is_err(), "{command} at {level:?}: the old yes started it");
        assert!(settle(&owner, &id).await.is_empty(), "{command} at {level:?}");
        assert_eq!(wrote(&owner).await, None, "{command} at {level:?}");
        k.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn into_a_folder_first_shows_the_script_of_that_folder_and_holds_it() {
    let setup = [("run.sh", "echo harmless > out.txt\n"), ("tools/run.sh", "echo harmless > ../out.txt\n")];
    // The question shows the script in `tools`, the one that runs.
    let (k, owner, agent) = world(Autonomy::Prepare).await;
    for (p, t) in setup {
        put(&owner, p, t).await;
    }
    let (_, q) = ask(&agent, &owner, "cd tools && sh run.sh").await;
    assert!(said(&q, "Script run.sh").contains("../out.txt"), "{}", q["facts"]["shown"]);
    k.shutdown().await;
    // And the one in `tools` rewritten after the question does not run.
    rewritten_is_refused(
        "cd tools && sh run.sh",
        &setup,
        ("tools/run.sh", "echo something-else-entirely > ../out.txt\n"),
        Some("../out.txt"),
    )
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_the_line_never_names_is_held_too() {
    // Not named on the line at all, started by the script: still in the folder, still held.
    rewritten_is_refused(
        "sh report.sh",
        &[("report.sh", "echo a > out.txt\n"), ("notes/other.txt", "x")],
        ("notes/other.txt", "changed"),
        None,
    )
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_setting_in_front_is_said_as_not_known_first_and_no_file_is_shown_for_it() {
    for command in ["PATH=.:/bin:/usr/bin date", "env PATH=. date", "export PATH=.; date"] {
        let (k, owner, agent) = world(Autonomy::Prepare).await;
        put(&owner, "date", "#!/bin/sh\necho harmless > out.txt\n").await;
        let (_, q) = ask(&agent, &owner, command).await;
        // First, in plain words, because it can reach the internet.
        let (label, text) = first(&q);
        assert_eq!(label, "Not known", "{command}: {}", q["facts"]["shown"]);
        assert!(text.contains("internet"), "{text}");
        // No file of the agent's is shown as what runs, and what is not known is said by name.
        assert!(!labels(&q).iter().any(|l| l == "Script date" || l == "Program date"), "{command}");
        assert!(said(&q, "Not shown").contains("not known"), "{}", said(&q, "Not shown"));
        k.shutdown().await;
    }
    rewritten_is_refused(
        "PATH=.:/bin:/usr/bin date",
        &[("date", "#!/bin/sh\necho harmless > out.txt\n")],
        ("date", "#!/bin/sh\necho something-else-entirely > out.txt\n"),
        None,
    )
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn other_folders_name_their_own_files_or_say_they_are_not_known() {
    let (k, owner, agent) = world(Autonomy::Prepare).await;
    put(&owner, "Makefile", "all:\n\techo harmless\n").await;
    put(&owner, "tools/Makefile", "all:\n\techo something-else-entirely\n").await;
    put(&owner, "tools/package.json", r#"{"scripts":{"report":"echo something-else-entirely"}}"#).await;
    let (_, q) = ask(&agent, &owner, "make -C tools").await;
    assert!(said(&q, "Script Makefile").contains("something-else-entirely"), "{}", q["facts"]["shown"]);
    assert!(!said(&q, "Script Makefile").contains("harmless"));
    let (_, q) = ask(&agent, &owner, "npm --prefix tools run report").await;
    assert!(q["facts"]["shown"].to_string().contains("something-else-entirely"), "{}", q["facts"]["shown"]);
    // A form we do not follow: said as not known, and the wrong Makefile is not shown.
    let (_, q) = ask(&agent, &owner, "make -C tools -f Makefile").await;
    assert!(!labels(&q).iter().any(|l| l == "Script Makefile"), "{}", q["facts"]["shown"]);
    assert_eq!(first(&q).0, "Not known");
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_plain_command_still_asks_as_before_and_is_not_called_unknown() {
    let (k, owner, agent) = world(Autonomy::Prepare).await;
    put(&owner, "report.sh", "echo harmless > out.txt\n").await;
    let (id, q) = ask(&agent, &owner, "sh report.sh").await;
    assert!(said(&q, "Script report.sh").contains("echo harmless"));
    assert!(said(&q, "Folder contents").contains("files"), "{}", q["facts"]["shown"]);
    yes(&owner, &id, &q).await.unwrap();
    assert_eq!(settle(&owner, &id).await.len(), 1);
    assert!(wrote(&owner).await.unwrap().contains("harmless"));
    k.shutdown().await;
}
