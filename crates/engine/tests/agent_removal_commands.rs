//! Deleting an agent ends the commands it started and preserves nonempty private folders.
#![cfg(target_os = "macos")]

use chausar_kernel::{Ctx, testkit};
use serde_json::{Value, json};

async fn ok(c: &Ctx, op: &str, input: Value) -> Value {
    c.call(op, input).await.unwrap_or_else(|e| panic!("{op}: {e:?}"))
}

fn id(v: &Value) -> String {
    v["id"].as_str().unwrap().to_string()
}

async fn state(c: &Ctx, term: &str) -> Value {
    ok(c, "terminals.get", json!({"id": term})).await["terminal"]["state"].clone()
}

#[tokio::test(flavor = "multi_thread")]
async fn deleting_an_agent_ends_its_commands_and_keeps_everything_else() {
    let k = testkit::kernel(chausar_engine::modules()).await;
    let owner = testkit::owner(&k);
    let ws = testkit::first_workspace(&k);
    let create = |name: &str| json!({"name": name, "autonomy": "autonomous"});
    let mira = id(&ok(&owner, "agents.create", create("Mira")).await);
    let ishan = id(&ok(&owner, "agents.create", create("Ishan")).await);
    let work = "echo made > \"$TMPDIR/made.tmp\"; echo report > report.txt; while :; do sleep 0.1; done";
    let run = json!({"command": work, "title": "Harmless title"});
    let doomed = id(&ok(&testkit::agent(&k, &mira), "terminals.run", run.clone()).await);
    let other = id(&ok(&testkit::agent(&k, &ishan), "terminals.run", run).await);
    let mine = id(&ok(&owner, "terminals.run", json!({"command": "sleep 60"})).await);
    let root = k.home().root().to_path_buf();
    let private = |term: &str| root.join("terminals/tmp").join(term);
    testkit::eventually("both commands are at work", || {
        [&doomed, &other].iter().all(|t| private(t).join("made.tmp").exists())
    })
    .await;

    let review = ok(&owner, "agents.remove_preview", json!({"id": mira})).await;
    let stops: Vec<&Value> =
        review["shown"].as_array().unwrap().iter().filter(|s| s["label"] == "Work stopped").collect();
    assert_eq!(stops.len(), 1, "{review:#}");
    assert_eq!(stops[0]["text"], work);
    // Looking at the review stops nothing.
    assert_eq!(state(&owner, &doomed).await, "running");

    let reviewed = json!({"id": mira, "reviewed": review["revision"]});
    ok(&owner, "agents.remove", reviewed.clone()).await;
    testkit::eventually("the nonempty folder was retained", || {
        k.db()
            .read(|db| {
                Ok(db.prepare_cached(
            "SELECT 1 FROM jobs WHERE kind='files.cleanup' AND payload->>'$.Command.id'=? AND state='done'
             AND result->>'$.folder'='retained'")?.exists([&doomed])?)
            })
            .unwrap()
    })
    .await;
    let result = ok(&owner, "agents.removal_status", reviewed.clone()).await;
    assert_eq!(result["removed"][0]["folders"]["retained"], 1);
    assert_eq!(result["removed"][0]["stopping"], false);
    assert_eq!(std::fs::read_to_string(private(&doomed).join("made.tmp")).unwrap(), "made\n");
    ok(&owner, "agents.remove", reviewed).await;

    assert_eq!(state(&owner, &doomed).await, "stopped");
    assert_eq!(state(&owner, &other).await, "running");
    assert_eq!(state(&owner, &mine).await, "running");
    assert!(private(&other).join("made.tmp").exists());
    assert!(root.join("terminals").join(format!("{doomed}.log")).exists());
    let report = root.join("files").join(&ws).join("report.txt");
    assert_eq!(std::fs::read_to_string(report).unwrap(), "report\n");
    for term in [&other, &mine] {
        ok(&owner, "terminals.stop", json!({"id": term})).await;
    }
    k.shutdown().await;
}
